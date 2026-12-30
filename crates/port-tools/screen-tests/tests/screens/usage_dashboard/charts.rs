//! The charts and lists, which show cost or tokens, and when they move.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use super::{App, FIGURES};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};

/// The class of the page while the setting has its animations off.
const NO_MOTION: &str = r"(^|\s)no-motion(\s|$)";

pub fn rings_follow_the_metric() {
    let app = App::on_usage(&[]);
    let row = app.get("breakdown-agent-row").first();
    let value = row.get_by_test_id("breakdown-agent-row-value");
    // In the middle stands the share of the first agent: $11.00 of $12.34. The other figure is in the tip.
    expect(&app.get("breakdown-agent"))
        .timeout(FIGURES)
        .to_contain_text("89%");
    expect(&value).to_have_text("$11.00");
    expect(&row).to_have_accessible_description("Claude: $11.00, 166k tokens");

    // 166k of 192k.
    app.choose_metric("Tokens");
    app.expect_words("breakdown-agent", "86%");
    app.expect_no_words("breakdown-agent", "89%");
    expect(&value).to_have_text("166k");
    expect(&row).to_have_accessible_description("Claude: 166k tokens, $11.00");
}

/// What the rows of a list stand for, in their order right now.
#[track_caller]
fn slices(rows: &Locator) -> Value {
    rows.evaluate_all("(all) => all.map((one) => one.getAttribute('data-slice-id'))")
}

pub fn all_follow_the_metric() {
    let app = App::on_usage(&[]);
    app.choose_week();
    app.choose_all_projects();
    let efforts = app.get("breakdown-effort-row");
    let models = app.get("breakdown-model-row");
    let first_project = app.get("per-project-row").first();

    expect(&app.get("kpi-burn-rate-value"))
        .timeout(FIGURES)
        .to_contain_text("$");
    app.expect_words("kpi-burn-rate", "tokens/hr");
    app.expect_words("chart-daily", "Cost per day by model");
    app.expect_words("chart-cumulative", "Cumulative spend");
    expect(&efforts).to_have_count(3);
    assert_eq!(slices(&efforts), json!(["high", "low", "(default)"]));
    app.expect_words("per-project-table", "Cost Share");
    app.expect_no_words("per-project-table", "Token Share");
    // The last one has a cost and no tokens, so only this view has it.
    assert_eq!(
        slices(&models),
        json!(["mock-model-large", "mock-model-small", "mock-model-legacy"])
    );
    let tool_calls = app
        .get("per-project-table")
        .locator(r#"th:has-text("Tool Calls")"#);
    tool_calls.click();
    tool_calls.click();
    expect(&first_project).to_contain_text("Other Project");

    app.choose_metric("Tokens");
    app.expect_no_words("kpi-burn-rate-value", "$");
    app.expect_words("kpi-burn-rate", "tokens/hr");
    app.expect_words("kpi-burn-rate", "$");
    app.expect_words("chart-daily", "Tokens per hour by model");
    app.expect_words("chart-daily-legend", "Mock Large");
    app.expect_no_words("chart-daily-legend", "Mock Legacy");
    assert_eq!(
        slices(&models),
        json!(["mock-model-large", "mock-model-small"])
    );
    app.expect_words("chart-cache-hit-rate", "Cache hit rate per hour");
    app.expect_axis_of_hit_rate();
    app.expect_none("chart-cumulative");
    assert_eq!(slices(&efforts), json!(["high", "(default)", "low"]));
    app.expect_words("per-project-table", "Token Share");
    app.expect_words("per-project-table", "Cache Read");
    app.expect_no_words("per-project-table", "Cost Share");
    app.expect_words("per-project-table", "2.5M");
    // The order that the user chose stays.
    expect(&first_project).to_contain_text("Other Project");
}

/// Whether it is a percentage with one digit after the point, such as `64.2%`.
fn is_percentage(label: &str) -> bool {
    let is_digits = |text: &str| text.chars().all(|letter| letter.is_ascii_digit());
    label
        .strip_suffix('%')
        .and_then(|number| number.split_once('.'))
        .is_some_and(|(whole, part)| {
            (1..=3).contains(&whole.len()) && part.len() == 1 && is_digits(whole) && is_digits(part)
        })
}

impl App {
    /// The axis of the hit rate goes around the values, which lie between 67.1% and 80.6%. From 0 to 100 the line would look flat. The
    /// chart chooses the labels by itself, so there is some room.
    #[track_caller]
    fn expect_axis_of_hit_rate(&self) {
        let labels = self.page.locator(
            r#"[data-testid="chart-cache-hit-rate"] .recharts-yAxis-tick-labels .recharts-cartesian-axis-tick-value"#,
        );
        let labels = poll(|| labels.all_text_contents())
            .timeout(FIGURES)
            .until(|labels| labels.len() > 1);
        for label in &labels {
            assert!(is_percentage(label), "{label}");
        }
        let percentages: Vec<f64> = labels
            .iter()
            .filter_map(|label| label.trim_end_matches('%').parse().ok())
            .collect();
        let highest = percentages.iter().copied().fold(f64::MIN, f64::max);
        let lowest = percentages.iter().copied().fold(f64::MAX, f64::min);
        assert!(highest <= 90.0, "{labels:?}");
        assert!(lowest >= 60.0, "{labels:?}");
    }

    /// The library moves the charts by itself, whatever the styles of the page say. Each chart says in `data-animated` whether it may.
    #[track_caller]
    fn expect_charts_move(&self, wanted: bool) {
        for card in ["chart-daily", "chart-cumulative", "chart-burn-rate"] {
            expect(&self.get(card).locator("[data-animated]"))
                .timeout(FIGURES)
                .to_have_attribute("data-animated", wanted.to_string());
        }
    }

    /// The setting Animations, as the switch for it writes it.
    #[track_caller]
    fn set_animations(&self, are_on: bool) {
        self.page.evaluate_with(
            "async (animationsEnabled) => {
              await window.electronAPI.config.set({ animationsEnabled });
              await window.__zustandStores?.config.getState().loadConfig();
            }",
            are_on,
        );
    }
}

