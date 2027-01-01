use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{DateForm, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, UsageDayDrill, UsageStatsScopeKind, UsageTimePeriod};
use kangentic_ui_common::page::Timeout;
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;
use kangentic_ui_stores::sessions::SessionField;
use kangentic_ui_stores::usage_dashboard::{CostKnown, LoadStats, UsageDashboard, UsageMetricMode};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;
use kangentic_ui_utils_text::look::motion_reduced::motion_reduced;

use super::background_card::BackgroundCard;
use super::background_history_card::BackgroundHistoryCard;
use super::breakdown_card::BreakdownCard;
use super::chart_card::ChartCard;
use super::charts::kng_bar_chart::KngBarChart;
use super::charts::kng_line_area_chart::KngLineAreaChart;
use super::charts::number::text;
use super::charts::stage::Format;
use super::dates;
use super::design_agents_card::DesignAgentsCard;
use super::kpi_tiles::KpiTiles;
use super::per_project_table::PerProjectTable;
use super::stats_filter_row::StatsFilterRow;
use super::stats_metric_toggle::{StatsMetricToggle, StatsMetricTogglePlaceholder};
use super::stats_scope_picker::{ScopePickerProject, StatsScopePicker};
use super::use_stats_data::{TimePoint, format_bucket_label, use_stats_data};
use crate::every::Every;
use kangentic_ui_settings_panel::app::use_stats_accounts_app;

const LIVE_POLL_MS: i32 = 15_000;
const PERIOD_POLL_MS: i32 = 30_000;
/// How long the sessions have to be quiet before their news is read.
const USAGE_PUSH_DEBOUNCE_MS: i32 = 2_000;
const HOUR_MS: f64 = 3_600_000.0;
const DAY_MS: f64 = 86_400_000.0;

fn axis_cost(value: f64) -> String {
    if value >= 100.0 {
        format!("${}", text(js::round(value)))
    } else if value >= 1.0 {
        format!("${}", js::to_fixed(value, 0))
    } else {
        format!("${}", js::to_fixed(value, 2))
    }
}

fn axis_percent(value: f64) -> String {
    format!("{}%", js::to_fixed(value * 100.0, 1))
}

/// How wide a bucket is, as the titles say it.
struct BucketWidth {
    unit: &'static str,
    minutes: String,
}

impl BucketWidth {
    fn of(bucket_size_ms: f64) -> Self {
        let unit = if bucket_size_ms < HOUR_MS {
            "minutes"
        } else if bucket_size_ms < DAY_MS {
            "hour"
        } else if bucket_size_ms < 7.0 * DAY_MS {
            "day"
        } else {
            "week"
        };
        Self {
            unit,
            minutes: text(js::round(bucket_size_ms / 60_000.0)),
        }
    }
}

/// `motionReduced()`: whether the person wants no movement.
fn is_motion_reduced() -> bool {
    let Some(root) = page::document().and_then(|document| document.document_element()) else {
        return true;
    };
    motion_reduced(root.class_list().contains("no-motion"), || {
        let query = page::window().and_then(|window| {
            let query = window.match_media("(prefers-reduced-motion: reduce)");
            query.ok().flatten()
        });
        query.is_some_and(|query| query.matches())
    })
}

/// Reads the numbers again, unless nobody can see them.
fn refresh(dashboard: &UsageDashboard) {
    if page::document().is_some_and(|document| !document.hidden()) {
        read_again(dashboard);
    }
}

fn read_again(dashboard: &UsageDashboard) {
    drop(dashboard.load_dashboard_stats(LoadStats {
        force: true,
        ..LoadStats::default()
    }));
}

/// Writes the start of a bucket for an axis. It stays the same one while the buckets are as wide.
fn use_bucket_format(bucket_size_ms: f64) -> Format {
    use_memo_with(bucket_size_ms, |bucket_size_ms| {
        let bucket_size_ms = *bucket_size_ms;
        Format::new(move |start| format_bucket_label(start, bucket_size_ms, &LocalTime::now()))
    })
}

