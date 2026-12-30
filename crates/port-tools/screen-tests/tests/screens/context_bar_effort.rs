//! The effort of the agent in the bar of the terminal panel, beside the model. What the agent said itself is marked apart from what was
//! only asked for, because a model without efforts says none, and the effort asked for would then be wrong.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, context_bar, update_usage, usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "ContextBar effort suffix > renders effort level next to model name when usage.model.effort is set",
        beside_the_model,
    ),
    (
        "ContextBar effort suffix > omits effort suffix when usage.model.effort is undefined (older Claude Code)",
        none_said,
    ),
    (
        "ContextBar pill provenance > hides the effort control entirely when the model has no effort levels",
        model_without_efforts,
    ),
    (
        "ContextBar pill provenance > marks the effort pill configured before the first snapshot arrives",
        only_asked_for,
    ),
    (
        "ContextBar pill provenance > marks the effort pill live when the agent reports one",
        said_by_the_agent,
    ),
    (
        "ContextBar pill provenance > marks the model pill configured until a telemetry snapshot lands",
        model_of_the_start,
    ),
]);

/// The app with a task for which this effort was asked.
#[track_caller]
fn open(effort: Option<&str>) -> (Page, Locator) {
    let page = OneAgent {
        task: json!({ "effort_override": effort, "model_override": null }),
        ..OneAgent::default()
    }
    .launch();
    let bar = context_bar(&page);
    (page, bar)
}

/// Opus says this effort. `is_from_agent` is false for what the app knows from the start of the agent alone.
#[track_caller]
fn say(page: &Page, effort: Option<&str>, is_from_agent: bool) {
    let mut model = json!({
        "id": "claude-opus-4-7[1m]",
        "displayName": "Opus 4.7 (1M context)",
        "reportedByAgent": is_from_agent,
    });
    if let Some(effort) = effort {
        model["effort"] = Value::from(effort);
    }
    update_usage(page, &usage(&model));
}

fn beside_the_model() {
    let (page, bar) = open(None);
    expect(&bar).timeout(10_000).to_be_visible();
    say(&page, Some("xhigh"), true);
    poll(|| bar.text_content()).until(|text| text.contains("Opus 4.7"));
    expect(&bar).to_contain_text("xhigh");
}

fn none_said() {
    let (page, bar) = open(None);
    say(&page, None, true);
    poll(|| bar.text_content()).until(|text| text.contains("Opus 4.7"));
    for effort in ["xhigh", "high", "medium", "low"] {
        expect(&bar).not().to_contain_text(effort);
    }
}

fn model_without_efforts() {
    let (page, bar) = open(Some("high"));
    update_usage(
        &page,
        &usage(&json!({
            "id": "claude-haiku-4-5",
            "displayName": "Haiku 4.5",
            "reportedByAgent": true,
        })),
    );
    // The agent has spoken, or the bar would only not be drawn yet.
    expect(&bar.locator("[data-model-source]")).to_have_attribute("data-model-source", "live");
    expect(&bar.locator("[data-effort-source]")).to_have_count(0);
    expect(&bar).not().to_contain_text("high");
}

fn only_asked_for() {
    let (page, bar) = open(Some("high"));
    say(&page, None, false);
    let effort = bar.locator("[data-effort-source]");
    expect(&effort).to_have_attribute("data-effort-source", "configured");
    expect(&effort).to_contain_text("high");
}

fn said_by_the_agent() {
    let (page, bar) = open(Some("high"));
    say(&page, Some("low"), true);
    let effort = bar.locator("[data-effort-source]");
    expect(&effort).to_have_attribute("data-effort-source", "live");
    expect(&effort).to_contain_text("low");
}

fn model_of_the_start() {
    let (page, bar) = open(Some("high"));
    say(&page, None, false);
    let model = bar.locator("[data-model-source]");
    expect(&model).to_have_attribute("data-model-source", "configured");
    say(&page, Some("low"), true);
    expect(&model).to_have_attribute("data-model-source", "live");
}
