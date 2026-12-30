//! The figures of the usage dashboard light up for a moment when they change. Without these they could also do it when the page opens
//! or when the user picks another period, and nobody could tell a new cost from another view of the old one.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, SESSION, update_usage, usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "useValuePulse resetKey behavior (via the usage dashboard KPI tiles) > (c) initial mount never pulses - animate-value-update is absent on first open",
        not_at_first,
    ),
    (
        "useValuePulse resetKey behavior (via the usage dashboard KPI tiles) > (b) stable resetKey + value change = pulse class is applied then removed",
        on_a_new_value,
    ),
    (
        "useValuePulse resetKey behavior (via the usage dashboard KPI tiles) > (a) resetKey change suppresses pulse - animate-value-update must NOT appear",
        not_for_another_period,
    ),
]);

/// The class that lights a figure up.
const PULSE: &str = "animate-value-update";

/// What the agent has used. The page shows whole cents, and only a change of those is a new value.
fn usage_of(cost: f64, milliseconds: u32) -> Value {
    let mut usage = usage(&json!({ "id": "claude-sonnet", "displayName": "Claude Sonnet" }));
    usage["cost"] = json!({ "totalCostUsd": cost, "totalDurationMs": milliseconds });
    usage
}

fn cost_of(page: &Page) -> Locator {
    page.get_by_test_id("kpi-cost-value")
}

/// The dashboard, with an agent that has cost 5 cents so far.
#[track_caller]
fn open() -> Page {
    let used = json!({ SESSION: usage_of(0.05, 1_000) });
    let page = OneAgent {
        activity: Some("idle"),
        after: format!("window.electronAPI.sessions.getUsage = async () => ({used});"),
        ..OneAgent::default()
    }
    .launch();
    page.get_by_test_id("usage-stats-button").click();
    page.get_by_test_id("stats-page").wait_visible(10_000);
    expect(&cost_of(&page))
        .timeout(10_000)
        .to_contain_text("$0.05");
    page
}

fn not_at_first() {
    let page = open();
    expect(&cost_of(&page))
        .not()
        .to_have_class(pattern(PULSE, ""));
    expect(&page.get_by_test_id("kpi-tokens-value"))
        .not()
        .to_have_class(pattern(PULSE, ""));
}

fn on_a_new_value() {
    let page = open();
    expect(&cost_of(&page))
        .not()
        .to_have_class(pattern(PULSE, ""));
    update_usage(&page, &usage_of(0.12, 1_100));

    let is_lit = || {
        page.evaluate_with(
            r#"(pulse) => document.querySelector('[data-testid="kpi-cost-value"]')?.classList.contains(pulse) ?? false"#,
            PULSE,
        )
    };
    poll(is_lit)
        .timeout(2_000)
        .pauses(&[50, 50, 100, 100, 100])
        .to_be(true);
    poll(is_lit)
        .timeout(1_500)
        .pauses(&[100, 200, 300, 300])
        .to_be(false);
}

fn not_for_another_period() {
    let page = open();
    let cost = cost_of(&page);
    expect(&cost).not().to_have_class(pattern(PULSE, ""));
    let cost_before = cost.text_content();
    // Each change of a class is noted from now on, so the light cannot come and go unseen.
    page.evaluate_with(
        "(pulse) => {
          new MutationObserver((records) => {
            for (const { target } of records) {
              if (target.getAttribute('data-testid') === 'kpi-cost-value' && target.classList.contains(pulse)) {
                document.body.dataset.costPulsed = 'yes';
              }
            }
          }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ['class'] });
        }",
        PULSE,
    );
    // Another period also shows another cost, in the same drawing.
    page.evaluate("() => { window.__zustandStores.usageDashboard.setState({ period: 'today' }); }");
    expect(&cost).not().to_have_text(cost_before);

    // The light comes a frame after the new cost.
    settle_frames(&page, 4);
    let has_pulsed = page.evaluate("() => document.body.dataset.costPulsed === 'yes'");
    assert_eq!(has_pulsed, false, "another period is no new value");
}
