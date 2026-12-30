//! The list of models in the dialog for a new task: one row for each current model, the older ones folded away, and how much each can
//! read at once.
use serde_json::{Value, json};

use super::{
    MODEL, MODEL_OPTION, assert_has, box_of, confirm_discard, create, discard, field, open,
    open_override, open_with, shut_list, texts_of, title, wait_until_shut,
};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;

const OPUS_4_7: &str = r#"[data-model-option][data-model-id="claude-opus-4-7"]"#;
/// The button that folds the older versions out, and a dated version below it.
const OLDER_TOGGLE: &str = "[data-model-pinned-toggle]";
const DATED: &str = "[data-model-pinned-option]";
const LARGE_CONTEXT_CHIP: &str = "[data-model-1m]";

fn claude_with(models: &[&str]) -> Value {
    json!({
        "claude": {
            "capabilities": {
                "effortLevels": ["low", "medium", "high", "xhigh", "max"],
                "supportsModelOverride": true,
                "models": models,
            },
        },
    })
}

/// Models as real transcripts name them: with a large context, with a date, and one that a newer version has replaced.
#[track_caller]
fn open_grouped() -> Page {
    let mut agents = claude_with(&[
        "claude-haiku-4-5",
        "claude-haiku-4-5-20251001",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-opus-4-8[1m]",
    ]);
    agents["claude"]["capabilities"]["modelDisplayNames"] = json!({
        "claude-haiku-4-5": "Haiku 4.5",
        "claude-haiku-4-5-20251001": "Haiku 4.5",
        "claude-opus-4-7": "Opus 4.7",
        "claude-opus-4-8": "Opus 4.8",
        "claude-opus-4-8[1m]": "Opus 4.8 (1M)",
    });
    let page = open_with(&[("__mockAgentListOverrides", agents)]);
    open_override(&page);
    page
}