/// The card beside the bars: what was spent up to each bucket, or how much of the input came from the cache.
struct OverTime {
    title: String,
    subtitle: Option<String>,
    is_empty: bool,
    empty_message: String,
    test_id: &'static str,
    points: Vec<TimePoint>,
    y_domain: Option<(f64, f64)>,
    y_format: Format,
    x_format: Format,
    series_label: String,
    aria_label: String,
}

fn is_quiet(points: &[TimePoint]) -> bool {
    points.iter().all(|point| point.y == 0.0)
}

/// The usage dashboard under its header.
#[component]
pub fn StatsDashboardBody() -> Element {
    let app = use_stats_accounts_app();
    let dashboard = app.dashboard.clone();
    let store = dashboard.store();
    let period = use_store(store, |state| state.period.clone());
    let scope_kind = use_store(store, |state| state.scope_kind.clone());
    let viewed_project_id = use_store(store, |state| state.viewed_project_id.clone());
    let drill = use_store(store, |state| state.drill);
    let custom_window = use_store(store, |state| state.custom_window);
    let metric = use_store(store, |state| state.metric);
    let error = use_store(store, |state| state.error.clone()).filter(|error| !error.is_empty());
    let index_restarting = use_store(store, |state| state.index_restarting);
    let cost_state = use_store(store, |state| state.cost_known());
    let current_project_id = use_store(app.projects.store(), |state| {
        let project = state.current_project.as_ref();
        project.map(|project| project.id.clone())
    });
    let projects = use_store(app.projects.store(), |state| state.projects.clone());
    let window_resizing = app.open.use_window_resizing();
    let animate = !window_resizing && !is_motion_reduced();

    use_effect_on(period.clone(), {
        let dashboard = dashboard.clone();
        move |period| {
            let screens = Screens::here();
            let interval = if *period == UsageTimePeriod::Live {
                LIVE_POLL_MS
            } else {
                PERIOD_POLL_MS
            };
            Every::new(interval, move || {
                let _screens = screens.enter();
                refresh(&dashboard);
            })
        }
    });
    use_effect_on((), {
        let (dashboard, sessions) = (dashboard.clone(), app.sessions.clone());
        move |()| {
            let screens = Screens::here();
            let debounce = Rc::new(RefCell::new(None::<Timeout>));
            sessions.subscribe(move |_, changed| {
                let is_news = |field: &SessionField| {
                    matches!(field, SessionField::SessionUsage | SessionField::Sessions)
                };
                if !changed.iter().any(is_news) {
                    return;
                }
                let (screens, dashboard) = (screens.clone(), dashboard.clone());
                let next = Timeout::new(USAGE_PUSH_DEBOUNCE_MS, move || {
                    let _screens = screens.enter();
                    refresh(&dashboard);
                });
                debounce.replace(next);
            })
        }
    });

    let effective_project_id = viewed_project_id
        .or(current_project_id)
        .filter(|id| !id.is_empty());
    let effective_scope_kind =
        if scope_kind == UsageStatsScopeKind::Project && effective_project_id.is_some() {
            UsageStatsScopeKind::Project
        } else {
            UsageStatsScopeKind::All
        };
    let cost_known = cost_state == CostKnown::Known;
    let metric = if cost_known {
        metric
    } else {
        UsageMetricMode::Tokens
    };
    let by_cost = metric == UsageMetricMode::Cost;
    let data = use_stats_data(&dashboard, metric);
    let payload = data.payload.clone();
    let loading = payload.is_none() && error.is_none();
    let is_live = period == UsageTimePeriod::Live && drill.is_none() && custom_window.is_none();

    let bucket_size_ms = payload.as_ref().map(|payload| payload.bucket_size_ms.get());
    let cost_bucket_size_ms = payload
        .as_ref()
        .map(|payload| payload.cost_bucket_size_ms.get());
    let x_format = use_bucket_format(bucket_size_ms.unwrap_or(HOUR_MS));
    let cost_x_format = use_bucket_format(cost_bucket_size_ms.unwrap_or(DAY_MS));
    let (cost_format, token_format, percent_format) = use_hook(|| {
        (
            Format::new(axis_cost),
            Format::new(format_token_count),
            Format::new(axis_percent),
        )
    });
    let y_format = if by_cost {
        cost_format
    } else {
        token_format.clone()
    };

    let is_a_day = |size: Option<f64>| drill.is_none() && size == Some(DAY_MS);
    let drills_by_turn = is_a_day(bucket_size_ms);
    let drills_by_time = !is_live
        && if by_cost {
            is_a_day(cost_bucket_size_ms)
        } else {
            drills_by_turn
        };
    let drill_day = use_callback({
        let dashboard = dashboard.clone();
        move |start: f64| {
            dashboard.set_drill(Some(UsageDayDrill {
                day_start_ms: Number::from(start),
            }));
        }
    });
    let drill_label = drill.map(|drill| {
        dates::write(
            drill.day_start_ms.get(),
            DateForm::WeekdayMonthDay,
            &LocalTime::now(),
        )
    });

    let stack = if is_live {
        &data.token_type_stack
    } else if by_cost {
        &data.model_stack
    } else {
        &data.token_model_stack
    };
    let legend: Vec<_> = stack
        .series
        .iter()
        .filter(|entry| stack.rows.iter().any(|row| row.value(&entry.key) > 0.0))
        .collect();
    let cost_bucket = BucketWidth::of(cost_bucket_size_ms.unwrap_or(DAY_MS));
    let token_bucket = BucketWidth::of(bucket_size_ms.unwrap_or(DAY_MS));
    let (stack_title, stack_aria_label) = if is_live {
        (
            t!("Tokens by type"),
            t!("tokens per 5 minutes, stacked by token type"),
        )
    } else if by_cost {
        (
            t!(
                "{costBucketUnit, select, hour {Cost per hour by model} day {Cost per day by model} week {Cost per week by model} other {Cost per {costBucketMinutes} minutes by model}}",
                costBucketUnit = cost_bucket.unit,
                costBucketMinutes = &cost_bucket.minutes
            ),
            t!(
                "{costBucketUnit, select, hour {cost per hour, stacked by model} day {cost per day, stacked by model} week {cost per week, stacked by model} other {cost per {costBucketMinutes} minutes, stacked by model}}",
                costBucketUnit = cost_bucket.unit,
                costBucketMinutes = &cost_bucket.minutes
            ),
        )
    } else {
        (
            t!(
                "{tokenBucketUnit, select, hour {Tokens per hour by model} day {Tokens per day by model} week {Tokens per week by model} other {Tokens per {tokenBucketMinutes} minutes by model}}",
                tokenBucketUnit = token_bucket.unit,
                tokenBucketMinutes = &token_bucket.minutes
            ),
            t!(
                "{tokenBucketUnit, select, hour {tokens per hour, stacked by model} day {tokens per day, stacked by model} week {tokens per week, stacked by model} other {tokens per {tokenBucketMinutes} minutes, stacked by model}}",
                tokenBucketUnit = token_bucket.unit,
                tokenBucketMinutes = &token_bucket.minutes
            ),
        )
    };
    let (burn_title, burn_series_label, burn_aria_label) = if by_cost {
        (
            t!("Burn rate (cost/hr)"),
            t!("cost/hr"),
            t!("Burn rate over time in cost per hour"),
        )
    } else {
        (
            t!("Burn rate (tokens/hr)"),
            t!("tokens/hr"),
            t!("Burn rate over time in tokens per hour"),
        )
    };
    // One card for both, as in the original, so its chart goes on when the metric changes.
    let over_time = if by_cost {
        let points = if is_live {
            &data.cumulative_from_tokens
        } else {
            &data.cumulative
        };
        OverTime {
            title: t!("Cumulative spend"),
            subtitle: None,
            is_empty: is_quiet(points),
            empty_message: if is_live {
                t!("No spend recorded in the last 2 hours")
            } else {
                t!("No usage recorded yet")
            },
            test_id: "chart-cumulative",
            points: points.clone(),
            y_domain: None,
            y_format: y_format.clone(),
            x_format: if is_live {
                x_format.clone()
            } else {
                cost_x_format
            },
            series_label: t!("cumulative cost"),
            aria_label: t!("Cumulative cost over the selected range"),
        }
    } else {
        OverTime {
            title: t!(
                "{tokenBucketUnit, select, hour {Cache hit rate per hour} day {Cache hit rate per day} week {Cache hit rate per week} other {Cache hit rate per {tokenBucketMinutes} minutes}}",
                tokenBucketUnit = token_bucket.unit,
                tokenBucketMinutes = &token_bucket.minutes
            ),
            subtitle: Some(t!("Cache read over all input")),
            is_empty: data.cache_hit_rate.is_empty(),
            empty_message: if is_live {
                t!("No input recorded in the last 2 hours")
            } else {
                t!("No input recorded in this range")
            },
            test_id: "chart-cache-hit-rate",
            points: data.cache_hit_rate.clone(),
            y_domain: Some(data.cache_hit_rate_domain),
            y_format: percent_format,
            x_format: x_format.clone(),
            series_label: t!("cache hit rate"),
            aria_label: t!(
                "{tokenBucketUnit, select, hour {Cache hit rate per hour over the selected range} day {Cache hit rate per day over the selected range} week {Cache hit rate per week over the selected range} other {Cache hit rate per {tokenBucketMinutes} minutes over the selected range}}",
                tokenBucketUnit = token_bucket.unit,
                tokenBucketMinutes = &token_bucket.minutes
            ),
        }
    };
    let by_time_click = drills_by_time.then_some(drill_day);

    let background = payload
        .as_ref()
        .and_then(|payload| payload.background.clone());
    let background_days = background
        .as_ref()
        .map(|background| background.by_day.clone())
        .unwrap_or_default();
    let design_agents = payload
        .as_ref()
        .filter(|_| !is_live)
        .and_then(|payload| payload.design_agents.clone())
        .filter(|design_agents| design_agents.totals.cost_usd.get() > 0.0);
    let per_project = payload
        .as_ref()
        .filter(|_| effective_scope_kind == UsageStatsScopeKind::All)
        .and_then(|payload| payload.per_project.clone());
    let skipped: Vec<String> = payload
        .iter()
        .flat_map(|payload| payload.skipped_projects.iter().flatten())
        .map(|project| {
            let names = [&project.project_name, &project.project_id];
            let name = names.into_iter().find(|name| !name.is_empty());
            name.cloned().unwrap_or_default()
        })
        .collect();
    let picker_projects: Vec<_> = projects
        .iter()
        .map(|project| ScopePickerProject {
            id: project.id.clone(),
            name: project.name.clone(),
        })
        .collect();
    let has_subagents = !data.by_subagent_slices.is_empty();
    // One for each handler below.
    let [
        all,
        one,
        toggled,
        by_period,
        by_window,
        whole,
        undrilled,
        retried,
    ] = std::array::from_fn(|_| dashboard.clone());
    rsx! {
        div { class: "flex items-center gap-3 flex-wrap px-4 pt-3 pb-2 flex-shrink-0",
            StatsScopePicker {
                projects: picker_projects,
                active_project_id: effective_project_id
                    .clone()
                    .filter(|_| effective_scope_kind == UsageStatsScopeKind::Project),
                onselectall: move |()| all.set_scope_kind(UsageStatsScopeKind::All),
                onselectproject: move |id: String| one.set_viewed_project(Some(&id)),
            }
            if cost_known {
                StatsMetricToggle {
                    metric,
                    onchange: move |metric| {
                        toggled.set(|state| state.metric = metric);
                    },
                }
            }
            if cost_state == CostKnown::Awaiting {
                StatsMetricTogglePlaceholder {}
            }
            div { class: "h-4 w-px bg-edge/60 flex-shrink-0", aria_hidden: "true" }
            StatsFilterRow {
                period: period.clone(),
                onperiodchange: move |period| by_period.set_period(period),
                custom_window,
                oncustomwindowapply: move |custom_window| by_window.set_custom_window(Some(custom_window)),
                oncustomwindowclear: move |()| whole.set_custom_window(None),
                drill_label,
                ondrillclear: move |()| undrilled.set_drill(None),
            }
        }
        div { class: "flex-1 overflow-y-auto px-4 pb-4 space-y-3",
            if let Some(error) = error {
                div {
                    class: "bg-surface-raised border border-edge rounded-lg px-3 py-2 text-xs text-red-400 flex items-center gap-3",
                    "data-testid": "stats-error",
                    span { class: "flex-1", {t!("Failed to load usage stats: {error}", error = error)} }
                    button {
                        r#type: "button",
                        onclick: move |_| read_again(&retried),
                        class: "text-fg-muted hover:text-fg cursor-pointer",
                        {t!("Retry", context: "Action")}
                    }
                }
            }
            if index_restarting {
                p { class: "text-xs text-fg-muted", "data-testid": "stats-index-restarting",
                    {t!("The Knowledge Graph index is restarting. The figures refresh when it is back.")}
                }
            }
            KpiTiles {
                payload: payload.clone(),
                period: period.clone(),
                scope_kind: effective_scope_kind,
                effective_project_id,
                include_live: drill.is_none() && custom_window.is_none(),
                has_custom_window: custom_window.is_some(),
                metric,
                token_sparkline: data.token_sparkline.clone(),
                cost_sparkline: data.cost_sparkline.clone(),
                burn_sparkline: data.burn_rate.clone(),
                animate,
                loading,
            }
            BackgroundCard { background, metric, loading }
            if let Some(design_agents) = design_agents {
                DesignAgentsCard { design_agents, metric }
            }
            div { class: "grid grid-cols-1 lg:grid-cols-2 gap-3",
                ChartCard {
                    title: stack_title,
                    loading,
                    empty: !loading && stack.is_empty(),
                    empty_message: if is_live {
                        t!("No agent turns recorded in the last 2 hours")
                    } else {
                        t!("No usage recorded yet")
                    },
                    test_id: "chart-daily",
                    div { class: "h-full flex flex-col",
                        if legend.len() > 1 {
                            div {
                                class: "flex flex-wrap gap-x-3 gap-y-0.5 mb-1 flex-shrink-0",
                                "data-testid": "chart-daily-legend",
                                for entry in legend {
                                    span {
                                        key: "{entry.key}",
                                        class: "flex items-center gap-1 text-[11px] text-fg-muted",
                                        span {
                                            aria_hidden: "true",
                                            class: "inline-block w-2 h-2 rounded-full flex-shrink-0",
                                            style: "background-color:var({entry.color_var})",
                                        }
                                        {entry.label.clone()}
                                    }
                                }
                            }
                        }
                        div { class: "flex-1 min-h-0",
                            KngBarChart {
                                series: stack.series.clone(),
                                rows: stack.rows.clone(),
                                y_formatter: if is_live { token_format } else { y_format.clone() },
                                aria_label: stack_aria_label,
                                on_bucket_click: by_time_click,
                                animate,
                            }
                        }
                    }
                }
                ChartCard {
                    title: over_time.title,
                    subtitle: over_time.subtitle,
                    loading,
                    empty: !loading && over_time.is_empty,
                    empty_message: over_time.empty_message,
                    test_id: over_time.test_id,
                    KngLineAreaChart {
                        points: over_time.points,
                        y_domain: over_time.y_domain,
                        color_var: "--kng-accent",
                        y_formatter: over_time.y_format,
                        x_formatter: over_time.x_format,
                        series_label: over_time.series_label,
                        aria_label: over_time.aria_label,
                        on_bucket_click: by_time_click,
                        animate,
                    }
                }
            }
            div {
                class: if has_subagents {
                    "grid grid-cols-1 lg:grid-cols-4 gap-3"
                } else {
                    "grid grid-cols-1 lg:grid-cols-3 gap-3"
                },
                BreakdownCard {
                    title: t!("By agent"),
                    slices: data.by_agent_slices.clone(),
                    cost_known,
                    loading,
                    test_id: "breakdown-agent",
                    metric,
                    animate,
                }
                BreakdownCard {
                    title: t!("By model"),
                    slices: data.by_model_slices.clone(),
                    cost_known,
                    loading,
                    test_id: "breakdown-model",
                    metric,
                    animate,
                }
                BreakdownCard {
                    title: t!("By effort"),
                    slices: data.by_effort_slices.clone(),
                    cost_known,
                    loading,
                    test_id: "breakdown-effort",
                    metric,
                    animate,
                }
                if has_subagents {
                    BreakdownCard {
                        title: t!("By subagent"),
                        slices: data.by_subagent_slices.clone(),
                        cost_known: false,
                        loading,
                        test_id: "breakdown-subagent",
                        metric,
                        animate,
                    }
                }
            }
            ChartCard {
                title: burn_title,
                loading,
                empty: !loading && is_quiet(&data.burn_rate),
                empty_message: t!("No agent turns recorded in this range"),
                body_class: "h-52",
                test_id: "chart-burn-rate",
                KngLineAreaChart {
                    points: data.burn_rate.clone(),
                    color_var: "--kng-accent",
                    y_formatter: y_format,
                    x_formatter: x_format,
                    series_label: burn_series_label,
                    aria_label: burn_aria_label,
                    on_bucket_click: drills_by_turn.then_some(drill_day),
                    animate,
                }
            }
            if !background_days.is_empty() {
                BackgroundHistoryCard { days: background_days }
            }
            if let Some(projects) = per_project {
                PerProjectTable {
                    projects,
                    metric,
                    onprojectclick: move |id: String| dashboard.set_viewed_project(Some(&id)),
                }
            }
            if !skipped.is_empty() {
                div { class: "text-[11px] text-fg-faint", "data-testid": "stats-skipped-projects",
                    {
                        t!(
                            "{skippedCount, plural, one {Skipped # project with an unreadable database: {skippedNames}} other {Skipped # projects with unreadable databases: {skippedNames}}}",
                            skippedCount = skipped.len(), skippedNames = skipped.join(", ")
                        )
                    }
                }
            }
            AboutTheseNumbers {}
        }
    }
}