/// A chart reads the setting only when it is drawn, so the page is closed and opened again after each change.
pub fn animations_setting() {
    let app = App::on_usage(&[]);
    let html = app.page.locator("html");
    // In Live a card can be empty.
    app.choose_week();
    app.expect_charts_move(true);

    app.close_usage();
    app.set_animations(false);
    expect(&html).to_have_class(pattern(NO_MOTION, ""));
    app.open_usage();
    app.expect_charts_move(false);

    app.close_usage();
    app.set_animations(true);
    expect(&html).not().to_have_class(pattern(NO_MOTION, ""));
    app.open_usage();
    app.expect_charts_move(true);
}

pub fn reduced_motion() {
    let app = App::on_usage(&[]);
    app.choose_week();
    app.expect_charts_move(true);

    app.close_usage();
    app.page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    let is_reduced = app
        .page
        .evaluate("() => matchMedia('(prefers-reduced-motion: reduce)').matches");
    assert_eq!(is_reduced, true);
    // The setting of the app stays on.
    expect(&app.page.locator("html"))
        .not()
        .to_have_class(pattern(NO_MOTION, ""));
    app.open_usage();
    app.expect_charts_move(false);
}

/// Live has no cost for each day, so its two cards are drawn from the turns. They were empty once.
pub fn live() {
    live_with_turns();
    live_without_turns();
}

fn live_with_turns() {
    let app = App::on_usage(&[]);
    let daily = app.get("chart-daily");
    expect(&daily)
        .timeout(FIGURES)
        .to_contain_text("Tokens by type");
    for kind in ["Input", "Output", "Cache read", "Cache write"] {
        app.expect_words("chart-daily-legend", kind);
    }
    app.expect_no_words("chart-daily-legend", "Mock Large");

    // A bar is five minutes, so a click on it opens no day.
    daily.locator(".recharts-rectangle").first().click();
    expect(&app.get("stats-drill-chip"))
        .timeout(2_000)
        .not()
        .to_be_visible();
    let cumulative = app.get("chart-cumulative");
    expect(&cumulative).not().to_contain_text("recorded");
    expect(&cumulative.locator(".recharts-area-area"))
        .timeout(10_000)
        .to_be_visible();
    for card in [&cumulative, &daily] {
        expect(&card.locator(r#"[role="img"]"#))
            .not()
            .to_have_class(pattern("cursor-pointer", ""));
    }

    app.choose_metric("Tokens");
    expect(&cumulative).to_have_count(0);
    let hit_rate = app.get("chart-cache-hit-rate");
    expect(&hit_rate).not().to_contain_text("recorded");
    expect(&hit_rate.locator(".recharts-area-area"))
        .timeout(10_000)
        .to_be_visible();
    expect(&daily).to_contain_text("Tokens by type");
}

fn live_without_turns() {
    let app = App::on_usage_with("emptyLive");
    expect(&app.get("chart-daily"))
        .timeout(FIGURES)
        .to_contain_text("No agent turns recorded in the last 2 hours");
    app.expect_words(
        "chart-cache-hit-rate",
        "No input recorded in the last 2 hours",
    );
}
