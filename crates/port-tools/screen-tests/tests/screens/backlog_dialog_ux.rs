//! The dialog of a backlog item. Without these an Escape throws typed text away, a delete that failed looks done and turns off its
//! own question, or a saved attachment keeps the dialog from closing.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "New Backlog Task Dialog - Discard Confirm (create mode) > escape on a dirty create form shows discard confirm; Keep editing returns to the form",
        create_keep_editing,
    ),
    (
        "New Backlog Task Dialog - Discard Confirm (create mode) > escape on dirty create form, then Discard, closes the dialog",
        create_discard,
    ),
    (
        "New Backlog Task Dialog - Discard Confirm (create mode) > escape closes immediately when the create form is clean (no input)",
        create_clean,
    ),
    (
        "New Backlog Task Dialog - Discard Confirm (edit mode) > changing a field in edit mode makes the form dirty and Escape shows discard confirm",
        edit_dirty,
    ),
    (
        "New Backlog Task Dialog - Discard Confirm (edit mode) > escape on an unchanged edit dialog closes immediately without a confirm",
        edit_clean,
    ),
    (
        "New Backlog Task Dialog - Maximize Toggle > maximize button is present and clicking it maximizes the dialog; clicking again restores",
        maximize_by_button,
    ),
    (
        "New Backlog Task Dialog - Maximize Toggle > Ctrl+Shift+M hotkey toggles maximize; restore before closing to avoid sentinel leakage",
        maximize_by_keys,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > header shows the Plus icon in create mode and the Pencil icon in edit mode",
        header_icon,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > header carries no priority badge: the Priority field below shows it",
        no_priority_in_header,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > header shows a source link only when external_source and external_url are set, and opens it",
        source_link,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > meta row is edit-mode only, always shows Created and updated as one sentence, and the assignee chip only when set",
        meta_row,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > Delete is absent in create mode and present in edit mode; confirming deletes the item and closes",
        delete,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > Delete with skipDeleteConfirm set deletes immediately with no confirm dialog",
        delete_without_question,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > opening an edit item with a saved attachment and Escape closes immediately, no false discard confirm",
        saved_attachment,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > a rejected delete keeps the dialog open, toasts an error, and does not persist \"don't ask again\"",
        delete_fails,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > a rejected create keeps the dialog open with the title intact and toasts an error",
        create_fails,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > checking \"don't ask again\" on a successful delete persists skipDeleteConfirm",
        delete_and_never_ask,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > Name from prompt button appears once the description is filled and updates the title",
        name_from_prompt,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > header uses a plain external-link icon and \"Open in <source>\" name for a non-GitHub source",
        source_name,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > header hides the source link when external_source is set but external_url is null",
        source_without_link,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > a rejected backlogAttachments.remove surfaces the \"Couldn't remove\" warning toast, and the chip stays",
        remove_fails,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > adding a pending attachment in edit mode makes the form dirty and Escape shows the discard confirm",
        pending_attachment,
    ),
    (
        "New Backlog Task Dialog - Header, Delete, Meta > Enter while the delete confirm is open does not submit the edit form over it",
        enter_over_question,
    ),
]);

const DISCARD_QUESTION: &str = "Discard unsaved changes?";
const DELETE_QUESTION: &str = "Delete backlog task";

#[track_caller]
fn make_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("backlog-dialog-{}", run_id()));
    page
}

/// The page that the cases share, with an empty backlog open. A case may leave an item, and the next one looks for the only row.
#[track_caller]
fn open() -> Page {
    let page = Page::clone(&shared(make_page));
    page.evaluate(
        "async () => {
          const { backlog } = window.electronAPI;
          const items = await backlog.list();
          for (const { id } of items) await backlog.delete(id);
          if (items.length > 0) await window.__zustandStores.backlog.getState().loadBacklog();
        }",
    );
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("backlog-view").wait_visible(5_000);
    page
}

/// The same for a case that also looks whether the view is there.
#[track_caller]
fn open_shown() -> Page {
    let page = open();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    page
}

#[track_caller]
fn open_backlog(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("new-backlog-task-dialog")
}

fn title(page: &Page) -> Locator {
    page.get_by_test_id("backlog-task-title")
}

fn text(page: &Page, words: &str) -> Locator {
    page.locator(&format!("text={words}"))
}

/// A question over the dialog, by its headline.
fn question(page: &Page, words: &str) -> Locator {
    page.locator(&format!("h3:has-text(\"{words}\")"))
}