#[component]
fn AboutTheseNumbers() -> Element {
    let label = [
        t!(
            "Cost is API-equivalent list price for the tokens each agent reported, not what a subscription was billed; subscription sessions may report $0."
        ),
        t!(
            "Cost covers finalized sessions plus any currently running, refreshed live as they progress."
        ),
        t!(
            "Tokens are counted per turn and kept apart by type, because cache reads are far larger and far cheaper than fresh input. Per-turn counting started later than cost, so a long range covers less of it."
        ),
        t!(
            "Avg Active is time the agent was working, over the sessions with activity tracking, which is fewer than the Sessions count."
        ),
        t!(
            "Background calls are headless agent calls Kangentic makes for you, such as Condition checks and task titles. None is a session, so none is in the session figures."
        ),
        t!(
            "Designers draw each task's designs. They are sessions, so their spend is in every figure above, outside Live."
        ),
    ];
    rsx! {
        Tooltip {
            label: label.join("\n"),
            draw: move |tip: Vec<Attribute>| rsx! {
                p {
                    class: "flex items-center gap-1.5 text-[11px] text-fg-faint w-fit cursor-help",
                    "data-testid": "stats-about-numbers",
                    ..tip,
                    Icon { icon: INFO, size: 12.0 }
                    {t!("About these numbers")}
                }
            },
        }
    }
}
