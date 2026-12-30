//! An attachment that no program can open says so and names the file, in a task and in a backlog item. Without that a click on it
//! does nothing at all.
use serde_json::json;

use crate::app::{create_project, launch_page, run_id, wait_for_board};
use crate::board::{create_task, open_also};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Attachment open failure > a non-empty error string from attachments.open surfaces a warning toast naming the file",
        task_open_fails,
    ),
    (
        "Attachment open failure > a thrown error from attachments.open surfaces a warning toast with no reveal-fallback claim",
        task_open_throws,
    ),
    (
        "Backlog attachment open failure > a non-empty error string from backlogAttachments.open surfaces a warning toast naming the file",
        backlog_open_fails,
    ),
    (
        "Backlog attachment open failure > a thrown error from backlogAttachments.open surfaces a warning toast with no reveal-fallback claim",
        backlog_open_throws,
    ),
    (
        "Backlog attachment open failure > clicking an image attachment chip opens the preview and never calls backlogAttachments.open",
        backlog_image,
    ),
]);

/// What the core says when the system has no program for a file. It has shown the file in the file manager by then.
const NO_PROGRAM: &str = "No application is registered for this file type";
const SHOWN_INSTEAD: &str = "Showing it in the file manager instead.";

/// The page that the cases share. Each one says anew what an open answers, and leaves the board without a dialog.
#[track_caller]
fn make_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Attachment Open Failure Test {}", run_id()));
    page
}

/// Makes a task with one saved file that is no picture, and opens its window in the view that only reads.
#[track_caller]
fn open_task_with(page: &Page, title: &str, file: &str) -> Locator {
    create_task(page, title, "");
    let task: String = page.read(
        "async ({ title, file }) => {
          const tasks = await window.electronAPI.tasks.list();
          const task = tasks.find((candidate) => candidate.title === title);
          if (!task) throw new Error(`Task ${title} not found`);
          await window.electronAPI.attachments.add({
            task_id: task.id, filename: file, data: 'aGVsbG8=', media_type: 'application/octet-stream',
          });
          return task.id;
        }",
        json!({ "title": title, "file": file }),
    );
    open_also(page, &task);
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
}

#[track_caller]
fn close_task(dialog: &Locator) {
    dialog.get_by_test_id("task-detail-close").click();
    expect(dialog).not().to_be_visible();
}

/// Gives each backlog item this one saved file, and counts how often the core is asked to open it.
#[track_caller]
fn stub_backlog_file(page: &Page, file: &str, media_type: &str) {
    page.evaluate_with(
        "({ file, mediaType }) => {
          const backlog = window.electronAPI.backlogAttachments;
          backlog.list = async () => [{
            id: `ba-${file}`, backlog_task_id: 'unused', filename: file, file_path: `/mock/${file}`,
            media_type: mediaType, size_bytes: 10, created_at: new Date().toISOString(),
          }];
          window.__backlogAttachmentOpenCalls = 0;
          backlog.open = async () => {
            window.__backlogAttachmentOpenCalls += 1;
            return '';
          };
        }",
        json!({ "file": file, "mediaType": media_type }),
    );
}

/// Opens the dialog of a backlog item that is in no list. It is drawn only while the backlog is, so that comes first.
#[track_caller]
fn open_backlog_item(page: &Page, title: &str) -> Locator {
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("backlog-view").wait_visible(5_000);
    page.evaluate_with(
        "(title) => {
          const now = new Date().toISOString();
          window.__zustandStores.backlog.getState().setEditingItem({
            id: `backlog-attachment-open-${Date.now()}`, title, description: '', priority: 0, labels: [], position: 0,
            assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
            external_url: null, sync_status: null, external_metadata: null, attachment_count: 1,
            created_at: now, updated_at: now,
          });
        }",
        title,
    );
    let dialog = page.get_by_test_id("new-backlog-task-dialog");
    dialog.wait_visible(5_000);
    dialog
}

/// Closes that dialog the way its own button ends, and goes back to the board for the next case.
#[track_caller]
fn close_backlog_item(page: &Page) {
    page.evaluate("() => { window.__zustandStores.backlog.getState().setEditingItem(null); }");
    expect(&page.get_by_test_id("new-backlog-task-dialog"))
        .not()
        .to_be_visible();
    page.get_by_test_id("view-toggle-board").click();
    wait_for_board(page);
}

#[track_caller]
fn click_chip(dialog: &Locator) {
    let chip = dialog.get_by_test_id("attachment-chip");
    expect(&chip).to_be_visible();
    chip.get_by_test_id("attachment-open").click();
}

/// The notice that names the file, with this text.
#[track_caller]
fn expect_toast(page: &Page, file: &str, body: &str) -> Locator {
    let toast = page.get_by_test_id("toast").having_text(file);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(format!("Couldn't open \"{file}\""));
    expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
    toast
}

fn task_open_fails() {
    let page = shared(make_page);
    page.evaluate_with(
        "(answer) => { window.electronAPI.attachments.open = async () => answer; }",
        NO_PROGRAM,
    );
    let dialog = open_task_with(&page, "Open Failure Task", "archive.bin");
    click_chip(&dialog);
    // The words of the system are not repeated.
    expect_toast(&page, "archive.bin", SHOWN_INSTEAD);
    close_task(&dialog);
}

fn task_open_throws() {
    let page = shared(make_page);
    page.evaluate(
        "() => {
          window.electronAPI.attachments.open = async () => { throw new Error('Attachment not found'); };
        }",
    );
    let dialog = open_task_with(&page, "Open Throw Task", "notes.bin");
    click_chip(&dialog);
    // Here nothing was shown in the file manager.
    let toast = expect_toast(&page, "notes.bin", "Attachment not found.");
    expect(&toast).not().to_contain_text("file manager");
    close_task(&dialog);
}

fn backlog_open_fails() {
    let page = shared(make_page);
    stub_backlog_file(&page, "design-spec.bin", "application/octet-stream");
    page.evaluate_with(
        "(answer) => { window.electronAPI.backlogAttachments.open = async () => answer; }",
        NO_PROGRAM,
    );
    click_chip(&open_backlog_item(&page, "Backlog Open Failure Task"));
    expect_toast(&page, "design-spec.bin", SHOWN_INSTEAD);
    close_backlog_item(&page);
}

fn backlog_open_throws() {
    let page = shared(make_page);
    stub_backlog_file(&page, "notes-backlog.bin", "application/octet-stream");
    page.evaluate(
        "() => {
          window.electronAPI.backlogAttachments.open = async () => { throw new Error('Attachment not found'); };
        }",
    );
    click_chip(&open_backlog_item(&page, "Backlog Open Throw Task"));
    let toast = expect_toast(&page, "notes-backlog.bin", "Attachment not found.");
    expect(&toast).not().to_contain_text("file manager");
    close_backlog_item(&page);
}

/// The app shows a picture by itself, so no other program is asked.
fn backlog_image() {
    let page = shared(make_page);
    stub_backlog_file(&page, "diagram-preview.png", "image/png");
    click_chip(&open_backlog_item(&page, "Backlog Image Preview Task"));
    // It lies beside the dialog in the page and not inside.
    let preview = page.get_by_test_id("attachment-preview-overlay");
    expect(&preview).to_be_visible();
    expect(&preview).to_contain_text("diagram-preview.png");
    let calls = page.evaluate("() => window.__backlogAttachmentOpenCalls");
    assert_eq!(calls, 0, "the core was asked to open it");
    close_backlog_item(&page);
}