fn button(page: &Page, words: &str) -> Locator {
    page.locator(&format!("button:has-text(\"{words}\")"))
}

/// The button of the question. The dialog below it has one with the same word.
fn upper_button(page: &Page, words: &str) -> Locator {
    button(page, words).last()
}

fn chip(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("attachment-chip")
}

/// Opens the dialog for a new item.
#[track_caller]
fn open_new(page: &Page) -> Locator {
    page.get_by_test_id("new-backlog-task-btn").click();
    expect(&dialog(page)).to_be_visible();
    expect(&title(page)).to_be_visible();
    dialog(page)
}

#[track_caller]
fn create_item(page: &Page, name: &str) {
    page.get_by_test_id("new-backlog-task-btn").click();
    title(page).fill(name);
    page.get_by_test_id("create-backlog-task-btn").click();
    dialog(page).wait_hidden(3_000);
}

/// Makes an item, and looks that it is in the list.
#[track_caller]
fn create_shown_item(page: &Page, name: &str) {
    create_item(page, name);
    expect(&text(page, name)).to_be_visible();
}

/// The backlog with one item in it.
#[track_caller]
fn open_with_item() -> Page {
    let page = open();
    create_item(&page, "Original title");
    page.get_by_test_id("backlog-task-row").wait_visible(5_000);
    page
}

/// Opens the only item through the menu of its row.
#[track_caller]
fn edit_item(page: &Page) {
    page.get_by_test_id("backlog-row-menu-btn").click();
    page.get_by_test_id("context-edit-item").click();
}

/// The same, and looks that the dialog is there.
#[track_caller]
fn edit_shown_item(page: &Page) -> Locator {
    edit_item(page);
    expect(&dialog(page)).to_be_visible();
    dialog(page)
}

/// Opens an item that is in no list. No user can fill some of its fields, such as the one it is assigned to.
#[track_caller]
fn edit_made_up(page: &Page, name: &str, fields: &Value) -> Locator {
    open_backlog(page);
    page.evaluate_with(
        "({ title, fields }) => {
          const now = new Date().toISOString();
          window.__zustandStores.backlog.getState().setEditingItem({
            id: `backlog-header-test-${Date.now()}`, title, description: '', priority: 0, labels: [], position: 0,
            assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null,
            sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
            ...fields,
          });
        }",
        json!({ "title": name, "fields": fields }),
    );
    expect(&dialog(page)).to_be_visible();
    dialog(page)
}

/// Escape, which closes the dialog at once.
#[track_caller]
fn escape_closes(page: &Page) {
    page.press("Escape");
    expect(&dialog(page)).not().to_be_visible();
}

#[track_caller]
fn discard(page: &Page) {
    button(page, "Discard").click();
    expect(&dialog(page)).not().to_be_visible();
}

#[track_caller]
fn delete_in(dialog: &Locator) {
    dialog.get_by_test_id("delete-backlog-task-btn").click();
}

#[track_caller]
fn never_ask_again(page: &Page) {
    page.locator("label")
        .having_text("Don't ask again")
        .locator(r#"input[type="checkbox"]"#)
        .check();
}

/// Whether the setting to delete without a question is on.
#[track_caller]
fn skips_question(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.config.getState().config.skipDeleteConfirm ?? null")
}

#[track_caller]
fn set_skips_question(page: &Page, skips: bool) {
    page.evaluate_with(
        "async (skipDeleteConfirm) => {
          await window.__zustandStores.config.getState().updateConfig({ skipDeleteConfirm });
        }",
        skips,
    );
}

/// Gives each item this one saved file.
#[track_caller]
fn save_attachment(page: &Page, file: &str) {
    page.evaluate_with(
        "(file) => {
          window.electronAPI.backlogAttachments.list = async () => [{
            id: `ba-${file}`, backlog_task_id: 'unused', filename: file, file_path: `/mock/${file}`,
            media_type: 'application/pdf', size_bytes: 10, created_at: new Date().toISOString(),
          }];
        }",
        file,
    );
}

/// Has the core refuse this method of the backlog, until `accept` puts the real one back.
#[track_caller]
fn refuse(page: &Page, method: &str, why: &str) {
    page.evaluate_with(
        "([method, why]) => {
          const { backlog } = window.electronAPI;
          window.__accepting = backlog[method];
          backlog[method] = async () => { throw new Error(why); };
        }",
        [method, why],
    );
}