pub fn one_row_per_model() {
    let page = open_grouped();
    field(&page, MODEL).click();
    let rows = texts_of(&page.locator(MODEL_OPTION));
    assert_eq!(rows, ["Haiku 4.5", "Opus 4.8"]);
    expect(&page.locator(LARGE_CONTEXT_CHIP)).to_have_count(1);
    expect(&page.locator(OLDER_TOGGLE)).to_have_text(pattern(r"Older versions \(2\)", ""));
    expect(&page.locator(DATED)).to_have_count(0);
    expect(&page.locator(r#"[data-model-id="claude-opus-4-7"]"#)).to_have_count(0);
    discard(&page);
}

/// The field shows the name, and the task gets the id that the agent's program takes.
#[track_caller]
fn expect_stored_as(page: &Page, task: &str, name: &str, id: &str) {
    expect(&field(page, MODEL)).to_have_value(name);
    assert_has(&create(page, task), &json!({ "model_override": id }));
}

pub fn large_context_chip() {
    let page = open_grouped();
    title(&page).fill("One Million Task");
    field(&page, MODEL).click();
    page.locator(LARGE_CONTEXT_CHIP).click();
    expect_stored_as(
        &page,
        "One Million Task",
        "Opus 4.8 (1M)",
        "claude-opus-4-8[1m]",
    );
}

pub fn dated_version() {
    let page = open_grouped();
    title(&page).fill("Pinned Build Task");
    field(&page, MODEL).click();
    page.locator(OLDER_TOGGLE).click();
    let row = page.locator(&format!(
        r#"{DATED}[data-model-id="claude-haiku-4-5-20251001"]"#
    ));
    // Its name alone would be that of the current model.
    expect(&row).to_have_text("Haiku 4.5 · 2025-10-01");
    row.click();
    expect_stored_as(
        &page,
        "Pinned Build Task",
        "Haiku 4.5 · 2025-10-01",
        "claude-haiku-4-5-20251001",
    );
}

pub fn older_version() {
    let page = open_grouped();
    title(&page).fill("Older Generation Task");
    field(&page, MODEL).click();
    page.locator(OLDER_TOGGLE).click();
    let row = page.locator(OPUS_4_7);
    expect(&row).to_have_text("Opus 4.7");
    row.click();
    expect_stored_as(
        &page,
        "Older Generation Task",
        "Opus 4.7",
        "claude-opus-4-7",
    );
}

pub fn search_opens_older_versions() {
    let page = open_grouped();
    let model = field(&page, MODEL);
    model.click();
    model.fill("20251001");
    let dated = page.locator(DATED);
    expect(&dated).to_have_texts(&["Haiku 4.5 · 2025-10-01"]);
    dated.click();
    expect(&model).to_have_value("Haiku 4.5 · 2025-10-01");
    confirm_discard(&page);
}

pub fn search_by_the_shown_name() {
    let page = open_grouped();
    let model = field(&page, MODEL);
    model.click();
    // The id has neither the dot nor the space.
    model.fill("Opus 4.7");
    expect(&page.locator(MODEL_OPTION)).to_have_count(1);
    let row = page.locator(OPUS_4_7);
    expect(&row).to_have_text("Opus 4.7");
    row.click();
    // What was typed is the name too, so the field alone does not say that the click has worked.
    wait_until_shut(&page, MODEL);
    expect(&model).to_have_value("Opus 4.7");
    confirm_discard(&page);
}

pub fn older_version_is_the_value() {
    let page = open_grouped();
    let model = field(&page, MODEL);
    model.fill("claude-opus-4-7");
    // A click beside the list takes the typed id as the value.
    title(&page).click();
    expect(&model).to_have_value("Opus 4.7");

    model.click();
    expect(&page.locator(OLDER_TOGGLE)).to_be_visible();
    expect(&page.locator(OPUS_4_7)).to_be_visible();
    title(&page).click();
    wait_until_shut(&page, MODEL);
    confirm_discard(&page);
}

pub fn name_stays_as_the_list_opens() {
    let page = open_grouped();
    let model = field(&page, MODEL);
    model.click();
    page.locator(r#"[data-model-option][data-model-id="claude-haiku-4-5"]"#)
        .click();
    expect(&model).to_have_value("Haiku 4.5");

    model.click();
    expect(&model).to_have_value("Haiku 4.5");
    expect(&page.locator(MODEL_OPTION).first()).to_be_visible();
    title(&page).click();
    wait_until_shut(&page, MODEL);
    confirm_discard(&page);
}

pub fn rescan_once() {
    let page = open();
    open_override(&page);
    // The answer comes long after the list has to be there, so a list that waits for it is too late.
    page.evaluate(
        "() => {
          const { agents } = window.electronAPI;
          const list = agents.list.bind(agents);
          window.__forcedScans = 0;
          agents.list = async (forceRefresh) => {
            if (forceRefresh === true) window.__forcedScans += 1;
            await new Promise((resolve) => setTimeout(resolve, 1000));
            return list(forceRefresh);
          };
        }",
    );
    let forced_scans = || page.evaluate("() => window.__forcedScans");
    field(&page, MODEL).click();
    let first = page.locator(MODEL_OPTION).first();
    expect(&first).timeout(500).to_be_visible();
    poll(forced_scans)
        .timeout(3_000)
        .pauses(&[100, 100, 200, 300, 500])
        .to_be(1);

    shut_list(&page, MODEL);
    expect(&first).not().to_be_visible();
    box_of(&page, MODEL)
        .locator(r#"button[aria-label="Open dropdown"]"#)
        .click();
    expect(&first).to_be_visible();
    // A second scan would begin as the list opens, so once the page has drawn it is in the count.
    settle_frames(&page, 2);
    assert_eq!(forced_scans(), 1);
}

/// The open list, with what the app has learned of how much each model can read at once.
#[track_caller]
fn open_list(agents: Value, learned: &Value) -> Page {
    let config = json!({ "discoveredContextWindowsByAgent": { "claude": learned } });
    let page = open_with(&[
        ("__mockAgentListOverrides", agents),
        ("__mockConfigOverrides", config),
    ]);
    open_override(&page);
    field(&page, MODEL).click();
    page
}

fn row(page: &Page, model: &str) -> Locator {
    page.locator("[data-model-row]").having_text(model)
}

fn badge(page: &Page, model: &str) -> Locator {
    row(page, model).locator("[data-model-context-window]")
}

pub fn learned_context_windows() {
    let page = open_list(json!({}), &json!({ "opus": 1_000_000, "sonnet": 200_000 }));
    expect(&badge(&page, "opus")).to_have_text("1M");
    expect(&badge(&page, "sonnet")).to_have_text("200K");
    expect(&badge(&page, "haiku")).to_have_count(0);
    discard(&page);
}

pub fn no_badge_beside_the_chip() {
    let page = open_list(
        claude_with(&["claude-haiku-4-5", "claude-opus-4-8", "claude-opus-4-8[1m]"]),
        &json!({ "claude-opus-4-8": 1_000_000, "claude-haiku-4-5": 200_000 }),
    );
    // The chip says 1M already.
    let opus = row(&page, "claude-opus-4-8");
    expect(&opus.locator(LARGE_CONTEXT_CHIP)).to_have_count(1);
    expect(&badge(&page, "claude-opus-4-8")).to_have_count(0);
    expect(&badge(&page, "claude-haiku-4-5")).to_have_text("200K");
    discard(&page);
}

pub fn badge_of_an_older_version() {
    let page = open_list(
        claude_with(&["claude-opus-4-7", "claude-opus-4-8"]),
        &json!({ "claude-opus-4-7": 200_000 }),
    );
    expect(&badge(&page, "claude-opus-4-8")).to_have_count(0);
    expect(&page.locator(r#"[data-model-id="claude-opus-4-7"]"#)).to_have_count(0);
    page.locator(OLDER_TOGGLE).click();
    expect(&badge(&page, "claude-opus-4-7")).to_have_text("200K");
    discard(&page);
}
