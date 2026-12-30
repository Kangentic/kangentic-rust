//! Without these the button of the Changes panel can stage another file than the one that is open, a staged half can show the text of
//! the other half, and Discard can throw work away without asking.
use serde_json::{Value, json};

use crate::app::{fill, open_app, settle_frames};
use crate::diff_editor::wait_for_diff_to_settle;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::terminal::{open_command_terminal, usual_window};
use crate::values::matches;

pub const FILE: File = File::free(&[
    (
        "Changes panel: staging in the Working view > Staged Changes sits above Changes, and the button stages or unstages the open file",
        open_file,
    ),
    (
        "Changes panel: staging in the Working view > Ctrl-click and Shift-click pick rows in one group, and the button stages them together",
        picked_rows,
    ),
    (
        "Changes panel: staging in the Working view > a late answer for the staged half of a file is not drawn over its unstaged half",
        late_answer,
    ),
    (
        "Changes panel: staging in the Working view > unstaging a renamed file names its old path too",
        renamed_file,
    ),
    (
        "Changes panel: staging in the Working view > the right-click menu groups its items, names the file manager, and asks before a discard",
        context_menu,
    ),
    (
        "Changes panel: staging in the Working view > a task saved on the retired Staged scope opens on Working with its staged file",
        retired_scope,
    ),
    (
        "Changes panel: staging in the Working view > a Command Terminal stages its checkout, and its diff takes no line comments",
        command_terminal,
    ),
]);

const STAGED: &str = "staged";
const CHANGES: &str = "changes";

/// A page with one task. `src/auth.ts` is staged, and `also_staged` adds files to it. `src/routes.ts` and `src/util.ts` are not.
#[track_caller]
fn launch(also_staged: &Value, saved_view: &Value) -> Page {
    let seed = fill(
        include_str!("seeds/changes_staging_groups.js"),
        &[
            ("ALSO_STAGED", &also_staged.to_string()),
            ("SAVED_VIEW", &saved_view.to_string()),
        ],
    );
    open_app(&usual_window(), &[&seed])
}

/// The same with the task's window open, which shows its changes.
#[track_caller]
fn open_with(also_staged: &Value, saved_view: &Value) -> (Page, Locator) {
    let page = launch(also_staged, saved_view);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator("text=Stage some files").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(15_000);
    dialog
        .get_by_test_id("changes-file-tree")
        .wait_visible(15_000);
    (page, dialog)
}

#[track_caller]
fn open() -> (Page, Locator) {
    open_with(&json!([]), &json!({}))
}

fn row(scope: &Locator, path: &str, group: &str) -> Locator {
    scope.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"][data-group="{group}"]"#
    ))
}

fn row_button(scope: &Locator, path: &str, group: &str) -> Locator {
    row(scope, path, group).locator("> button").first()
}

fn stage_button(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("changes-stage-button")
}

fn sections(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("changes-section-row")
}

#[track_caller]
fn click_holding(page: &Page, key: &str, target: &Locator) {
    page.key_down(key);
    target.click();
    page.key_up(key);
}

/// All that the page asked the core to stage or to unstage.
#[track_caller]
fn stage_calls(page: &Page) -> Value {
    page.evaluate("() => window.__mockGitStageCalls ?? []")
}

#[track_caller]
fn last_stage_call(page: &Page) -> Value {
    page.evaluate("() => window.__mockGitStageCalls?.at(-1)")
}

/// Waits until this is what the page asked for last.
#[track_caller]
fn expect_staged(page: &Page, paths: &Value, staged: bool) {
    poll(|| last_stage_call(page)["input"].clone())
        .to_be(json!({ "paths": paths, "staged": staged }));
}

fn open_file() {
    let (page, dialog) = open();
    let sections = sections(&dialog);
    expect(&sections).to_have_count(2);
    let (upper, lower) = (sections.nth(0), sections.nth(1));
    expect(&upper).to_have_attribute("data-group", STAGED);
    expect(&upper.get_by_test_id("changes-section-count")).to_have_text("1");
    expect(&lower).to_have_attribute("data-group", CHANGES);
    expect(&lower.get_by_test_id("changes-section-count")).to_have_text("2");
    expect(&dialog.get_by_test_id("changes-next-step-text")).to_have_text("1 of 3 files staged");

    // The first file on the screen is open. It is staged, so the button takes it back.
    expect(&row(&dialog, "src/auth.ts", STAGED)).to_have_attribute("data-selected", "true");
    let button = stage_button(&dialog);
    expect(&button).to_have_text("Unstage file");

    // The agent is in the middle of its turn. The file stays open where it went.
    button.click();
    poll(|| stage_calls(&page)).to_be(json!([{
        "target": { "kind": "task", "taskId": "task-staging" },
        "input": { "paths": ["src/auth.ts"], "staged": false },
        "projectId": "proj-staging",
    }]));
    expect(&row(&dialog, "src/auth.ts", CHANGES)).to_have_attribute("data-selected", "true");
    expect(&sections).to_have_count(1);
    expect(&button).to_have_text("Stage file");

    // With another file open, the button is about that one.
    row_button(&dialog, "src/routes.ts", CHANGES).click();
    button.click();
    expect_staged(&page, &json!(["src/routes.ts"]), true);
    expect(&row(&dialog, "src/routes.ts", STAGED)).to_have_attribute("data-selected", "true");
}

