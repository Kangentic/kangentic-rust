//! A work tree for a task whose project folder can have none. Without these tests a user could read the reason in a language that is not
//! theirs, lose what they chose in the form, or be offered a choice that cannot work.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Turning on a worktree where the project cannot have one > the toast names main's refusal in the session language and the form stays open",
        refusal_in_german,
    ),
    (
        "Turning on a worktree where the project cannot have one > past To Do, the Worktree option is disabled when the project folder is not a git repository",
        option_is_off,
    ),
    (
        "Turning on a worktree where the project cannot have one > past To Do, a task that already has a worktree does not probe the project folder",
        no_look_at_the_folder,
    ),
]);

/// The paused task that has no work tree yet.
const PAUSED: &str = "The one task";
const NOT_A_FOLDER_OF_GIT: &str = "window.__mockProbePathOverrides = { isGitRepo: false };";

/// The app in this language. `before` runs before the mock.
#[track_caller]
fn launch(language: &str, before: &str) -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        task: json!({ "title": PAUSED, "session_id": null, "run_mode": "column_settings" }),
        session: json!({ "id": SESSION, "status": "suspended", "pid": 9200 }),
        config: json!({ "displayLanguage": language, "hasAnsweredLanguageSuggestion": true }),
        before: before.to_owned(),
        after: include_str!("seeds/task_worktree_refusal_toast.js").to_owned(),
        ..OneAgent::default()
    }
    .launch();
    poll(|| page.evaluate("() => document.documentElement.lang")).to_be(language);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn form(page: &Page) -> Locator {
    dialog(page).get_by_test_id("task-detail-edit-scroll")
}

fn worktree_option(page: &Page) -> Locator {
    dialog(page).get_by_test_id("worktree-option-worktree")
}

#[track_caller]
fn click_card(page: &Page, column: &str, title: &str) {
    page.locator(&format!(r#"[data-swimlane-name="{column}"]"#))
        .locator(&format!("text={title}"))
        .first()
        .click();
}

/// Opens the form of a task that is past To Do, whose window shows its session first.
#[track_caller]
fn open_edit_form(page: &Page, title: &str) {
    click_card(page, "Executing", title);
    let dialog = dialog(page);
    dialog.wait_visible(5_000);
    dialog.locator(r#"[aria-label="Actions"]"#).click();
    page.locator(r#"[role="menu"]"#)
        .locator("text=Edit")
        .click();
    expect(&form(page)).to_be_visible();
}

/// In English the refusal of the core and the words of the page are the same, so only another language shows that they are translated.
fn refusal_in_german() {
    let page = launch("de", "");
    let refusal = "The project folder is not a git repository.";
    // The page gets the refusal with the name of the message and of the error before it.
    page.evaluate_with(
        "(refusal) => {
          window.electronAPI.tasks.switchBranch = async () => {
            throw new Error(`Error invoking remote method 'task:switchBranch': RefusalError: ${refusal}`);
          };
        }",
        refusal,
    );

    // A task in To Do opens on its form.
    click_card(&page, "To Do", "Task to do");
    expect(&form(&page)).to_be_visible();
    worktree_option(&page).click();
    page.press("Control+S");

    let words = page
        .get_by_test_id("toast-body")
        .having_text("Der Projektordner ist kein Git-Repository.");
    let toast = page.get_by_test_id("toast").having(&words);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body"))
        .not()
        .to_contain_text(refusal);
    // A refusal is no fault of the app, so the notice does not say that it was reported. The notice is there now, and later it goes.
    assert_eq!(toast.get_by_test_id("toast-reported").count(), 0);
    // The form still has what the user chose.
    expect(&form(&page)).to_be_visible();
}

fn option_is_off() {
    let page = launch("en", NOT_A_FOLDER_OF_GIT);
    open_edit_form(&page, PAUSED);
    expect(&worktree_option(&page)).to_be_disabled();
    expect(&worktree_option(&page))
        .to_have_accessible_description(pattern("Not a git repository", ""));
}

fn no_look_at_the_folder() {
    let page = launch("en", NOT_A_FOLDER_OF_GIT);
    page.evaluate(
        "() => {
          window.__probeCalls = 0;
          const { projects } = window.electronAPI;
          const probePath = projects.probePath.bind(projects);
          projects.probePath = (path) => {
            window.__probeCalls += 1;
            return probePath(path);
          };
        }",
    );
    let looks = || -> u32 { page.read("() => window.__probeCalls", Value::Null) };

    // This one goes first. The page keeps the answer for a folder, so after the other one it would not ask in any case.
    open_edit_form(&page, "Task with its tree");
    // The page asks just after it has drawn the form.
    settle_frames(&page, 2);
    assert_eq!(looks(), 0);
    expect(&worktree_option(&page)).to_have_count(0);

    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    dialog(&page).wait_hidden(3_000);

    // A task without a work tree does ask, so the count is right.
    open_edit_form(&page, PAUSED);
    expect(&worktree_option(&page)).to_be_disabled();
    assert_eq!(looks(), 1);
}
