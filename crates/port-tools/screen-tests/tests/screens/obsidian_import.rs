//! Importing from Obsidian: a source is a folder that the user chooses, a source whose folder moved offers another one, and the link
//! of an imported note opens its file.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Adding an Obsidian source > picking Notes opens the folder dialog and stops at the form, whose Connect saves the folder with its Label",
        add_a_folder,
    ),
    (
        "Adding an Obsidian source > a folder outside any vault is refused in the form, and nothing opens",
        folder_in_no_vault,
    ),
    (
        "A saved Obsidian source whose folder moved > shows the folder problem with Choose folder, which swaps in the new folder",
        choose_the_new_folder,
    ),
    (
        "A saved Obsidian source whose folder moved > choosing the same folder again removes nothing, clears the banner and loads the list",
        choose_the_same_folder,
    ),
    (
        "A saved Obsidian source whose folder moved > a failed remove of the old source still opens the dialog on the new folder",
        old_source_stays,
    ),
    (
        "The Import popover for folder sources > a saved Obsidian source describes itself by its folder, a GitHub source has no such tip",
        tip_of_a_source,
    ),
    (
        "The link on an imported backlog item > a local note opens its file, any other item opens its web page",
        link_of_a_row,
    ),
    (
        "The link on an imported backlog item > the edit dialog link is named and routed the same way",
        link_in_the_dialog,
    ),
]);

const FOLDER: &str = "/vaults/Work/Projects";
const NEW_FOLDER: &str = "/vaults/Moved/Work/Projects";
const SAVED_AT: &str = "2025-01-01T00:00:00.000Z";
const NOTE_FILE: &str = "D:/Notes/Projects/Plan.md";
const LINEAR_PAGE: &str = "https://linear.app/example/issue/ENG-1/fix";

/// Sets how the mock answers from now on.
#[track_caller]
fn set_mock(page: &Page, values: Value) {
    page.evaluate_with("(values) => { Object.assign(window, values); }", values);
}

/// A list that the mock writes down as it is asked.
#[track_caller]
fn listed(page: &Page, name: &str) -> Value {
    page.evaluate_with("(name) => window[name] ?? []", name)
}

#[track_caller]
fn added(page: &Page) -> Value {
    listed(page, "__mockImportSourcesAddCalls")
}

#[track_caller]
fn removed(page: &Page) -> Value {
    listed(page, "__mockImportSourcesRemoved")
}

#[track_caller]
fn opened_files(page: &Page) -> Value {
    listed(page, "__mockOpenedPaths")
}

#[track_caller]
fn opened_pages(page: &Page) -> Value {
    listed(page, "__openedExternalUrls")
}

fn import_dialog(page: &Page) -> Locator {
    page.get_by_test_id("import-dialog")
}

fn banner(page: &Page) -> Locator {
    page.get_by_test_id("import-cli-error")
}

#[track_caller]
fn open_sources(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("import-sources-btn").first().click();
}

#[track_caller]
fn open_source_types(page: &Page) {
    open_sources(page);
    page.get_by_test_id("add-import-source-btn").first().click();
    page.get_by_role(&Role::named("button", pattern("Obsidian", "")))
        .click();
    expect(&page.get_by_test_id("import-source-type-obsidian_notes")).to_be_visible();
}

fn moved_source() -> Value {
    json!({
        "id": "obsidian-src", "source": "obsidian_notes", "label": "Work: Projects", "repository": FOLDER, "url": FOLDER,
        "createdAt": SAVED_AT,
    })
}

/// The Import dialog of a source whose folder is gone.
#[track_caller]
fn open_moved_source(project: &str) -> Page {
    let page = launch_page();
    create_project(&page, project);
    let problem = format!("Folder not found: {FOLDER}");
    set_mock(
        &page,
        json!({
            "__mockImportSourcesPreset": [moved_source()],
            "__mockImportCheckCli": {
                FOLDER: { "available": false, "authenticated": false, "error": &problem },
            },
        }),
    );
    open_sources(&page);
    page.get_by_text("Work: Projects").click();
    expect(&banner(&page)).to_contain_text(problem);
    page
}

#[track_caller]
fn choose_folder(page: &Page) {
    page.get_by_test_id("import-choose-folder-btn").click();
}