#[track_caller]
fn accept(page: &Page, method: &str) {
    page.evaluate_with(
        "(method) => { window.electronAPI.backlog[method] = window.__accepting; }",
        method,
    );
}

/// The notice with this title says why.
#[track_caller]
fn expect_toast(page: &Page, title: &str, body: &str) {
    let toast = page.get_by_test_id("toast").having_text(title);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
}

fn create_keep_editing() {
    let page = open();
    let dialog = open_new(&page);
    title(&page).fill("New backlog item");

    page.press("Escape");
    let question = question(&page, DISCARD_QUESTION);
    expect(&question).to_be_visible();

    button(&page, "Keep editing").click();
    expect(&question).not().to_be_visible();
    expect(&title(&page)).to_be_visible();

    // Cancel asks nothing, also with text in the form.
    button(&page, "Cancel").click();
    expect(&dialog).not().to_be_visible();
}

fn create_discard() {
    let page = open();
    open_new(&page);
    title(&page).fill("Another backlog item");
    page.press("Escape");
    expect(&question(&page, DISCARD_QUESTION)).to_be_visible();
    discard(&page);
}

fn create_clean() {
    let page = open();
    open_new(&page);
    escape_closes(&page);
}

fn edit_dirty() {
    let page = open_with_item();
    edit_shown_item(&page);
    expect(&title(&page)).to_have_value("Original title");
    title(&page).fill("Changed title");

    page.press("Escape");
    let question = question(&page, DISCARD_QUESTION);
    expect(&question).to_be_visible();

    button(&page, "Keep editing").click();
    expect(&question).not().to_be_visible();
    expect(&title(&page)).to_have_value("Changed title");

    page.press("Escape");
    expect(&question).to_be_visible();
    discard(&page);

    // Nothing was saved.
    expect(&text(&page, "Original title")).to_be_visible();
    expect(&text(&page, "Changed title")).not().to_be_visible();
}

fn edit_clean() {
    let page = open_with_item();
    edit_item(&page);
    expect(&title(&page)).to_have_value("Original title");
    escape_closes(&page);
    expect(&text(&page, "Original title")).to_be_visible();
}

/// The classes of what lies around the dialog.
#[track_caller]
fn backdrop(dialog: &Locator) -> String {
    let classes = dialog.evaluate("(element) => element.parentElement?.className ?? ''");
    classes.as_str().unwrap_or_default().to_owned()
}

fn maximize_by_button() {
    let page = open();
    let dialog = open_new(&page);
    let maximize = page.get_by_test_id("dialog-maximize");
    expect(&maximize).to_be_visible();

    // The dialog has a height of its own, which the field for the description fills.
    expect(&maximize).to_have_attribute("aria-label", "Maximize dialog");
    expect(&dialog).to_have_class(pattern(r"w-\[840px\]", ""));
    expect(&dialog).to_have_class(pattern(r"h-\[80vh\]", ""));
    expect(&dialog).to_have_class(pattern("rounded-lg", ""));

    // It fills all between the title bar and the status bar.
    maximize.click();
    expect(&maximize).to_have_attribute("aria-label", "Restore dialog");
    expect(&dialog).to_have_class(pattern("w-full", ""));
    expect(&dialog).to_have_class(pattern("h-full", ""));
    expect(&dialog).to_have_class(pattern("rounded-none", ""));
    let around = backdrop(&dialog);
    assert!(around.contains("top-10"), "it has {around}");
    assert!(around.contains("bottom-9"), "it has {around}");

    maximize.click();
    expect(&maximize).to_have_attribute("aria-label", "Maximize dialog");
    expect(&dialog).to_have_class(pattern(r"w-\[840px\]", ""));
    expect(&dialog).to_have_class(pattern("rounded-lg", ""));
    let around = backdrop(&dialog);
    assert!(around.contains("inset-0"), "it has {around}");
    assert!(!around.contains("top-10"), "it has {around}");

    escape_closes(&page);
}

fn maximize_by_keys() {
    let page = open();
    let dialog = open_new(&page);
    expect(&dialog).to_have_class(pattern(r"w-\[840px\]", ""));

    page.press("Control+Shift+M");
    expect(&dialog).to_have_class(pattern("w-full", ""));
    expect(&dialog).to_have_class(pattern("rounded-none", ""));

    // The app keeps the size for the next dialog, so this also puts it back for the next case.
    page.press("Control+Shift+M");
    expect(&dialog).to_have_class(pattern(r"w-\[840px\]", ""));
    expect(&dialog).not().to_have_class(pattern("w-full", ""));

    escape_closes(&page);
}

