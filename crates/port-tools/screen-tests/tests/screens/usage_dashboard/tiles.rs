//! The tiles at the top. Two that count from another day, or other sessions, say so.
use serde_json::{Value, json};

use super::{App, FIGURES};
use crate::expect::expect;
use crate::locator::pattern;

pub fn active_now() {
    let app = App::on_usage(&[include_str!("../seeds/usage_dashboard_live_session.js")]);
    expect(&app.get("kpi-sessions"))
        .timeout(FIGURES)
        .to_contain_text("1 active now");
}

/// Cost goes back to the first session of a project, and tokens only to the day since when each turn is written down. Without a note,
/// tokens of fewer days would look like those of the whole range.
pub fn tokens_began_later() {
    let app = App::on_usage_with("tokensBeganLater");
    // Out of Live, where the cost is that of running sessions only.
    app.choose_week();
    let tokens = app.get("kpi-tokens");
    expect(&tokens).timeout(FIGURES).to_be_visible();
    // Without the date, which is written as the computer writes it.
    let tip = tokens.get_attribute("aria-description").unwrap_or_default();
    assert!(tip.contains("Per-turn capture starts"), "{tip}");
    assert!(
        tip.contains("covers less of the range than Cost does"),
        "{tip}"
    );
    app.expect_words("kpi-cost-value", "$40.00");
}

pub fn active_time_and_subagents() {
    let app = App::on_usage(&[]);
    app.choose_week();

    // 90 minutes of work and 30 of waiting, over the 6 sessions whose activity was followed.
    expect(&app.get("kpi-avg-session"))
        .timeout(FIGURES)
        .to_contain_text("15m");
    app.expect_words("kpi-avg-session", "5m 0s waiting");
    app.expect_description(
        "kpi-avg-session",
        "Time the agent was working per session, and under it the time it waited on you. Covers the 6 session(s) with activity \
         tracking in this range, which is fewer than the Sessions tile counts.",
    );

    // What subagents used is beside the other totals and not in them. The rise is against the range before.
    expect(&app.get("kpi-subagents"))
        .timeout(FIGURES)
        .to_contain_text("225k");
    app.expect_words("kpi-subagents", "8 subagents");
    app.expect_no_words("kpi-subagents", "cached");
    app.expect_words("kpi-subagents", "+21%");
    app.expect_description(
        "kpi-subagents",
        "Fresh input and output from 190 subagent turn(s). The Tokens tile is main-thread only, so these are on top of it; the \
         session's reported Cost already covers them. 5.2M cache read. 2 of 8 were spawned by another subagent.",
    );
    app.expect_words("kpi-tokens-value", "80k");
    expect(&app.get("breakdown-subagent")).to_be_visible();
    for kind in ["review-finder", "test-builder", "Explore"] {
        app.expect_words("breakdown-subagent", kind);
    }
}

/// The line under the average is the time that the agent waited. With no session whose activity was followed there is neither.
pub fn waiting_line() {
    let app = App::on_usage_with("activity");
    app.choose_week();
    let answer_with = |fields: &Value| {
        app.page.evaluate_with(
            "async (fields) => {
              window.__activityFields = fields;
              await window.__zustandStores.usageDashboard.getState().loadDashboardStats({ force: true });
            }",
            fields,
        );
    };

    answer_with(&json!({ "activeMs": 0, "waitingMs": 0, "activeSessionsCovered": 0 }));
    app.expect_text("kpi-avg-session-value", "-");
    app.expect_no_words("kpi-avg-session", "waiting");
    app.expect_no_words("kpi-avg-session", "over");
    app.expect_description(
        "kpi-avg-session",
        "No activity tracking recorded in this range",
    );

    answer_with(&json!({
        "activeMs": 3_600_000, "waitingMs": 2_400_000, "activeSessionsCovered": 4,
    }));
    app.expect_text("kpi-avg-session-value", "15m 0s");
    app.expect_words("kpi-avg-session", "10m 0s waiting");
    app.expect_no_words("kpi-avg-session", "over 4 sessions");
}

pub fn no_subagents() {
    let app = App::on_usage_with("noSubagents");
    // The other cards are drawn, so the page has its figures.
    expect(&app.get("breakdown-model"))
        .timeout(FIGURES)
        .to_be_visible();
    app.expect_none("breakdown-subagent");
    app.expect_words("kpi-subagents", "-");
    // Each agent here could have told of one, so the tip names none.
    app.expect_description("kpi-subagents", "No subagent turns recorded in this range");
}

/// The dash alone would say that no subagent ran, also where the agent cannot tell.
pub fn blind_agent() {
    let app = App::on_usage_with("blindAgent");
    let tile = app.get("kpi-subagents");
    expect(&tile).timeout(FIGURES).to_contain_text("-");
    app.expect_description(
        "kpi-subagents",
        "Cursor does not report subagent usage, so fan-outs in this range cannot be counted.",
    );

    // This week another agent had some. The sum is right, and has not all of them.
    app.choose_week();
    expect(&tile).timeout(FIGURES).to_contain_text("5k");
    expect(&tile).to_have_accessible_description(pattern(
        r"Excludes Cursor, which does not report subagent usage\.$",
        "",
    ));
}