fn add_a_folder() {
    let page = launch_page();
    create_project(&page, "obsidian-add");
    set_mock(&page, json!({ "__mockFolderPath": FOLDER }));
    open_source_types(&page);
    page.get_by_test_id("import-source-type-obsidian_notes")
        .click();

    // The folder waits in the form, and gives the label its name.
    expect(&page.get_by_test_id("import-source-url-readonly")).to_have_text(FOLDER);
    expect(&page.get_by_test_id("import-source-label-input")).to_have_value("Projects");
    assert_eq!(added(&page), json!([]));

    page.get_by_test_id("import-source-connect-btn").click();
    expect(&import_dialog(&page)).to_be_visible();
    assert_eq!(
        added(&page),
        json!([{ "source": "obsidian_notes", "url": FOLDER, "taskLabel": "Projects" }])
    );
    let title = page.evaluate("() => window.__mockSelectFolderLastOptions?.title");
    assert_eq!(title, "Choose a folder in your Obsidian vault");
}

fn folder_in_no_vault() {
    let page = launch_page();
    create_project(&page, "obsidian-refused");
    set_mock(
        &page,
        json!({
            "__mockFolderPath": "/notes/Recipes",
            // The way a refusal of the core arrives.
            "__mockImportSourcesAddError":
                "Error invoking remote method 'backlog:importSourcesAdd': RefusalError: Not in a vault: /notes/Recipes",
        }),
    );
    open_source_types(&page);
    page.get_by_test_id("import-source-type-obsidian_checklist")
        .click();
    page.get_by_test_id("import-source-connect-btn").click();

    expect(&page.get_by_test_id("import-source-error"))
        .to_have_text("Not in a vault: /notes/Recipes");
    expect(&page.get_by_test_id("import-source-form")).to_be_visible();
    expect(&import_dialog(&page)).to_have_count(0);

    page.get_by_test_id("import-submenu-back-btn").click();
    expect(&page.get_by_test_id("import-source-type-obsidian_notes")).to_be_visible();
}

/// The mock gives a new source its folder as its label.
fn choose_the_new_folder() {
    let page = open_moved_source("obsidian-moved");
    set_mock(&page, json!({ "__mockFolderPath": NEW_FOLDER }));
    choose_folder(&page);
    expect(&import_dialog(&page)).to_contain_text(NEW_FOLDER);
    expect(&banner(&page)).to_have_count(0);
    assert_eq!(removed(&page), json!(["obsidian-src"]));
}

/// The drive is back. The core answers with the source that it has already.
fn choose_the_same_folder() {
    let page = open_moved_source("obsidian-moved-same");
    set_mock(
        &page,
        json!({
            "__mockFolderPath": FOLDER,
            "__mockImportCheckCli": { FOLDER: { "available": true, "authenticated": true } },
            "__mockImportReconcile": [{
                "externalId": "note-1", "externalSource": "obsidian_notes",
                "externalUrl": "file:///vaults/Work/Projects/Plan.md", "title": "Plan the launch", "body": "", "labels": [],
                "assignee": null, "state": "open", "stateCategory": "open", "workItemType": "", "createdAt": SAVED_AT,
                "updatedAt": SAVED_AT, "alreadyImported": false, "fileAttachments": [], "attachmentCount": 0,
            }],
        }),
    );
    choose_folder(&page);
    expect(&page.get_by_test_id("import-issue-note-1")).to_be_visible();
    expect(&banner(&page)).to_have_count(0);
    assert_eq!(
        added(&page),
        json!([{ "source": "obsidian_notes", "url": FOLDER }])
    );
    assert_eq!(removed(&page), json!([]));
    expect(&import_dialog(&page)).to_contain_text("Work: Projects");
}

fn old_source_stays() {
    let page = open_moved_source("obsidian-moved-remove-fails");
    set_mock(
        &page,
        json!({
            "__mockFolderPath": NEW_FOLDER,
            "__mockImportSourcesRemoveError": "database is locked",
        }),
    );
    choose_folder(&page);
    expect(&import_dialog(&page)).to_contain_text(NEW_FOLDER);
    expect(&banner(&page)).to_have_count(0);
    assert_eq!(removed(&page), json!(["obsidian-src"]));
}

