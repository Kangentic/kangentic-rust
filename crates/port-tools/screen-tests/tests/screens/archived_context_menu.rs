//! The menu of a finished task, on its card in Done and on its row in the list of all of them. Without it a user cannot look at
//! finished work again, bring it back or delete it.
use serde::Deserialize;

use crate::app::{fill, launch_seeded};
use crate::expect::{expect, poll};
use crate::gestures::focus_by_keyboard;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Archived task context menu > DoneSwimlane preview: right-click opens menu, delete routes through ConfirmDialog",
        delete_from_card,
    ),
    (
        "Archived task context menu > DoneSwimlane preview: the card holds no button, and Shift+F10 reaches Delete from the keyboard",
        delete_by_keyboard,
    ),
    (
        "Archived task context menu > CompletedTasksDialog: right-click row opens menu, delete routes through ConfirmDialog",
        delete_from_list,
    ),
    (
        "Archived task context menu > DoneSwimlane preview: View conversation follows Open and opens the task on its Conversation tab",
        conversation_from_card,
    ),
    (
        "Archived task context menu > CompletedTasksDialog: View conversation closes the dialog and opens the task on its Conversation tab",
        conversation_from_list,
    ),
    (
        "Archived task context menu > DoneSwimlane preview: Show changes on a task with no worktree opens its Changes tab",
        changes_from_card,
    ),
    (
        "Archived task context menu > CompletedTasksDialog: Show changes closes the dialog and opens the task on its Changes tab",
        changes_from_list,
    ),
    (
        "Archived task context menu > Active board tasks still get the original TaskContextMenu (no regression)",
        active_task,
    ),
    (
        "Archived task context menu > DoneSwimlane preview: restore-to calls tasks.unarchive with correct id and swimlaneId",
        restore_from_card,
    ),
    (
        "Archived task context menu > CompletedTasksDialog: restore-to calls tasks.unarchive with correct id and swimlaneId",
        restore_from_list,
    ),
    (
        "Archived task context menu > worktree_path set: Show changes menu item is visible in context menu",
        with_work_tree,
    ),
    (
        "Archived task context menu > Escape key closes the context menu",
        escape,
    ),
]);

const TASK: &str = "task-archived-context-menu";
/// The seed makes this id from the name of the column.
const TO_DO: &str = "lane-acm-to-do";

/// What the page asked the core to restore.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Restored {
    id: String,
    target_swimlane_id: String,
}

/// One finished task whose work tree is gone.
#[track_caller]
fn open() -> Page {
    open_with_branch("null")
}

#[track_caller]
fn open_with_branch(branch: &str) -> Page {
    launch_seeded(&fill(
        include_str!("seeds/archived_context_menu.js"),
        &[("BRANCH", branch)],
    ))
}

/// An entry of the menu, such as `open-task`.
fn entry(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("archived-context-{name}"))
}

fn all_tasks_dialog(page: &Page) -> Locator {
    page.get_by_test_id("completed-tasks-dialog")
}

/// Asks for the menu on the small card in Done.
#[track_caller]
fn open_menu_on_card(page: &Page) {
    let card = page.locator(&format!("[data-task-id=\"{TASK}\"]")).first();
    card.wait_visible(10_000);
    card.right_click();
}

/// Opens the list of all finished tasks, and asks for the menu on its first row.
#[track_caller]
fn open_menu_in_list(page: &Page) {
    let view_all = page.get_by_test_id("view-all-completed");
    view_all.wait_visible(10_000);
    view_all.click();
    all_tasks_dialog(page).wait_visible(5_000);
    let row = page.get_by_test_id("completed-task-row").first();
    row.wait_visible(5_000);
    row.right_click();
}