fn header_icon() {
    let page = open_shown();
    let created = open_new(&page);
    expect(&created.locator("svg.lucide-plus")).to_be_visible();
    expect(&created.locator("svg.lucide-pencil")).to_have_count(0);
    escape_closes(&page);

    let edited = edit_made_up(&page, "Icon check item", &json!({}));
    expect(&edited.locator("svg.lucide-pencil")).to_be_visible();
    expect(&edited.locator("svg.lucide-plus")).to_have_count(0);
    escape_closes(&page);
}

/// Chooses a priority in the field of the dialog.
#[track_caller]
fn pick_priority(field: &Locator, level: &str) {
    field.click();
    let option = format!("[data-testid=\"backlog-task-priority-option\"][data-value=\"{level}\"]");
    field.page().locator(&option).click();
    expect(field).to_have_attribute("data-value", level);
}

/// A mark beside the title would say again what the field right below it says.
fn no_priority_in_header() {
    let page = open_shown();
    let dialog = open_new(&page);
    let headline = dialog.locator("h3");
    expect(&headline).to_have_text("New Backlog Task");

    let field = dialog.get_by_test_id("backlog-task-priority");
    field.click();
    let meters = page
        .get_by_test_id("backlog-task-priority-option")
        .get_by_test_id("priority-meter");
    expect(&meters).to_have_count(5);
    page.press("Escape");
    expect(&dialog).to_be_visible();

    pick_priority(&field, "2");
    expect(&field).to_contain_text("Medium");
    let filled = field
        .get_by_test_id("priority-meter")
        .locator("[data-filled]");
    expect(&filled).to_have_count(2);
    expect(&headline).to_have_text("New Backlog Task");
    expect(&headline.get_by_test_id("priority-pill")).to_have_count(0);

    // With None the form is as it was, so Escape asks nothing.
    pick_priority(&field, "0");
    escape_closes(&page);
}

fn link(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("backlog-task-external-link")
}

fn source_link() {
    let page = open();
    let plain = edit_made_up(&page, "No source item", &json!({}));
    expect(&link(&plain)).to_have_count(0);
    escape_closes(&page);

    let url = "https://github.com/kangentic/kangentic/issues/42";
    let source = json!({ "external_source": "github_issues", "external_url": url });
    let imported = edit_made_up(&page, "Imported item", &source);
    expect(&link(&imported)).to_be_visible();
    link(&imported).click();
    let opened: Vec<String> = page.read("() => window.__openedExternalUrls ?? []", ());
    assert!(
        opened.iter().any(|opened| opened == url),
        "it opened {opened:?}"
    );
    escape_closes(&page);
}

/// Both times stand in one sentence. Two of them side by side would read as a stutter right after an item was made.
fn meta_row() {
    let page = open_shown();
    let created = open_new(&page);
    expect(&created.get_by_test_id("backlog-task-meta")).to_have_count(0);
    escape_closes(&page);

    let times = page.evaluate(
        "() => ({
          created_at: new Date(Date.now() - 4 * 24 * 60 * 60 * 1000).toISOString(),
          updated_at: new Date(Date.now() - 2 * 60 * 1000).toISOString(),
        })",
    );
    let edited = edit_made_up(&page, "Edited item", &times);
    let meta = edited.get_by_test_id("backlog-task-meta");
    expect(&meta).to_be_visible();
    expect(&meta).to_contain_text("Created");
    expect(&meta).to_contain_text("updated");
    expect(&meta).not().to_contain_text("@");
    escape_closes(&page);

    let assigned = edit_made_up(&page, "Assigned item", &json!({ "assignee": "octocat" }));
    expect(&assigned.get_by_test_id("backlog-task-meta")).to_contain_text("@octocat");
    escape_closes(&page);
}

fn delete() {
    let page = open_shown();
    let created = open_new(&page);
    expect(&created.get_by_test_id("delete-backlog-task-btn")).to_have_count(0);
    escape_closes(&page);

    create_shown_item(&page, "Delete me from the dialog");
    let edited = edit_shown_item(&page);
    expect(&edited.get_by_test_id("delete-backlog-task-btn")).to_be_visible();
    delete_in(&edited);
    expect(&question(&page, DELETE_QUESTION)).to_be_visible();
    upper_button(&page, "Delete").click();

    expect(&edited).not().to_be_visible();
    expect(&text(&page, "Delete me from the dialog"))
        .not()
        .to_be_visible();
}

