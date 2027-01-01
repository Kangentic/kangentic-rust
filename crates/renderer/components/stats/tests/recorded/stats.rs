//! What the usage dashboard works out of the statistics.

use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_domain::sessions::{SessionOwner, SessionRow};
use kangentic_shared_types::{
    BackgroundCallTotals, BackgroundJobUsage, BackgroundModelCount, CostSeriesPoint, Number,
    SessionStatus, ShellPaneOwner, TokenSeriesPoint, UsageCustomWindow, UsageDashboardStats,
    UsageKpis,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stats::background_display::{
    background_calls_title, background_job_title, background_metric_text, background_model_label,
    background_model_line, format_average_call_time, format_call_count, legend_columns,
    rank_background_jobs,
};
use kangentic_ui_stats::months::{
    Month, build_month_options, custom_window_label, last_month, window_between,
};
use kangentic_ui_stats::period_options::PERIOD_OPTIONS;
use kangentic_ui_stats::use_stats_data::{
    BreakdownEntry, LiveScope, StatsDerivedData, TimePoint, delta_percent, derive_burn_rate_series,
    derive_cache_hit_rate_series, derive_model_stack, fit_ratio_domain, fold_breakdown_for_donut,
    format_bucket_label, rank_slices_by_metric, resolve_cache_read_share,
    resolve_covered_average_ms, resolve_display_cost, resolve_token_buckets,
    select_live_session_ids, visible_slices,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use serde::Deserialize;
use serde_json::json;

use super::{load, only};

/// Each recording that has one for New York too, with the zone it was made in.
fn in_both_zones(recording: &str) -> [(String, TimeZone); 2] {
    let new_york = TimeZone::get("America/New_York").expect("a known zone");
    [
        (recording.to_owned(), TimeZone::UTC),
        (format!("{recording}-new-york"), new_york),
    ]
}

fn local(zone: &TimeZone, locale: Locale) -> LocalTime {
    LocalTime {
        now: 0.0,
        zone: zone.clone(),
        locale,
    }
}

fn locale(id: &str) -> Locale {
    match id {
        "de" => Locale::De,
        "ja" => Locale::Ja,
        _ => Locale::En,
    }
}

#[test]
fn the_charts_draw_the_same_data() {
    for (recording, zone) in in_both_zones("stats-derived") {
        for case in load(&recording) {
            let payload: Option<UsageDashboardStats> = case.argument(0);
            let payload = payload.map(Shared::from);
            let data = payload.map(|payload| {
                StatsDerivedData::new(&payload, case.argument(1), &local(&zone, Locale::En))
            });
            case.assert_returns(&data.unwrap_or_default());
        }
    }
}

#[test]
fn a_breakdown_folds_the_same_way() {
    for case in load("stats-fold") {
        case.assert_returns(&fold_breakdown_for_donut(
            case.argument::<Vec<BreakdownEntry>>(0),
        ));
    }
    for case in load("stats-slices") {
        let slices = fold_breakdown_for_donut(case.argument::<Vec<BreakdownEntry>>(0));
        let by_cost = case.argument(1);
        let shown = [
            visible_slices(&slices, by_cost),
            rank_slices_by_metric(&slices, by_cost),
        ];
        case.assert_returns(
            &shown.map(|slices| slices.into_iter().map(|slice| slice.id).collect::<Vec<_>>()),
        );
    }
}

#[test]
fn bars_stack_the_same_models() {
    for case in load("stats-model-stack") {
        let slices = fold_breakdown_for_donut(case.argument::<Vec<BreakdownEntry>>(1));
        let series: Vec<CostSeriesPoint> = case.argument(0);
        let stack = derive_model_stack(&series, &slices, case.argument(2), |start| {
            format!("at {start}")
        });
        case.assert_returns(&json!([stack, stack.is_empty()]));
    }
}

#[test]
fn rates_are_the_same() {
    // The recording took its points from the live payload, the second one of the other recording.
    let live: UsageDashboardStats = load("stats-derived")[2].argument(0);
    for case in load("stats-burn-rate") {
        let rates = derive_burn_rate_series(
            &live.token_series[..2],
            case.argument(0),
            UsageMetricMode::Tokens,
        );
        case.assert_returns(&rates.iter().map(|point| point.y).collect::<Vec<_>>());
    }
    for case in load("stats-ratio-domain") {
        let rates: Vec<f64> = case.argument(0);
        let points: Vec<_> = rates.into_iter().map(|y| TimePoint { x: 0.0, y }).collect();
        case.assert_returns(&fit_ratio_domain(&points));
    }
    for case in load("stats-hit-rate") {
        let counts: Vec<(Number, Number, Number)> = case.argument(0);
        let point = |(index, (cache_read, cache_creation, input)): (usize, _)| TokenSeriesPoint {
            bucket_start_ms: Number::from(u32::try_from(index).expect("a small index")),
            input_tokens: input,
            output_tokens: Number::from(7),
            cache_creation_tokens: cache_creation,
            cache_read_tokens: cache_read,
            allocated_cost_usd: Number::ZERO,
            turn_count: Number::from(1),
        };
        let points: Vec<_> = counts.into_iter().enumerate().map(point).collect();
        case.assert_returns(&derive_cache_hit_rate_series(&points));
    }
}

#[test]
fn tiles_add_up_the_same() {
    for case in load("stats-delta") {
        case.assert_returns(&delta_percent(case.argument(0), case.argument(1)));
    }
    for case in load("stats-cost") {
        case.assert_returns(&resolve_display_cost(case.argument(0)));
    }
    for case in load("stats-token-buckets") {
        let kpis: Option<UsageKpis> = case.argument(0);
        let buckets = resolve_token_buckets(kpis.as_ref());
        case.assert_returns(&json!([buckets, resolve_cache_read_share(&buckets)]));
    }
    for case in load("stats-average") {
        case.assert_returns(&resolve_covered_average_ms(
            case.argument(0),
            case.argument(1),
        ));
    }
}

/// A time, also one that JSON has no number for.
#[derive(Deserialize)]
#[serde(untagged)]
enum Time {
    Milliseconds(f64),
    Other { value: String },
}

impl Time {
    fn milliseconds(self) -> f64 {
        match self {
            Self::Milliseconds(time) => time,
            Self::Other { value } => value.parse().expect("NaN"),
        }
    }
}

#[test]
fn dates_read_the_same_in_every_zone_and_language() {
    for (recording, zone) in in_both_zones("stats-bucket-label") {
        for case in load(&recording) {
            let start: Time =
                serde_json::from_value(case.raw_argument(0).expect("a start").clone())
                    .expect("a time");
            let local = local(&zone, locale(&case.argument::<String>(2)));
            case.assert_returns(&format_bucket_label(
                start.milliseconds(),
                case.argument(1),
                &local,
            ));
        }
    }
    for (recording, zone) in in_both_zones("stats-window-label") {
        for case in load(&recording) {
            let local = local(&zone, locale(&case.argument::<String>(1)));
            case.assert_returns(&custom_window_label(&case.argument(0), &local));
        }
    }
    for ((recording, zone), now) in in_both_zones("stats-months")
        .into_iter()
        .zip(["2026-03-31T23:30:00Z", "2026-03-01T03:30:00Z"])
    {
        let now: jiff::Timestamp = now.parse().expect("a time");
        let local = LocalTime {
            now: now.as_millisecond() as f64,
            ..local(&zone, Locale::En)
        };
        let options = build_month_options(&local).into_iter();
        let options = options.map(|option| json!({ "value": option.value, "label": option.label }));
        only(&recording).assert_returns(&options.collect::<Vec<_>>());
    }
}

/// `apply` and `openPicker` of the picker are inside its component, so they are played here and not recorded.
#[test]
fn a_window_is_the_months_that_were_picked() {
    for (_, zone) in in_both_zones("") {
        let local = local(&zone, Locale::En);
        let months = ["2025-10", "2026-2"].map(|value| Month::parse(value).expect("a month"));
        let [november, march] = months;
        let window = window_between(march, november, &local).expect("a window");
        assert_eq!(
            window,
            window_between(november, march, &local).expect("a window")
        );
        assert_eq!(custom_window_label(&window, &local), "Nov 2025 - Mar 2026");
        assert_eq!(Month::of(window.since_ms.get(), &local), Some(november));
        assert_eq!(last_month(&window, &local), Some(march));

        let one: UsageCustomWindow = window_between(november, november, &local).expect("a window");
        assert_eq!(custom_window_label(&one, &local), "Nov 2025");
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    project_id: String,
    status: SessionStatus,
    #[serde(default)]
    transient: bool,
    workflow_id: Option<String>,
    shell_for: Option<ShellPaneOwner>,
    design_agent_for: Option<String>,
}

impl SessionOwner for Row {
    fn is_transient(&self) -> bool {
        self.transient
    }

    fn workflow_id(&self) -> Option<&str> {
        self.workflow_id.as_deref()
    }

    fn shell_for(&self) -> Option<&ShellPaneOwner> {
        self.shell_for.as_ref()
    }

    fn design_agent_for(&self) -> Option<&str> {
        self.design_agent_for.as_deref()
    }
}

impl SessionRow for Row {
    fn id(&self) -> &str {
        &self.id
    }

    fn task_id(&self) -> &str {
        ""
    }

    fn project_id(&self) -> &str {
        &self.project_id
    }

    fn status(&self) -> SessionStatus {
        self.status
    }

    fn started_at(&self) -> &str {
        ""
    }

    fn command_terminal_slot(&self) -> Option<&str> {
        None
    }
}

#[test]
fn the_same_sessions_count_as_live() {
    for case in load("stats-live-sessions") {
        let rows: Vec<Row> = case.argument(0);
        let scope: LiveScope = case.argument(1);
        case.assert_returns(&select_live_session_ids(&rows, &scope));
    }
}

#[test]
fn the_ranges_have_the_same_names() {
    let options = PERIOD_OPTIONS.map(|option| (option.value, option.label.show()));
    only("stats-periods").assert_returns(&options);
}

#[test]
fn background_calls_read_the_same() {
    for case in load("background-metric") {
        let totals: BackgroundCallTotals = case.argument(0);
        case.assert_returns(&background_metric_text(&totals, case.argument(1)));
    }
    for case in load("background-models") {
        let models: Vec<BackgroundModelCount> = case.argument(0);
        let labels: Vec<_> = models.iter().map(background_model_label).collect();
        case.assert_returns(&json!([labels, background_model_line(&models)]));
    }
    for case in load("background-count") {
        case.assert_returns(&format_call_count(case.argument(0)));
    }
    for case in load("background-average") {
        case.assert_returns(&format_average_call_time(
            case.argument(0),
            case.argument(1),
        ));
    }
    for case in load("background-title") {
        let (totals, models): (BackgroundCallTotals, Vec<_>) = (case.argument(0), case.argument(1));
        case.assert_returns(&background_calls_title(&totals, &models));
    }
    for case in load("background-job-title") {
        let (totals, models): (BackgroundCallTotals, Vec<_>) = (case.argument(1), case.argument(2));
        case.assert_returns(&background_job_title(
            &case.argument::<String>(0),
            &totals,
            &models,
        ));
    }
}

#[test]
fn jobs_rank_the_same_and_their_legend_has_the_same_columns() {
    for case in load("background-rank") {
        let jobs: Vec<BackgroundJobUsage> = case.argument(0);
        let ranked = rank_background_jobs(&jobs, case.argument(1));
        let ranked = ranked
            .iter()
            .map(|ranked| json!([ranked.usage.job, ranked.value]));
        case.assert_returns(&ranked.collect::<Vec<_>>());
    }
    for case in load("background-legend") {
        let widths: Vec<f64> = case.argument(0);
        case.assert_returns(&legend_columns(&widths, case.argument(1), case.argument(2)));
    }
}
