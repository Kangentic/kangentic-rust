//! What the page says when a figure is missing. A dash is not a zero, and a sum of half the sessions is no sum.
use super::{App, FIGURES};
use crate::expect::expect;
use crate::locator::Find;

pub fn nothing_recorded() {
    let app = App::on_usage_with("empty");
    // Nobody has measured any tokens, which is not the same as none.
    expect(&app.get("kpi-tokens-value"))
        .timeout(FIGURES)
        .to_have_text("-");
    app.expect_words("kpi-cost-value", "$0.00");
    app.expect_words("chart-burn-rate", "No agent turns recorded");
    app.expect_words("breakdown-model", "No usage recorded yet");
    app.expect_text("background-card-empty", "No background calls in this range");
    app.expect_none("background-history");
    app.expect_none("design-agents-card");
    app.expect_no_words("kpi-cost", "Designers");
}

/// While the part that reads the index is down, an answer has too little in it. It must not take the place of good figures, and it is
/// neither an error nor the fault of a project.
pub fn restarting_index() {
    let app = App::on_usage_with("restarting");
    let notice = app.get("stats-index-restarting");
    let read_again = |is_restarting: bool| {
        app.page.evaluate_with(
            "async (isRestarting) => {
              window.electronAPI.usage.__dashboardStatsFixture = isRestarting ? window.__seededStats : null;
              await window.__zustandStores.usageDashboard.getState().loadDashboardStats({ force: true });
            }",
            is_restarting,
        );
    };

    // With nothing read before, the cards still wait. They do not say that there is nothing.
    expect(&notice).timeout(FIGURES).to_have_text(
        "The Knowledge Graph index is restarting. The figures refresh when it is back.",
    );
    let burn_rate = app.get("chart-burn-rate");
    expect(&burn_rate.get_by_test_id("chart-card-loading")).to_be_visible();
    expect(&burn_rate)
        .not()
        .to_contain_text("No agent turns recorded");
    app.expect_none("stats-skipped-projects");
    app.expect_none("stats-error");

    read_again(false);
    expect(&notice).to_have_count(0);
    let cost = app.get("kpi-cost-value");
    expect(&cost).timeout(FIGURES).to_contain_text("$");
    let good = cost.text_content();

    read_again(true);
    expect(&notice).to_be_visible();
    expect(&cost).to_have_text(&good);
    app.expect_none("stats-error");
}

pub fn no_cost_and_no_model() {
    let app = App::on_usage_with("noCostNoModel");
    // With no cost there is no choice between cost and tokens, and no dollar in any place.
    expect(&app.get("kpi-burn-rate-value"))
        .timeout(FIGURES)
        .to_have_text("1.8k");
    app.expect_words("kpi-burn-rate", "tokens/hr");
    app.expect_no_words("kpi-burn-rate", "$");
    expect(&app.get("stats-metric-group")).not().to_be_visible();
    app.expect_words("chart-cache-hit-rate", "Cache hit rate per hour");
    app.expect_none("chart-cumulative");

    // A missing model is unknown. A missing effort is the default, which is a choice like the others.
    for (list, name) in [
        ("breakdown-model-row", "(unknown)"),
        ("breakdown-agent-row", "Aider"),
        ("breakdown-effort-row", "(default)"),
    ] {
        expect(&app.get(list).first()).to_contain_text(name);
    }
}
