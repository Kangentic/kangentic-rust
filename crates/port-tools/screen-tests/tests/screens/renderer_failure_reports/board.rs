//! What fails on a board without a task: the form for a new one, the settings, an update, the Command Terminal and the start.
use serde_json::json;

use super::{
    LEAKY, USER_TEXT, assert_nothing_reported, assert_report, clear_reports, clear_toasts,
    expect_one_report, expect_toast, fail_call, install_sink, is_original, no_handler,
    read_reports,
};
use crate::app::{create_project, fill, launch_page, launch_seeded, open_settings, settle_frames};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;

/// The board of a new project, whose page keeps its reports.
#[track_caller]
fn open_board() -> Page {
    let page = launch_page();
    create_project(&page, "Renderer failure reports");
    install_sink(&page);
    page
}

/// Opens the form for a new task in To Do.
#[track_caller]
fn open_form(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    page.locator(".fixed.inset-0")
}

/// Answers the question whether to throw away what was typed, when there is one. Then the form is gone.
#[track_caller]
fn discard_form(form: &Locator, discard: &Locator) {
    if discard.is_visible() {
        discard.click();
    }
    expect(form).to_be_hidden();
}

fn discard_button(page: &Page) -> Locator {
    page.locator("button").having_text("Discard")
}

pub fn new_task_fails() {
    let page = open_board();
    fail_call(&page, "tasks", "create", "TypeError", LEAKY);
    let form = open_form(&page);
    let title = form.locator(r#"input[placeholder="Task title"]"#);
    let create = form.locator(r#"button[type="submit"]:has-text("Create")"#);
    title.fill(USER_TEXT);

    // A fault of the page. The form stays open, so that the title is not lost.
    create.click();
    expect_toast(&page, "Couldn't create task");
    expect_one_report(&page, "new_task", "create", "TypeError");
    expect(&title).to_have_value(USER_TEXT);

    // The core has seen this one and reported it itself.
    clear_reports(&page);
    clear_toasts(&page);
    let refusal = "Error invoking remote method 'task:create': RefusalError: Nope";
    fail_call(&page, "tasks", "create", "Error", refusal);
    create.click();
    expect_toast(&page, "Couldn't create task");
    assert_nothing_reported(&page);

    // A file that was moved or is locked cannot be read. That is no fault of the app. Each app reads a file in its own way.
    clear_toasts(&page);
    page.evaluate(
        "() => {
          FileReader.prototype.readAsDataURL = function () {
            queueMicrotask(() => this.onerror?.(new ProgressEvent('error')));
          };
          Blob.prototype.arrayBuffer = () => Promise.reject(new DOMException('moved', 'NotReadableError'));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([new Uint8Array([1, 2, 3])], 'notes.png', { type: 'image/png' }));
          document.querySelector('.fixed.inset-0 textarea')
            .dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }",
    );
    expect_toast(&page, "Couldn't attach file");
    assert_nothing_reported(&page);

    page.press("Escape");
    settle_frames(&page, 2);
    discard_form(&form, &discard_button(&page));
}

pub fn paste_is_refused() {
    let page = open_board();
    let form = open_form(&page);
    let description = form.locator("textarea").first();
    description.focus();
    clear_reports(&page);

    // The converter asks for the first row of each table, and this one has none.
    page.evaluate(
        "() => {
          const clipboardData = new DataTransfer();
          clipboardData.setData('text/html', '<h2>Fix the gate</h2><table></table>');
          clipboardData.setData('text/plain', 'Fix the gate, in plain text');
          document.querySelector('.fixed.inset-0 textarea')
            .dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }",
    );
    expect(&description).to_have_value("Fix the gate, in plain text");
    let error_name = if is_original() { "TypeError" } else { "Error" };
    expect_one_report(&page, "description", "paste_markdown", error_name);

    page.press("Escape");
    let discard = discard_button(&page);
    poll(|| discard.is_visible() || !form.is_visible()).to_be(true);
    discard_form(&form, &discard);
}

