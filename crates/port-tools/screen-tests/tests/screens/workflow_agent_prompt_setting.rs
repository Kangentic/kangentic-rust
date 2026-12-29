//! The prompt of the workflow agent in Settings, Workflows. The field holds the whole first message and saves it when it loses the
//! focus. Expand opens a larger one that edits a copy: Save writes it, Cancel throws it away, and a close with edits asks first.
use serde_json::Value;

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the field shows the default, saves an edit on blur, and resets to the default",
        saves_and_resets,
    ),
    (
        "clearing the field shows the default again, which is what a blank prompt sends",
        clearing,
    ),
    (
        "Template variable offers the workflow agent's variables only",
        variables,
    ),
    (
        "Expand edits a copy: Cancel keeps the setting, a close with edits asks, Save writes it",
        expand,
    ),
]);

const LINE: &str = "Keep it to three tasks.";

#[track_caller]
fn open_tab() -> Page {
    let page = launch_page();
    create_project(&page, &format!("WorkflowPrompt {}", run_id()));
    open_settings(&page);
    // The bar at the edge of the app has a button of the same name.
    page.get_by_test_id("settings-panel")
        .get_by_role(&Role::exactly("button", "Workflows"))
        .click();
    expect(&field(&page)).timeout(3_000).to_be_visible();
    page
}

fn field(page: &Page) -> Locator {
    page.get_by_test_id("workflow-agent-prompt")
}

/// A click on it takes the focus away from the field.
fn heading(page: &Page) -> Locator {
    page.get_by_test_id("settings-card-workflow-agent-prompt")
        .locator("h3")
}

#[track_caller]
fn stored(page: &Page) -> Value {
    page.evaluate(
        "async () => (await window.electronAPI.config.getGlobal()).workflows?.agentPrompt ?? null",
    )
}

#[track_caller]
fn expect_default(page: &Page) {
    expect(&field(page)).to_have_value(pattern("^<workflow_request>", ""));
    expect(&field(page)).to_have_value(pattern(r"\{\{brief_xml\}\}", ""));
}

#[track_caller]
fn expect_line_stored(page: &Page) {
    poll(|| stored(page)).until(|prompt| prompt.as_str().is_some_and(|text| text.contains(LINE)));
}

#[track_caller]
fn type_line(page: &Page) {
    field(page).click();
    page.press("Control+End");
    page.type_text(&format!("\n{LINE}"));
}

#[track_caller]
fn clear(page: &Page) {
    field(page).click();
    page.press("ControlOrMeta+A");
    page.press("Delete");
}

fn saves_and_resets() {
    let page = open_tab();
    expect_default(&page);
    assert_eq!(stored(&page), Value::Null);

    type_line(&page);
    // Nothing is written while somebody types.
    assert_eq!(stored(&page), Value::Null);
    heading(&page).click();
    expect_line_stored(&page);

    page.get_by_test_id("workflow-agent-prompt-reset").click();
    poll(|| stored(&page)).to_be(Value::Null);
    expect(&field(&page))
        .not()
        .to_have_value(pattern(r"Keep it to three tasks\.", ""));
}

fn clearing() {
    let page = open_tab();
    // Nothing is stored, and an empty field stores nothing either. So what is stored never changes, and the field has to show the
    // default again by itself.
    expect(&field(&page)).to_have_value(pattern("^<workflow_request>", ""));
    assert_eq!(stored(&page), Value::Null);
    clear(&page);
    expect(&field(&page)).to_have_value("");
    heading(&page).click();
    expect_default(&page);
    assert_eq!(stored(&page), Value::Null);

    // A prompt that was changed and then cleared ends at the default too.
    type_line(&page);
    heading(&page).click();
    expect_line_stored(&page);
    clear(&page);
    heading(&page).click();
    poll(|| stored(&page)).to_be(Value::Null);
    expect(&field(&page)).to_have_value(pattern("^<workflow_request>", ""));
    expect(&field(&page))
        .not()
        .to_have_value(pattern(r"Keep it to three tasks\.", ""));
}

fn variables() {
    let page = open_tab();
    page.get_by_test_id("workflow-agent-prompt-variable-trigger")
        .click();
    let menu = page.get_by_test_id("workflow-agent-prompt-variable-menu");
    expect(&menu).to_be_visible();
    for name in ["{{columns}}", "{{brief_xml}}", "{{projectName}}"] {
        expect(&menu).to_contain_text(name);
    }
    for name in ["{{title}}", "{{agentReply}}"] {
        expect(&menu).not().to_contain_text(name);
    }
}

fn expand() {
    let page = open_tab();
    let open = page.get_by_test_id("workflow-agent-prompt-expand");
    let dialog = page.get_by_test_id("workflow-agent-prompt-dialog");
    let copy = page.get_by_test_id("workflow-agent-prompt-dialog-field");
    // The button says what it does, so it has no tip that says it again.
    expect(&open).to_have_accessible_description("");

    open.click();
    expect(&dialog).to_be_visible();
    copy.fill("Plan it small.");
    page.get_by_test_id("workflow-agent-prompt-dialog-cancel")
        .click();
    expect(&dialog).to_be_hidden();
    assert_eq!(stored(&page), Value::Null);

    let prompt = "Plan it small, {{projectName}}.";
    open.click();
    copy.fill(prompt);
    page.press("Escape");
    expect(&page.get_by_text("Discard unsaved changes?")).to_be_visible();
    page.get_by_role(&Role::named("button", "Keep editing"))
        .click();
    expect(&copy).to_have_value(prompt);

    page.get_by_test_id("workflow-agent-prompt-dialog-save")
        .click();
    expect(&dialog).to_be_hidden();
    poll(|| stored(&page)).to_be(prompt);
    expect(&field(&page)).to_have_value(prompt);
    // The settings below stayed open all the time.
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
}