fn delete_without_question() {
    let page = open_shown();
    create_shown_item(&page, "Delete me without asking");
    set_skips_question(&page, true);

    let edited = edit_shown_item(&page);
    delete_in(&edited);
    expect(&edited).timeout(3_000).not().to_be_visible();
    expect(&text(&page, "Delete me without asking"))
        .not()
        .to_be_visible();
    set_skips_question(&page, false);
}

/// The saved files of an item come into the same list as those the user adds, and only the latter are a change.
fn saved_attachment() {
    let page = open();
    save_attachment(&page, "spec.pdf");
    let dialog = edit_made_up(&page, "Has a saved attachment", &json!({}));
    expect(&chip(&dialog)).to_be_visible();
    escape_closes(&page);
    expect(&question(&page, DISCARD_QUESTION))
        .not()
        .to_be_visible();
    page.evaluate("() => { window.electronAPI.backlogAttachments.list = async () => []; }");
}

fn delete_fails() {
    let page = open_shown();
    create_shown_item(&page, "Delete failure item");
    refuse(&page, "delete", "mock delete failure");

    let edited = edit_shown_item(&page);
    delete_in(&edited);
    let question = question(&page, DELETE_QUESTION);
    expect(&question).to_be_visible();
    never_ask_again(&page);
    upper_button(&page, "Delete").click();

    expect_toast(
        &page,
        "Couldn't delete backlog task",
        "Mock delete failure.",
    );
    expect(&question).to_be_visible();
    expect(&edited).to_be_visible();
    assert_eq!(
        skips_question(&page),
        false,
        "a delete that failed turned the question off"
    );
    expect(&text(&page, "Delete failure item")).to_be_visible();

    // Nothing in the form was changed, so Escape closes it once the question is gone.
    upper_button(&page, "Cancel").click();
    expect(&question).not().to_be_visible();
    escape_closes(&page);

    accept(&page, "delete");
    page.evaluate(
        "async () => {
          const { items, deleteItem } = window.__zustandStores.backlog.getState();
          const left = items.find((item) => item.title === 'Delete failure item');
          if (left) await deleteItem(left.id);
        }",
    );
    expect(&text(&page, "Delete failure item"))
        .not()
        .to_be_visible();
}

fn create_fails() {
    let page = open_shown();
    refuse(&page, "create", "mock create failure");
    let dialog = open_new(&page);
    title(&page).fill("Create failure item");
    page.get_by_test_id("create-backlog-task-btn").click();

    expect_toast(&page, "Couldn't save backlog task", "Mock create failure.");
    expect(&dialog).to_be_visible();
    expect(&title(&page)).to_have_value("Create failure item");

    accept(&page, "create");
    page.press("Escape");
    discard(&page);
}

fn delete_and_never_ask() {
    let page = open_shown();
    create_shown_item(&page, "Delete with dont ask again");
    let edited = edit_shown_item(&page);
    delete_in(&edited);
    expect(&question(&page, DELETE_QUESTION)).to_be_visible();
    never_ask_again(&page);
    upper_button(&page, "Delete").click();

    expect(&edited).not().to_be_visible();
    expect(&text(&page, "Delete with dont ask again"))
        .not()
        .to_be_visible();
    assert_eq!(
        skips_question(&page),
        true,
        "it will ask again the next time"
    );
    set_skips_question(&page, false);
}

fn name_from_prompt() {
    let page = open_shown();
    // The agent for automations gives the name, and the mock has none chosen.
    page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ automation: { agent: 'claude', model: 'claude-haiku-5-5', effort: null } });
          await window.__zustandStores.config.getState().loadConfig();
        }",
    );
    let dialog = open_new(&page);
    let from_prompt = dialog.get_by_test_id("name-from-prompt-button");
    expect(&from_prompt).to_have_count(0);
    dialog
        .get_by_test_id("backlog-task-description")
        .fill("rename a backlog item whose title is fix bug");
    expect(&from_prompt).to_be_visible();

    page.evaluate(
        "() => {
          window.__mockAgentSummarize = ({ prompt }) => ({ ok: true, title: `Suggested: ${prompt.slice(0, 20)}` });
        }",
    );
    from_prompt.click();
    expect(&dialog.get_by_test_id("backlog-task-title")).to_have_value(pattern("^Suggested:", ""));

    page.evaluate("() => { delete window.__mockAgentSummarize; }");
    page.press("Escape");
    expect(&question(&page, DISCARD_QUESTION)).to_be_visible();
    discard(&page);
}