/// Answers the question whether to delete. Its button comes last on the page.
#[track_caller]
fn confirm_delete(page: &Page) {
    page.locator(r#"button:has-text("Delete")"#).last().click();
}

#[track_caller]
fn expect_deleted(page: &Page) {
    let deleted = || -> Vec<String> { page.read("() => window.__taskDeleteCalls", ()) };
    poll(deleted).until(|ids| ids.iter().any(|id| id == TASK));
}

#[track_caller]
fn expect_restored_to_do(page: &Page) {
    let restored = || -> Vec<Restored> { page.read("() => window.__taskUnarchiveCalls", ()) };
    poll(restored).until(|calls| {
        calls
            .iter()
            .any(|call| call.id == TASK && call.target_swimlane_id == TO_DO)
    });
}

/// Chooses To Do among the columns the menu offers.
#[track_caller]
fn choose_to_do(page: &Page) {
    entry(page, "restore-to").first().wait_visible(5_000);
    entry(page, "restore-to").having_text("To Do").click();
}

/// The finished task is open on this tab.
#[track_caller]
fn expect_open_on(page: &Page, tab: &'static str) {
    let view = page.get_by_test_id("completed-task-view");
    expect(&view).to_be_visible();
    expect(&view.get_by_role(&Role::named("tab", tab))).to_have_attribute("aria-selected", "true");
}

fn delete_from_card() {
    let page = open();
    open_menu_on_card(&page);
    expect(&entry(&page, "copy-task-id")).to_be_visible();
    expect(&entry(&page, "open-task")).to_be_visible();
    expect(&entry(&page, "restore-to").first()).to_be_visible();
    expect(&entry(&page, "delete-task")).to_be_visible();
    // The question that follows says what it does, so the entry does not.
    expect(&entry(&page, "delete-task")).to_have_text("Delete");
    // The changes come from the commits of the task, so they need no work tree.
    expect(&entry(&page, "show-changes")).to_be_visible();

    entry(&page, "delete-task").click();
    confirm_delete(&page);
    expect_deleted(&page);
}

fn delete_by_keyboard() {
    let page = open();
    let selector = format!("[data-swimlane-name=\"Done\"] [data-task-id=\"{TASK}\"]");
    let card = page.locator(&selector);
    card.wait_visible(10_000);
    // Delete is only in the menu, so nothing on the card takes a click, also under the mouse.
    card.hover();
    expect(&card.locator("button")).to_have_count(0);

    focus_by_keyboard(&page, &selector);
    page.press("Shift+F10");
    let delete = entry(&page, "delete-task");
    expect(&delete).timeout(3_000).to_be_visible();
    let is_focused = || delete.evaluate("(element) => element === document.activeElement") == true;
    // Tab stops at each entry. There are fewer than this.
    for _ in 0..20 {
        if is_focused() {
            break;
        }
        page.press("Tab");
    }
    assert!(is_focused(), "Tab does not reach Delete");

    page.press("Enter");
    expect(&page.get_by_text("Delete completed task"))
        .timeout(3_000)
        .to_be_visible();
    confirm_delete(&page);
    expect_deleted(&page);
}

fn delete_from_list() {
    let page = open();
    open_menu_in_list(&page);
    expect(&entry(&page, "copy-task-id")).to_be_visible();
    expect(&entry(&page, "restore-to").first()).to_be_visible();
    expect(&entry(&page, "delete-task")).to_be_visible();
    entry(&page, "delete-task").click();
    confirm_delete(&page);
    expect_deleted(&page);
}

fn conversation_from_card() {
    let page = open();
    open_menu_on_card(&page);
    // It comes right after Open, because both are ways to look at the task.
    let after_open = page.locator(
        r#"[data-testid="archived-context-open-task"] + [data-testid="archived-context-view-conversation"]"#,
    );
    expect(&after_open).to_have_text("View conversation");
    entry(&page, "view-conversation").click();
    expect_open_on(&page, "Conversation");
    expect(&page.get_by_test_id("completed-panel-conversation")).to_be_visible();
    // It is in the tab, and not in a window of its own.
    expect(&page.get_by_test_id("conversation-window")).to_have_count(0);
}

fn conversation_from_list() {
    let page = open();
    open_menu_in_list(&page);
    entry(&page, "view-conversation").click();
    expect(&all_tasks_dialog(&page)).to_have_count(0);
    expect_open_on(&page, "Conversation");
}

fn changes_from_card() {
    let page = open();
    open_menu_on_card(&page);
    entry(&page, "show-changes").click();
    expect_open_on(&page, "Changes");
    // The mock knows no commits of this task.
    expect(&page.get_by_test_id("completed-changes-empty-no-commits"))
        .to_have_text("No commits for this task");
    // The page has to ask for this task. The changes of a work tree would be those of the whole project here.
    let has_asked = || {
        page.evaluate_with(
            "(id) => (window.__mockTaskChangesCalls ?? []).some((call) => call.taskId === id)",
            TASK,
        )
    };
    poll(has_asked).to_be(true);
}

fn changes_from_list() {
    let page = open();
    open_menu_in_list(&page);
    entry(&page, "show-changes").click();
    expect(&all_tasks_dialog(&page)).to_have_count(0);
    expect_open_on(&page, "Changes");
}

fn active_task() {
    let page = open();
    page.evaluate_with(
        "async (lane) => {
          await window.electronAPI.tasks.create({
            title: 'Active Task', description: '', swimlane_id: lane, agent: 'claude', labels: [], priority: 0,
          });
          await window.__zustandStores.board.getState().loadBoard();
        }",
        TO_DO,
    );
    let card = page
        .locator("[data-task-id]")
        .having_text("Active Task")
        .first();
    card.wait_visible(5_000);
    card.right_click();
    expect(&page.get_by_test_id("context-edit-task")).to_be_visible();
    expect(&page.get_by_test_id("context-archive-task")).to_be_visible();
    expect(&entry(&page, "open-task")).not().to_be_visible();
}

fn restore_from_card() {
    let page = open();
    open_menu_on_card(&page);
    choose_to_do(&page);
    expect_restored_to_do(&page);
    expect(&entry(&page, "open-task")).not().to_be_visible();
}

fn restore_from_list() {
    let page = open();
    open_menu_in_list(&page);
    choose_to_do(&page);
    expect_restored_to_do(&page);
    expect(&entry(&page, "open-task")).not().to_be_visible();
}

fn with_work_tree() {
    let page = open_with_branch(r#""task-acm-worktree""#);
    open_menu_on_card(&page);
    expect(&entry(&page, "show-changes")).to_be_visible();
    expect(&entry(&page, "open-task")).to_be_visible();
    expect(&entry(&page, "delete-task")).to_be_visible();
}

fn escape() {
    let page = open();
    open_menu_on_card(&page);
    expect(&entry(&page, "open-task")).to_be_visible();
    // The menu listens on the document. A real key could end in a terminal that has the focus.
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        }",
    );
    entry(&page, "open-task").wait_hidden(3_000);
}