pub fn settings_fail() {
    let page = open_board();
    open_settings(&page);
    let tabs = page.get_by_test_id("settings-tab-list");

    page.evaluate("() => { window.__configSet = window.electronAPI.config.set; }");
    fail_call(&page, "config", "set", "Error", &no_handler("config:set"));
    tabs.get_by_role(&Role::exactly("button", "Board")).click();
    page.get_by_test_id("setting-row-skipBoardConfigConfirm")
        .click();
    expect_toast(&page, "Setting not saved");
    expect_one_report(&page, "settings", "write", "Error");
    page.evaluate("() => { window.electronAPI.config.set = window.__configSet; }");

    clear_toasts(&page);
    let locked =
        "Error invoking remote method 'knowledgeGraph:rebuildIndex': Error: index is locked";
    fail_call(&page, "knowledgeGraph", "rebuildIndex", "Error", locked);
    page.evaluate(
        "() => { window.electronAPI.knowledgeGraph.rebuildPlan = async () => ({ summariesToRewrite: 0 }); }",
    );
    tabs.get_by_role(&Role::exactly("button", "Knowledge Graph"))
        .click();
    page.get_by_test_id("knowledge-graph-rebuild-index").click();
    expect_toast(&page, "Couldn't rebuild the index");

    // The focus can be in a field, so this Escape goes to the whole page.
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    expect(&page.locator(r#"h2:has-text("Settings")"#)).to_be_hidden();
}

/// The toast about an update comes once for each version, so the app notes which one it has shown.
pub fn seen_update_is_not_saved() {
    let page = open_board();
    fail_call(&page, "config", "set", "Error", &no_handler("config:set"));
    page.evaluate_with(
        "(status) => { window.__mockFireUpdateStatus?.(status); }",
        json!({
            "phase": "ready", "version": "99.0.0", "passwordRequired": false, "supported": true,
        }),
    );
    expect_toast(&page, "A new update to Kangentic is available");
    expect_one_report(&page, "config", "seen_update_version", "Error");
}

pub fn command_terminal_does_not_start() {
    let page = open_board();
    let words = no_handler("session:spawnTransient");
    fail_call(&page, "sessions", "spawnTransient", "Error", &words);
    page.press("Control+Shift+P");
    page.get_by_test_id("command-terminal-start-new").click();
    expect_toast(&page, "Couldn't start Command Terminal");
    expect_one_report(&page, "command_terminal", "spawn", "Error");
}

/// The board, the backlog and the settings of a project load together. Without its settings it loses its open windows, and never its
/// board.
pub fn settings_of_a_project_fail() {
    let page = open_board();
    fail_call(&page, "config", "get", "TypeError", LEAKY);
    create_project(&page, "Renderer failure switch");
    let of_the_switch = || {
        let mut reports = read_reports(&page);
        reports.retain(|report| report["tags"]["op"] == "switch_load");
        reports
    };
    poll(|| of_the_switch().len()).timeout(8_000).to_be(1);
    let reports = of_the_switch();
    let report = reports.first().expect("it was there a moment ago");
    assert_report(report, ("projects", "switch_load", "TypeError"));
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
}

/// The page asks for the system's language before a test can keep a report. So the answer waits until the test lets it fail.
pub fn language_is_not_known() {
    let hold = fill(
        "{
          let fail;
          const held = new Promise((_resolve, reject) => { fail = reject; });
          held.catch(() => undefined);
          window.__failLanguageInfo = () => fail(new TypeError(${WORDS}));
          window.electronAPI.language.getInfo = () => held;
        }",
        &[("WORDS", &json!(LEAKY).to_string())],
    );
    let page = launch_seeded(&hold);
    install_sink(&page);
    page.evaluate("() => { window.__failLanguageInfo(); }");
    expect_one_report(&page, "language", "suggestion", "TypeError");
    // It offers no other language.
    assert_eq!(toast_count_right_now(&page, ""), 0);
}