/// The name is that of the list for imports, and not the word the item is saved with.
fn source_name() {
    let page = open();
    let source = json!({
        "external_source": "jira",
        "external_url": "https://example.atlassian.net/browse/ISSUE-1",
    });
    let jira = edit_made_up(&page, "Jira item", &source);
    expect(&link(&jira)).to_be_visible();
    expect(&link(&jira)).to_have_accessible_name("Open in Jira");
    escape_closes(&page);

    let source = json!({
        "external_source": "github_issues",
        "external_url": "https://github.com/kangentic/kangentic/issues/7",
    });
    let github = edit_made_up(&page, "GitHub title check item", &source);
    expect(&link(&github)).to_have_accessible_name("Open in GitHub");
    escape_closes(&page);
}

fn source_without_link() {
    let page = open();
    let source = json!({ "external_source": "jira", "external_url": null });
    let dialog = edit_made_up(&page, "Source with no url item", &source);
    expect(&link(&dialog)).to_have_count(0);
    escape_closes(&page);
}

fn remove_fails() {
    let page = open();
    save_attachment(&page, "notes.pdf");
    page.evaluate(
        "() => {
          window.electronAPI.backlogAttachments.remove = async () => {
            throw new Error('EBADF: bad file descriptor, unlink');
          };
        }",
    );
    let dialog = edit_made_up(
        &page,
        "Has a saved attachment that fails to remove",
        &json!({}),
    );
    let chip = chip(&dialog);
    expect(&chip).to_be_visible();
    chip.get_by_test_id("attachment-remove").click();

    expect_toast(
        &page,
        "Couldn't remove attachment",
        "EBADF: bad file descriptor, unlink.",
    );
    expect(&chip).to_have_count(1);

    // Nothing was changed, so Escape asks nothing.
    escape_closes(&page);
    page.evaluate(
        "() => {
          window.electronAPI.backlogAttachments.list = async () => [];
          window.electronAPI.backlogAttachments.remove = async () => {};
        }",
    );
}

/// Pastes a picture into the description.
#[track_caller]
fn paste_picture(page: &Page) {
    page.evaluate(
        r#"() => {
          const encoded = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
          const bytes = Uint8Array.from(atob(encoded), (letter) => letter.charCodeAt(0));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([bytes], 'pending.png', { type: 'image/png' }));
          document.querySelector('[data-testid="backlog-task-description"]')?.dispatchEvent(
            new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }),
          );
        }"#,
    );
}

fn pending_attachment() {
    let page = open();
    let dialog = edit_made_up(&page, "Has a pending attachment", &json!({}));
    paste_picture(&page);
    let chip = chip(&dialog);
    expect(&chip).to_be_visible();
    // The dialog listens for Escape anew after it has drawn the chip, and the old listener still takes the form for unchanged. The
    // hover waits until the chip stands still over some frames, which is after that.
    chip.hover();

    page.press("Escape");
    expect(&question(&page, DISCARD_QUESTION)).to_be_visible();
    discard(&page);
}

/// The question to delete does not take Enter for a yes. So the key would go on to the form below, save it and close all of it.
fn enter_over_question() {
    let page = open_shown();
    create_shown_item(&page, "Enter guard item");
    let edited = edit_shown_item(&page);
    let field = edited.get_by_test_id("backlog-task-title");
    field.fill("Enter guard item CHANGED");

    delete_in(&edited);
    let question_to_delete = question(&page, DELETE_QUESTION);
    expect(&question_to_delete).to_be_visible();

    // The question holds back only Tab, so the field below can still get the focus.
    field.focus();
    field.press("Enter");
    expect(&question_to_delete).to_be_visible();
    expect(&edited).to_be_visible();
    expect(&field).to_have_value("Enter guard item CHANGED");

    upper_button(&page, "Cancel").click();
    expect(&question_to_delete).not().to_be_visible();
    page.press("Escape");
    expect(&question(&page, DISCARD_QUESTION)).to_be_visible();
    discard(&page);
    expect(&text(&page, "Enter guard item CHANGED"))
        .not()
        .to_be_visible();
    expect(&text(&page, "Enter guard item")).to_be_visible();
}
