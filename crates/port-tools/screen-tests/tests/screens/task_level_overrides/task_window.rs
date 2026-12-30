//! The form in the window of a task: the picks it shows, what it saves, and what lies above it while it is open.
use serde_json::json;

use super::{
    EFFORT, MODEL, assert_has, cancel, choose, choose_edit, choose_model, discard_button,
    escape_closes, expect_untouched, field, launch, open, open_agent_settings, open_card,
    open_dialog, override_card, override_fields, save, stored, submit, title, window,
};
use crate::board::{create_task, let_any_close_finish};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;

/// The form of a task that has just been made.
#[track_caller]
fn open_new(task: &str) -> Page {
    let page = open();
    create_task(&page, task, "");
    open_card(&page, task);
    page
}

/// The form of a task that was made with this model, and an effort if there is one.
#[track_caller]
fn open_with_picks(task: &str, model: &str, effort: Option<&str>) -> Page {
    let page = open();
    open_dialog(&page);
    title(&page).fill(task);
    override_card(&page).click();
    choose_model(&page, MODEL, model);
    if let Some(effort) = effort {
        choose(&page, EFFORT, effort);
    }
    submit(&page);
    open_card(&page, task);
    page
}

pub fn advanced_is_there() {
    let page = open_new("Edit Advanced Task");
    expect(&override_card(&page)).to_be_visible();
    override_card(&page).click();
    expect(&override_fields(&page)).to_be_visible();
    expect(&field(&page, MODEL)).to_be_visible();
    cancel(&page);
}

pub fn nothing_to_scroll() {
    let page = open();
    open_dialog(&page);
    title(&page).fill("No Scroll Task");
    page.get_by_test_id("task-description")
        .fill(&"A description long enough to be realistic.\n\n".repeat(4));
    submit(&page);
    open_card(&page, "No Scroll Task");
    expect(&page.get_by_test_id("task-run-mode")).to_be_visible();
    // The choice is the last thing of the form. A few pixels are rounding, and something that does not fit is far more.
    let hidden = page
        .get_by_test_id("task-detail-edit-scroll")
        .evaluate("(element) => element.scrollHeight - element.clientHeight")
        .as_f64()
        .expect("a height");
    assert!(hidden <= 8.0, "{hidden} pixels of the form are out of view");
    cancel(&page);
}

pub fn changes_are_saved() {
    let task = "Seeded Override Task";
    let page = open_with_picks(task, "opus", Some("high"));
    // A task with picks opens with their fields.
    expect(&override_fields(&page)).to_be_visible();
    let model = field(&page, MODEL);
    expect(&model).to_have_value("opus");
    expect(&field(&page, EFFORT)).to_have_value("high");

    model.click();
    model.fill("");
    page.locator(r#"[data-model-option]:has-text("sonnet")"#)
        .click();
    choose(&page, EFFORT, "medium");
    save(&page);
    assert_has(
        &stored(&page, task),
        &json!({ "model_override": "sonnet", "effort_override": "medium" }),
    );
}

pub fn settings_over_the_window() {
    let page = open_new("Window Draft Survives Settings");
    override_card(&page).click();
    let settings = open_agent_settings(&page);
    expect(&settings.locator("text=Project Defaults")).to_be_visible();

    escape_closes(&page, &settings);
    let_any_close_finish(&page);
    expect(&window(&page)).to_be_visible();
    expect(&override_fields(&page)).to_be_visible();
    expect(&discard_button(&page)).to_have_count(0);
    cancel(&page);
}

pub fn close_keys_with_settings_open() {
    let page = open_new("Window Draft Survives Panel Close Hotkey");
    let edited = "Window Draft Survives Panel Close Hotkey (edited)";
    title(&page).fill(edited);
    override_card(&page).click();
    let settings = open_agent_settings(&page);

    // The window hears these keys in another place than Escape.
    page.press("Control+Shift+W");
    let_any_close_finish(&page);
    expect(&settings).to_be_visible();
    expect_untouched(&page, edited);

    escape_closes(&page, &settings);
    let_any_close_finish(&page);
    page.press("Escape");
    expect(&page.get_by_test_id("task-detail-unsaved-confirm")).to_be_visible();
    discard_button(&page).click();
    window(&page).wait_hidden(15_000);
}

pub fn cleared_pick_is_saved() {
    let task = "Clear Override Task";
    let page = open_with_picks(task, "haiku", None);
    let model = field(&page, MODEL);
    expect(&model).to_have_value("haiku");
    // No other field has a value, so there is one such button.
    page.locator(r#"button[aria-label="Clear"]"#).click();
    expect(&model).to_have_value("");
    save(&page);
    assert_has(&stored(&page, task), &json!({ "model_override": null }));
}

pub fn picks_are_not_sent_while_an_agent_runs() {
    let page = launch(&OneAgent {
        task: json!({
            "title": "Run Mode Gate Task",
            "description": "Seeded with a running session and a lifetime pin.",
            "use_worktree": null,
            "agent_override": null,
            "model_override": "opus",
            "effort_override": null,
            "permission_mode": null,
            "profile_id": null,
            "run_mode": "agent_override",
            "auto_command": null,
            "detail_view_state": null,
        }),
        ..OneAgent::default()
    });
    let card = page.locator(&format!(r#"[data-task-id="{TASK}"]"#));
    card.wait_visible(10_000);
    card.click();
    let dialog = window(&page);
    dialog.wait_visible(5_000);
    choose_edit(&page);
    title(&page).wait_visible(5_000);
    expect(&dialog.get_by_test_id("task-run-mode")).to_have_count(0);

    let edited = "Run Mode Gate Task (edited)";
    title(&page).fill(edited);
    page.evaluate("() => { window.electronAPI.tasks.__updateCalls.length = 0; }");
    page.locator(r#"button:has-text("Save")"#).click();
    poll(|| page.evaluate("() => window.electronAPI.tasks.__updateCalls.length")).to_be(1);

    // The form still holds the picks, and the task would look the same if it had sent them. So this reads the names of what it sent,
    // also of a field that says `undefined`.
    let (sent_title, fields): (String, Vec<String>) = page.read(
        "() => {
          const [sent] = window.electronAPI.tasks.__updateCalls;
          return [sent.title, Object.keys(sent)];
        }",
        (),
    );
    assert_eq!(sent_title, edited);
    for name in [
        "run_mode",
        "model_override",
        "agent_override",
        "effort_override",
        "permission_mode",
        "profile_id",
    ] {
        assert!(!fields.iter().any(|field| field == name), "{name} was sent");
    }
    dialog.get_by_test_id("task-detail-close").click();
    dialog.wait_hidden(5_000);
}