fn tip_of_a_source() {
    let page = launch_page();
    create_project(&page, "obsidian-row-tip");
    let repository = "example-org/example-repo";
    set_mock(
        &page,
        json!({ "__mockImportSourcesPreset": [
            moved_source(),
            {
                "id": "github-src", "source": "github_issues", "label": repository, "repository": repository,
                "url": "https://github.com/example-org/example-repo", "createdAt": SAVED_AT,
            },
        ] }),
    );
    open_sources(&page);

    let folder = page
        .get_by_test_id("import-source-obsidian-src")
        .get_by_text("Work: Projects");
    folder.hover();
    expect(&folder).to_have_accessible_description(FOLDER);

    let github = page
        .get_by_test_id("import-source-github-src")
        .get_by_text(repository);
    github.hover();
    expect(&github).to_have_accessible_description("");
}

fn backlog_item(position: u32, id: &str, title: &str, source: &str, url: &str) -> Value {
    json!({
        "id": id, "title": title, "description": "", "priority": 0, "labels": [], "position": position, "assignee": null,
        "due_date": null, "item_type": null, "external_id": id, "external_source": source, "external_url": url,
        "sync_status": null, "external_metadata": null, "attachment_count": 0, "created_at": SAVED_AT,
        "updated_at": SAVED_AT,
    })
}

fn note_item() -> Value {
    let url = format!("file:///{NOTE_FILE}");
    backlog_item(0, "backlog-note", "Plan the launch", "obsidian_notes", &url)
}

fn linear_item() -> Value {
    backlog_item(
        1,
        "backlog-linear",
        "Fix the importer",
        "linear",
        LINEAR_PAGE,
    )
}

fn backlog_rows(page: &Page) -> Locator {
    page.get_by_test_id("backlog-task-row")
}

/// A backlog with a note and an issue of Linear.
#[track_caller]
fn open_backlog(project: &str) -> Page {
    let page = launch_page();
    create_project(&page, project);
    page.evaluate_with(
        "(items) => { window.__mockPreConfigure((state) => { state.backlogTasks.push(...items); }); }",
        json!([note_item(), linear_item()]),
    );
    page.get_by_test_id("view-toggle-backlog").click();
    // The page read its list as the project opened, so it has to hear of the new items.
    page.evaluate(
        "() => window.__mockFireBacklogChangedByAgent?.(window.__zustandStores?.project.getState().currentProject?.id ?? '')",
    );
    expect(&backlog_rows(&page)).to_have_count(2);
    page
}

fn link_of_a_row() {
    let page = open_backlog("obsidian-row-link");
    backlog_rows(&page)
        .having_text("Plan the launch")
        .get_by_role(&Role::exactly("button", "Open file"))
        .click();
    poll(|| opened_files(&page)).to_be(json!([NOTE_FILE]));
    assert_eq!(opened_pages(&page), json!([]));

    backlog_rows(&page)
        .having_text("Fix the importer")
        .get_by_role(&Role::exactly("button", "Open in Linear"))
        .click();
    poll(|| opened_pages(&page)).to_be(json!([LINEAR_PAGE]));
    assert_eq!(opened_files(&page), json!([NOTE_FILE]));
}

fn link_in_the_dialog() {
    let page = open_backlog("obsidian-dialog-link");
    let dialog = page.get_by_test_id("new-backlog-task-dialog");
    let link = page.get_by_test_id("backlog-task-external-link");
    let open_editor = |item: Value| {
        page.evaluate_with(
            "(item) => window.__zustandStores.backlog.getState().setEditingItem(item)",
            item,
        );
        expect(&dialog).to_be_visible();
    };

    open_editor(note_item());
    expect(&link).to_have_accessible_name("Open file");
    link.click();
    poll(|| opened_files(&page)).to_be(json!([NOTE_FILE]));
    assert_eq!(opened_pages(&page), json!([]));

    // Nothing was changed, so Escape closes the dialog without a question.
    page.press("Escape");
    expect(&dialog).to_have_count(0);

    open_editor(linear_item());
    expect(&link).to_have_accessible_name("Open in Linear");
    link.click();
    poll(|| opened_pages(&page)).to_be(json!([LINEAR_PAGE]));
}