fn picked_rows() {
    let (page, dialog) = open();
    row_button(&dialog, "src/routes.ts", CHANGES).click();
    let second = row_button(&dialog, "src/util.ts", CHANGES);
    click_holding(&page, "ControlOrMeta", &second);
    expect(&row(&dialog, "src/routes.ts", CHANGES)).to_have_attribute("data-picked", "true");
    expect(&row(&dialog, "src/util.ts", CHANGES)).to_have_attribute("data-picked", "true");
    // Only rows of one group are picked together.
    expect(&row(&dialog, "src/auth.ts", STAGED)).to_have_attribute("data-picked", "false");

    let button = stage_button(&dialog);
    expect(&button).to_have_text("Stage 2 files");
    button.click();
    expect_staged(&page, &json!(["src/routes.ts", "src/util.ts"]), true);
    expect(&sections(&dialog)).to_have_count(1);
    expect(&dialog.get_by_test_id("changes-next-step-text")).to_have_text("3 of 3 files staged");

    // Shift takes all rows between the last click and this one.
    row_button(&dialog, "src/auth.ts", STAGED).click();
    click_holding(&page, "Shift", &row_button(&dialog, "src/util.ts", STAGED));
    expect(&button).to_have_text("Unstage 3 files");

    dialog.get_by_test_id("changes-unstage-all").click();
    expect_staged(&page, &json!("all"), false);
    expect(&sections(&dialog)).to_have_count(1);
    expect(&sections(&dialog)).to_have_attribute("data-group", CHANGES);
}

