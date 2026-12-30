//! The bar of the terminal panel for an agent that tells little of itself, as Cursor does. Its model comes late, how large its context is
//! never does, and the bar leaves out what it does not know.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, context_bar, update_usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Cursor ContextBar model pill > shows \"Starting agent...\" spinner before usage arrives (interactive TUI spawn)",
        before_the_model,
    ),
    (
        "Cursor ContextBar model pill > resolves model pill when usage arrives via applyUsage (end-to-end path for attachSession)",
        model_arrives,
    ),
    (
        "Cursor ContextBar model pill > shows no percent/fraction/bar and the hidden unknown-window sentinel when contextWindowSize is 0",
        nothing_of_the_context,
    ),
    (
        "Cursor ContextBar model pill > shows the percent bar without a used/total fraction for percentage-only occupancy",
        only_a_percentage,
    ),
]);

#[track_caller]
fn open() -> Page {
    OneAgent {
        project: json!({ "default_agent": "cursor" }),
        task: json!({ "agent": "cursor" }),
        ..OneAgent::default()
    }
    .launch()
}

/// The first bar on the page, on the card or in the panel.
fn first_bar(page: &Page) -> Locator {
    page.get_by_test_id("usage-bar").first()
}

/// The agent names its model, and how full its context is, but not how large.
#[track_caller]
fn say(page: &Page, model: &Value, used_percentage: f64) {
    update_usage(
        page,
        &json!({
            "model": model,
            "contextWindow": {
                "usedPercentage": used_percentage,
                "usedTokens": 0,
                "cacheTokens": 0,
                "totalInputTokens": 0,
                "totalOutputTokens": 0,
                "contextWindowSize": 0,
            },
            "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
        }),
    );
}

fn before_the_model() {
    let page = open();
    let bar = first_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar).to_contain_text("Starting agent...");
    expect(&bar.locator(".lucide-loader-circle")).to_be_visible();
    expect(&bar).not().to_contain_text("Cursor");
}

fn model_arrives() {
    let page = open();
    let bar = first_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar).to_contain_text("Starting agent...");
    say(&page, &json!({ "id": "auto", "displayName": "Auto" }), 0.0);
    poll(|| bar.text_content()).until(|text| text.contains("Auto"));
    expect(&bar).not().to_contain_text("Starting agent...");
}

fn nothing_of_the_context() {
    let page = open();
    let bar = context_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    say(&page, &json!({ "id": "auto", "displayName": "Auto" }), 0.0);
    poll(|| bar.text_content()).until(|text| text.contains("Auto"));
    // Nobody sees this mark. It tells a context of unknown size from one that is not drawn yet.
    expect(&bar.locator(r#"[data-context-window="unknown"]"#)).to_have_count(1);
    expect(&bar).not().to_contain_text("%");
    expect(&bar).not().to_contain_text("/");
}

fn only_a_percentage() {
    let page = open();
    let bar = context_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    let model = json!({
        "id": "composer-2.5", "displayName": "Composer 2.5", "reportedByAgent": true,
    });
    say(&page, &model, 7.8);
    poll(|| bar.text_content()).until(|text| text.contains("Composer 2.5"));
    expect(&bar).to_contain_text("8%");
    expect(&bar.locator(r#"[data-context-window="unknown"]"#)).to_have_count(0);
    expect(&bar).not().to_contain_text("/");
    expect(&bar.locator("[data-model-source]")).to_have_attribute("data-model-source", "live");
}
