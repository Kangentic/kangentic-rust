//! What the app itself spends: the calls it makes in the background, by job, and the agents that draw designs.
use serde_json::{Value, json};

use super::{App, FIGURES};
use crate::app::{WINDOW, WINDOW_FLOOR};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};

/// How many columns the legend has when all of it stands in one line.
const ONE_LINE: &str = "5";

impl App {
    /// The jobs in the legend, in their order.
    #[track_caller]
    fn legend_jobs(&self) -> Value {
        self.page
            .locator(r#"[data-testid="background-legend"] > [data-testid^="background-job-"]"#)
            .evaluate_all(
                "(all) => all.map((one) => one.dataset.testid.replace('background-job-', ''))",
            )
    }

    #[track_caller]
    fn expect_legend_jobs(&self, jobs: &[&str]) {
        poll(|| self.legend_jobs()).to_be(json!(jobs));
    }

    /// The value that the legend has for a job.
    #[track_caller]
    fn expect_job(&self, job: &str, value: &str) {
        self.expect_text(&format!("background-job-{job}-value"), value);
    }

    /// The bands of all jobs in the lane.
    fn bands(&self) -> Locator {
        self.page.locator(r#"[data-testid^="background-band-"]"#)
    }

    #[track_caller]
    fn band_width(&self, job: &str) -> f64 {
        self.get(&format!("background-band-{job}"))
            .evaluate("(band) => band.getBoundingClientRect().width")
            .as_f64()
            .expect("a width is a number")
    }

    /// Waits until the bands of the two largest jobs are as wide as their shares. A small one is no measure, because it has a least width.
    #[track_caller]
    fn expect_band_ratio(&self, wanted: f64) {
        let ratio = || self.band_width("task_summary") / self.band_width("condition_check");
        poll(ratio).until(|seen| (seen - wanted).abs() < 0.05);
    }

    #[track_caller]
    fn legend_columns(&self) -> Option<String> {
        self.get("background-legend")
            .get_attribute("data-legend-columns")
    }

    /// How far each entry of the legend stands out of the card, in pixels.
    #[track_caller]
    fn legend_overflow(&self) -> Vec<f64> {
        let pixels = self.get("background-card").evaluate(
            r#"(card) => {
              const room = card.getBoundingClientRect();
              return Array.from(card.querySelectorAll('[data-testid="background-legend"] > *'), (entry) => {
                const box = entry.getBoundingClientRect();
                return Math.max(0, box.right - room.right, room.left - box.left);
              });
            }"#,
        );
        serde_json::from_value(pixels).expect("a list of numbers")
    }

    /// Puts these jobs in place of those of the mock.
    #[track_caller]
    fn seed_jobs(&self, jobs: &[Value]) {
        let function = include_str!("../seeds/usage_dashboard_background_jobs.js");
        self.page.evaluate_with(function.trim_end(), jobs);
    }
}

pub fn card_and_history() {
    let app = App::on_usage(&[]);
    app.choose_week();
    expect(&app.get("background-total-value"))
        .timeout(FIGURES)
        .to_have_text("$0.25");
    app.expect_words("background-total", "32 calls");
    app.expect_words("background-total", "91k tokens");
    // What the card is stands in a tip, and takes no line.
    app.expect_no_words("background-card", "Headless agent calls");
    app.expect_description(
        "background-card-about",
        "Headless agent calls Kangentic makes for you, kept out of the totals above",
    );

    // The most expensive one first, and the one that nobody reported last. One with no calls is left out.
    app.expect_legend_jobs(&[
        "task_summary",
        "condition_check",
        "task_title",
        "workflow_step",
        "terminal_name",
    ]);
    app.expect_none("background-job-git_draft");
    expect(&app.bands()).to_have_count(4);
    app.expect_none("background-band-terminal_name");
    app.expect_band_ratio(0.15 / 0.07);

    let tip_of = |job: &str| {
        let entry = app.get(&format!("background-job-{job}"));
        entry.get_attribute("aria-description").unwrap_or_default()
    };
    app.expect_job("condition_check", "$0.07");
    let tip = tip_of("condition_check");
    assert!(
        tip.contains("Condition checks, Haiku 5.5. 21 calls."),
        "{tip}"
    );
    // This agent reports no usage. A zero would say that the calls cost nothing.
    app.expect_job("terminal_name", "-");
    let tip = tip_of("terminal_name");
    assert!(
        tip.contains("Terminal names, Codex default. 2 calls."),
        "{tip}"
    );
    assert!(tip.contains("Codex reported no usage"), "{tip}");
    // None of it is in the tiles.
    app.expect_words("kpi-cost-value", "$12.34");
    app.expect_words("kpi-tokens-value", "80k");

    // A row for each day and job.
    let rows = app.get("background-history-row");
    expect(&rows).to_have_count(6);
    expect(&rows.first()).to_contain_text("Task summaries");
    expect(&rows.first()).to_contain_text("Sonnet 5.5");
    app.expect_words("background-history", "Codex default");

    app.choose_metric("Tokens");
    app.expect_text("background-total-value", "91k");
    app.expect_words("background-total", "$0.25");
    app.expect_job("condition_check", "44.9k");
    app.expect_job("terminal_name", "-");
    app.expect_legend_jobs(&[
        "condition_check",
        "task_summary",
        "workflow_step",
        "task_title",
        "terminal_name",
    ]);
    app.expect_band_ratio(35_000.0 / 44_940.0);

    // In a narrow window the legend gets columns. It does not wrap, and nothing stands out of the card.
    expect(&app.get("background-legend")).to_have_attribute("data-legend-columns", ONE_LINE);
    app.page.set_viewport_size(700, 800);
    poll(|| app.legend_columns()).until(|seen| seen.as_deref() != Some(ONE_LINE));
    let columns = app.legend_columns().unwrap_or_default();
    assert!(
        columns.parse::<u32>().is_ok_and(|count| count > 1),
        "{columns}"
    );
    let overflow = app.legend_overflow();
    assert!(
        !overflow.is_empty() && overflow.iter().all(|pixels| *pixels < 1.0),
        "{overflow:?}"
    );
}

pub fn long_names() {
    let app = App::on_board(&[include_str!("../seeds/usage_dashboard_russian.js")]);
    app.page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    app.open_usage();
    app.page
        .locator(r#"[data-testid="stats-period-group"] button"#)
        .last()
        .click();
    let job = app.get("background-job-task_summary");
    expect(&job).timeout(FIGURES).to_be_visible();
    // The names are the translated ones.
    expect(&job).not().to_contain_text("Task summaries");
    expect(&job).to_contain_text(pattern("[а-я]", ""));
    expect(&app.get("background-legend"))
        .to_have_attribute("data-legend-columns", pattern("^[1-4]$", ""));
    poll(|| app.legend_overflow())
        .until(|seen| !seen.is_empty() && seen.iter().all(|pixels| *pixels < 1.0));
}

/// The agents that draw designs are part of the totals, unlike the calls in the background.
pub fn design_agents() {
    let app = App::on_usage(&[]);
    // Live has the running sessions, and none of these.
    expect(&app.get("kpi-cost"))
        .timeout(FIGURES)
        .to_be_visible();
    app.expect_no_words("kpi-cost", "Designers");
    app.expect_none("design-agents-card");

    app.choose_week();
    expect(&app.get("kpi-cost"))
        .timeout(FIGURES)
        .to_contain_text("$12.34");
    app.expect_words("kpi-cost", "incl. $2.40 Designers");
    app.expect_text("design-agents-total-value", "$2.40");
    app.expect_words("design-agents-total", "36 tool calls");
    app.expect_words("design-agents-total", "24k tokens");
    app.expect_description(
        "design-agents-card-about",
        "The agents that draw each task's designs, already counted in the totals above",
    );
    // One entry for each model and effort. An effort that the agent chose by itself is the default.
    let entries = app
        .get("design-agents-card")
        .get_by_test_id("design-agents-entry");
    expect(&entries).to_have_texts(&["Mock Large High$1.90", "Mock Large default$0.50"]);
    expect(&entries.first())
        .to_have_accessible_description("Mock Large High: $1.90, 28 tool calls, 18.6k tokens");

    app.choose_metric("Tokens");
    app.expect_text("design-agents-total-value", "24k");
    app.expect_words("design-agents-total", "$2.40");
    expect(&entries).to_have_texts(&["Mock Large High18.6k", "Mock Large default5.4k"]);
}

/// Three calls whose agent said that they cost nothing.
fn free_job() -> Value {
    json!({
        "job": "condition_check", "calls": 3, "reportedCalls": 3, "costUsd": 0, "inputTokens": 100, "outputTokens": 10,
    })
}

/// Two calls whose agent said nothing.
fn silent_job() -> Value {
    json!({
        "job": "terminal_name", "calls": 2, "reportedCalls": 0, "costUsd": null, "inputTokens": 0, "outputTokens": 0,
    })
}

pub fn zero_has_no_band() {
    let app = App::on_board(&[]);
    app.seed_jobs(&[
        json!({
            "job": "task_summary", "calls": 2, "reportedCalls": 2, "costUsd": 0.15, "inputTokens": 32_000, "outputTokens": 3_000,
        }),
        json!({
            "job": "workflow_step", "calls": 4, "reportedCalls": 4, "costUsd": 0.05, "inputTokens": 8_000, "outputTokens": 180,
        }),
        free_job(),
        silent_job(),
    ]);
    app.open_usage();
    app.choose_week();
    expect(&app.get("background-job-task_summary-value"))
        .timeout(FIGURES)
        .to_have_text("$0.15");
    app.expect_job("condition_check", "$0.00");
    app.expect_none("background-band-condition_check");
    app.expect_none("background-band-terminal_name");
    expect(&app.bands()).to_have_count(2);

    // The swatch has the color of the band. Without a band it is hollow.
    let swatch = |job: &str| app.get(&format!("background-job-{job}-swatch"));
    let hollow = || pattern("border-fg-faint", "");
    expect(&swatch("task_summary")).to_have_class(pattern("bg-chart-3", ""));
    expect(&swatch("task_summary"))
        .not()
        .to_have_class(hollow());
    expect(&swatch("workflow_step")).to_have_class(pattern("bg-chart-2", ""));
    for job in ["condition_check", "terminal_name"] {
        expect(&swatch(job)).to_have_class(hollow());
        expect(&swatch(job))
            .not()
            .to_have_class(pattern("bg-chart-", ""));
    }
    app.expect_job("terminal_name", "-");
}

pub fn empty_lane() {
    let app = App::on_board(&[]);
    app.seed_jobs(&[free_job(), silent_job()]);
    app.open_usage();
    app.choose_week();
    expect(&app.get("background-job-condition_check-value"))
        .timeout(FIGURES)
        .to_have_text("$0.00");
    let lane = app.get("background-lane");
    expect(&lane).to_be_visible();
    expect(&app.bands()).to_have_count(0);
    expect(&lane.locator("> *")).to_have_count(1);
}

/// The texts of cost and of tokens are not equally long. In a window where only one of them fits in a line, each click on the metric has to
/// lay the legend out anew, although its own size stays.
pub fn legend_measures_again() {
    let app = App::on_usage(&[]);
    app.choose_week();
    let legend = app.get("background-legend");
    // What all entries need in one line, with 20 pixels between two, and what they have.
    let measure = || -> (u32, u32) {
        let widths = legend.evaluate(
            "(element) => {
              const widths = Array.from(element.children, (entry) => entry.offsetWidth);
              const needed = widths.reduce((sum, width) => sum + width, 0) + 20 * (widths.length - 1);
              return [needed, element.clientWidth];
            }",
        );
        serde_json::from_value(widths).expect("two whole numbers")
    };
    expect(&app.get("background-job-task_summary-value"))
        .timeout(FIGURES)
        .to_have_text("$0.15");
    let (cost, room) = measure();
    app.choose_metric("Tokens");
    app.expect_job("task_summary", "35k");
    let (tokens, _) = measure();
    app.choose_metric("Cost");
    app.expect_job("task_summary", "$0.15");
    assert!(
        cost.abs_diff(tokens) > 8,
        "no window lies between {cost} and {tokens}"
    );

    // The legend is as much narrower than the window as before, so the window can give it a room between the two.
    let target = u32::midpoint(cost, tokens);
    app.page.set_viewport_size(WINDOW.0 - room + target, 800);
    poll(|| measure().1).to_be(target);
    let expect_layout = |fits: bool| {
        poll(|| app.legend_columns()).until(|seen| {
            seen.as_deref()
                .is_some_and(|seen| (seen == ONE_LINE) == fits)
        });
        assert_eq!(measure().1, target);
    };
    let does_cost_fit = cost < tokens;
    expect_layout(does_cost_fit);
    app.choose_metric("Tokens");
    expect_layout(!does_cost_fit);
    app.choose_metric("Cost");
    expect_layout(does_cost_fit);
}