fn late_answer() {
    let staged_half = json!([
        { "path": "src/util.ts", "status": "M", "modified": "one\nstaged\n" },
    ]);
    let (page, dialog) = open_with(&staged_half, &json!({}));
    // The first file opens by itself. Its own answer has to be there before one is held back.
    expect(&row(&dialog, "src/auth.ts", STAGED)).to_have_attribute("data-selected", "true");
    wait_for_diff_to_settle(&page);
    // The editor draws removed lines in a `view-lines` of their own, which has no role.
    let shown_text = dialog.locator(r#".editor.modified .view-lines[role="presentation"]"#);

    page.evaluate("() => { window.__mockGitFileContentDeferred = true; }");
    row_button(&dialog, "src/util.ts", STAGED).click();
    poll(|| page.evaluate("() => typeof window.__mockGitFileContentResolve")).to_be("function");
    row_button(&dialog, "src/util.ts", CHANGES).click();
    expect(&row(&dialog, "src/util.ts", CHANGES)).to_have_attribute("data-selected", "true");
    expect(&stage_button(&dialog)).to_have_text("Stage file");
    page.evaluate("() => { window.__mockGitFileContentResolve(); }");
    settle_frames(&page, 2);
    wait_for_diff_to_settle(&page);
    expect(&shown_text).to_contain_text("three");
    expect(&shown_text).not().to_contain_text("staged");

    // The staged row still opens its own half.
    row_button(&dialog, "src/util.ts", STAGED).click();
    expect(&shown_text).to_contain_text("staged");
    expect(&shown_text).not().to_contain_text("three");
}

/// Git knows a staged rename as two paths. With only the new one, the old file stays deleted in what is staged.
fn renamed_file() {
    let rename = json!([
        { "path": "src/new-name.ts", "status": "R", "oldPath": "src/old-name.ts" },
    ]);
    let both_paths = json!(["src/new-name.ts", "src/old-name.ts"]);
    let (page, dialog) = open_with(&rename, &json!({}));
    row_button(&dialog, "src/new-name.ts", STAGED).click();
    let button = stage_button(&dialog);
    expect(&button).to_have_text("Unstage file");
    button.click();
    expect_staged(&page, &both_paths, false);

    // So does the menu.
    row_button(&dialog, "src/new-name.ts", CHANGES).click();
    button.click();
    row_button(&dialog, "src/new-name.ts", STAGED).right_click();
    page.get_by_test_id("context-unstage").click();
    expect_staged(&page, &both_paths, false);
}

/// The items of the menu that this test knows, in their order.
const MENU: [&str; 7] = [
    "context-open-file",
    "context-open-new-window",
    "context-stage",
    "context-file-history",
    "context-copy-path",
    "context-reveal-file",
    "context-discard",
];

fn context_menu() {
    let (page, dialog) = open();
    let routes = row(&dialog, "src/routes.ts", CHANGES);
    let routes_button = row_button(&dialog, "src/routes.ts", CHANGES);
    routes_button.right_click();
    let menu = page.get_by_test_id("changes-file-context-menu");
    expect(&menu).to_be_visible();
    let buttons = menu
        .locator("button")
        .evaluate_all("(buttons) => buttons.map((button) => button.dataset.testid ?? '')");
    let buttons: Vec<String> = serde_json::from_value(buttons).expect("a list of ids");
    let known: Vec<&str> = buttons
        .iter()
        .map(String::as_str)
        .filter(|id| MENU.contains(id))
        .collect();
    let in_order: Vec<&str> = MENU.into_iter().filter(|id| known.contains(id)).collect();
    assert_eq!(known, in_order);
    assert_eq!(buttons.last().map(String::as_str), Some("context-discard"));
    expect(&menu.get_by_test_id("context-reveal-file")).to_have_text("Show in Explorer");

    // Discard asks first, and says what the file goes back to.
    menu.get_by_test_id("context-discard").click();
    let question = page.get_by_test_id("changes-discard-confirm");
    expect(&question).to_be_visible();
    expect(&question).to_contain_text("Discard changes to routes.ts?");
    expect(&question).to_contain_text("routes.ts goes back to the last commit.");

    // The core refuses a file that changed since the question opened.
    page.evaluate(
        "() => {
          window.__mockGitDiscardError =
            'routes.ts changed since it was shown. Look again before discarding.';
        }",
    );
    let confirm = page.get_by_test_id("changes-discard-confirm-confirm");
    confirm.click();
    expect(&page.get_by_text("Couldn't discard changes")).to_be_visible();
    expect(&routes).to_be_visible();

    // The next one goes through. It names the file as it was when the question opened.
    routes_button.right_click();
    page.get_by_test_id("context-discard").click();
    confirm.click();
    expect(&routes).to_have_count(0);
    assert_eq!(
        page.evaluate("() => window.__mockGitDiscardCalls.at(-1)?.input"),
        json!({ "path": "src/routes.ts", "expectedObjectId": "mock-src/routes.ts" })
    );

    // A staged file can be unstaged, and not discarded.
    row_button(&dialog, "src/auth.ts", STAGED).right_click();
    expect(&page.get_by_test_id("context-unstage")).to_have_text("Unstage");
    expect(&page.get_by_test_id("context-discard")).to_have_count(0);
}

/// Staged was once a view of its own, and a task can still have it saved.
fn retired_scope() {
    let view = json!({
        "changesScope": "staged",
        "changesSelectedFile": "src/auth.ts",
        "changesSelectedGroup": "staged",
    });
    let (_page, dialog) = open_with(&json!([]), &view);
    let working = dialog.get_by_test_id("changes-scope-working");
    expect(&working).to_have_attribute("aria-checked", "true");
    expect(&dialog.get_by_test_id("changes-scope-staged")).to_have_count(0);
    expect(&row(&dialog, "src/auth.ts", STAGED)).to_have_attribute("data-selected", "true");

    // Branch has no groups, and nothing there can be staged.
    dialog.get_by_test_id("changes-scope-branch").click();
    expect(&sections(&dialog)).to_have_count(0);
    expect(&stage_button(&dialog)).to_have_count(0);
}

fn command_terminal() {
    let page = launch(&json!([]), &json!({}));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    open_command_terminal(&page);
    expect(&page.get_by_test_id("command-terminal-window")).to_be_visible();
    page.get_by_test_id("command-bar-changes-toggle").click();
    page.get_by_test_id("changes-file-tree")
        .wait_visible(15_000);

    let body = page.locator("body");
    expect(&sections(&body)).to_have_count(2);
    row_button(&body, "src/routes.ts", CHANGES).click();
    stage_button(&body).click();
    let wanted = json!({
        "target": { "kind": "terminal" },
        "input": { "paths": ["src/routes.ts"], "staged": true },
    });
    poll(|| last_stage_call(&page)).until(|call| matches(call, &wanted));

    // There is no task that could get a comment, so a click on a line's number opens no field for one.
    wait_for_diff_to_settle(&page);
    page.locator(".editor.modified .margin-view-overlays .line-numbers")
        .first()
        .click();
    expect(&page.get_by_test_id("line-comment-field")).to_have_count(0);
}
