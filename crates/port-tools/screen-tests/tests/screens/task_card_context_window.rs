//! How full the agent's context is, at the foot of its card: in percent, and as a bar.
//!
//! An agent may report more than fits, or no size at all. The card then shows a full bar or 0%, and never a number that cannot be.
use serde_json::{Value, json};

use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "TaskCard context-window render gate > over-budget usage (usedTokens > contextWindowSize) shows a full 100% critical bar",
        over_budget,
    ),
    (
        "TaskCard context-window render gate > consistent usage (usedTokens within contextWindowSize) shows percent and bar",
        within_window,
    ),
    (
        "TaskCard context-window render gate > unknown window (contextWindowSize: 0) still prints \"0%\", never a fabricated dash",
        unknown_window,
    ),
    (
        "TaskCard context-window render gate > percentage-only occupancy (no window) prints the TUI percent, not 0%",
        only_percent,
    ),
]);

/// A card whose agent reports this from the start, so that it never says that the agent starts.
#[track_caller]
fn open_with(context: &Value) -> Locator {
    let usage = json!({ SESSION: {
        "model": { "id": "claude-opus-4-8", "displayName": "Opus 4.8" },
        "contextWindow": context,
        "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
    } });
    let page = OneAgent {
        activity: Some("idle"),
        after: format!("window.electronAPI.sessions.getUsage = async () => ({usage});"),
        ..OneAgent::default()
    }
    .launch();
    let footer = page
        .locator(&format!(r#"[data-task-id="{TASK}"]"#))
        .get_by_test_id("usage-bar");
    expect(&footer).timeout(10_000).to_be_visible();
    footer
}

/// What an agent reports that has said nothing of its tokens and its window.
fn percent_alone(percent: f64) -> Value {
    json!({
        "usedPercentage": percent, "usedTokens": 0, "cacheTokens": 0, "totalInputTokens": 0, "totalOutputTokens": 0,
        "contextWindowSize": 0,
    })
}

#[track_caller]
fn expect_known_window(footer: &Locator) {
    expect(footer)
        .not()
        .to_have_attribute("data-context-window", "unknown");
}

fn fill_of(footer: &Locator) -> Locator {
    footer.locator("div.h-full.rounded-full")
}

fn over_budget() {
    let footer = open_with(&json!({
        "usedPercentage": 325, "usedTokens": 650_398, "cacheTokens": 446, "totalInputTokens": 650_398, "totalOutputTokens": 318,
        "contextWindowSize": 200_000,
    }));
    expect(&footer).to_contain_text("Opus 4.8");
    expect(&footer).to_contain_text("100%");
    expect(&footer).not().to_contain_text("325");
    expect_known_window(&footer);
    let fill = fill_of(&footer);
    expect(&fill).to_have_count(1);

    // A color without a value would leave the bar clear, and every test of the number would still hold.
    let color = fill.evaluate("(element) => getComputedStyle(element).backgroundColor");
    let danger = footer.page().evaluate(
        "() => {
          const probe = document.createElement('div');
          probe.style.backgroundColor = 'var(--kng-danger)';
          document.body.appendChild(probe);
          const resolved = getComputedStyle(probe).backgroundColor;
          probe.remove();
          return resolved;
        }",
    );
    // First this one: without a value both would be clear, and equal.
    assert_ne!(color, "rgba(0, 0, 0, 0)");
    assert_eq!(color, danger);
    let warning = footer.page().evaluate(
        "() => getComputedStyle(document.documentElement).getPropertyValue('--kng-warning').trim()",
    );
    assert_ne!(warning, "");
}

fn within_window() {
    let footer = open_with(&json!({
        "usedPercentage": 65, "usedTokens": 650_000, "cacheTokens": 400_000, "totalInputTokens": 650_000,
        "totalOutputTokens": 1_000, "contextWindowSize": 1_000_000,
    }));
    expect(&footer).to_contain_text("Opus 4.8");
    expect(&footer).to_contain_text("65%");
    expect_known_window(&footer);
    expect(&fill_of(&footer)).to_have_count(1);
}

/// A label of another width would have the board measure the card again in the middle of a drag.
fn unknown_window() {
    let footer = open_with(&percent_alone(0.0));
    let percent = footer.get_by_test_id("usage-bar-percent");
    expect(&percent).to_have_text("0%");
    expect(&percent).not().to_have_text("-");
    expect(&footer).to_have_attribute("data-context-window", "unknown");
}

fn only_percent() {
    let footer = open_with(&percent_alone(7.8));
    expect(&footer.get_by_test_id("usage-bar-percent")).to_have_text("8%");
    expect_known_window(&footer);
}
