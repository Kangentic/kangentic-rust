//! The saved sources of Import Tasks: the menu of a row, the Label that a link fills in, and a source that is a script, with a Name of
//! its own and items that have no date and no state.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::values::matches;

pub const FILE: File = File::free(&[
    (
        "A saved source row > its menu edits the Label and removes the source, and never opens it or closes the popover",
        menu_of_a_row,
    ),
    (
        "A link source form > fills the Label from the link until it is typed in, and a cleared Label is not sent",
        label_of_a_link,
    ),
    (
        "A link source form > Escape steps back from the form to the source types",
        escape_from_the_form,
    ),
    (
        "The Script source > asks for a Name first, starts its Label blank, and saves the command with both",
        new_script,
    ),
    (
        "The Script source > Edit source renames it and keeps the command read-only",
        renames_a_script,
    ),
    (
        "The Script source > its Import dialog has no Open/Closed toggle, shows the item's own labels, and no date it was not given",
        items_of_a_script,
    ),
    (
        "The Script source > Edit source refuses a cleared Name and sends nothing",
        no_name_no_save,
    ),
    (
        "The Script source > its Import dialog lists dated items newest first, then the undated one",
        newest_first,
    ),
    (
        "The Script source > with nothing cached, it says nothing was found only once the sync has answered",
        nothing_found,
    ),
    (
        "The Script source > Add Source no longer offers a Repository folder",
        no_repository_folder,
    ),
]);

/// When each saved source was made.
pub const SAVED_AT: &str = "2026-12-15T09:00:00.000Z";
const GITHUB_URL: &str = "https://github.com/example-org/example-repo";
const COMMAND: &str = "node scripts/list-changes.js";

/// The app with a new project of this name.
#[track_caller]
pub fn launch_project(name: &str) -> Page {
    let page = launch_page();
    create_project(&page, name);
    page
}

/// Sets variables of the page that the mock reads each time it is asked.
#[track_caller]
pub fn put(page: &Page, values: &Value) {
    page.evaluate_with("(values) => { Object.assign(window, values); }", values);
}

/// A variable in which the mock keeps what it was sent. A field that is `undefined` is left out.
#[track_caller]
pub fn read(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "(name) => JSON.parse(JSON.stringify(window[name] ?? null))",
        name,
    )
}

/// Goes to the backlog and opens the list of saved sources. An empty backlog has the button too, below the one of the toolbar.
#[track_caller]
pub fn show_sources(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("import-sources-btn").first().click();
}

/// The same, and looks that the list is there.
#[track_caller]
pub fn open_popover(page: &Page) {
    show_sources(page);
    expect(&popover(page)).to_be_visible();
}

pub fn popover(page: &Page) -> Locator {
    page.get_by_test_id("import-popover")
}

/// The dialog with the items of a source.
pub fn import_dialog(page: &Page) -> Locator {
    page.get_by_test_id("import-dialog")
}

fn github_source() -> Value {
    json!({
        "id": "github-src",
        "source": "github_issues",
        "label": "example-org/example-repo",
        "repository": "example-org/example-repo",
        "url": GITHUB_URL,
        "createdAt": SAVED_AT,
    })
}

fn script_source() -> Value {
    json!({
        "id": "script-src",
        "source": "script",
        "label": "OpenSpec changes",
        "repository": COMMAND,
        "url": COMMAND,
        "createdAt": SAVED_AT,
        "taskLabel": "openspec",
    })
}

/// The list of saved sources, with these in it.
#[track_caller]
fn open_with(name: &str, sources: &[Value]) -> Page {
    let page = launch_project(name);
    put(&page, &json!({ "__mockImportSourcesPreset": sources }));
    open_popover(&page);
    page
}

fn menu_of_a_row() {
    let page = open_with("import-source-menu", &[github_source()]);
    let row = page.get_by_test_id("import-source-github-src");
    let menu_button = page.get_by_test_id("import-source-menu-btn-github-src");
    let menu = page.get_by_test_id("import-source-menu");
    let edit = page.get_by_test_id("edit-source-github-src");
    let label = page.get_by_test_id("import-source-label-input");
    let updates = || read(&page, "__mockImportSourcesUpdateCalls");

    // Escape closes only the menu.
    expect(&menu_button).to_be_visible();
    menu_button.click();
    expect(&menu).to_be_visible();
    // Only a provider that can connect again has Reconnect, such as GitLab.
    expect(&menu.locator("button")).to_have_texts(&["Edit source", "Remove"]);
    page.press("Escape");
    expect(&menu).to_have_count(0);
    expect(&popover(&page)).to_be_visible();
    expect(&import_dialog(&page)).to_have_count(0);

    // The link cannot be changed, and the Label can.
    menu_button.click();
    edit.click();
    expect(&popover(&page)).to_be_visible();
    expect(&import_dialog(&page)).to_have_count(0);
    expect(&page.get_by_test_id("import-source-url-readonly")).to_have_text(GITHUB_URL);
    expect(&page.get_by_test_id("import-source-url-input")).to_have_count(0);
    expect(&label).to_have_value("");
    label.fill("web");
    page.get_by_test_id("import-source-save-btn").click();
    expect(&row).to_be_visible();
    assert_eq!(
        updates(),
        json!([{ "id": "github-src", "taskLabel": "web" }])
    );

    // Back saves nothing.
    menu_button.click();
    edit.click();
    expect(&label).to_have_value("web");
    page.get_by_test_id("import-submenu-back-btn").click();
    expect(&row).to_be_visible();
    assert_eq!(updates().as_array().map(Vec::len), Some(1));

    menu_button.click();
    page.get_by_test_id("remove-source-github-src").click();
    expect(&row).to_have_count(0);
    expect(&popover(&page)).to_be_visible();
    expect(&import_dialog(&page)).to_have_count(0);
    assert_eq!(
        read(&page, "__mockImportSourcesRemoved"),
        json!(["github-src"])
    );
}

/// The form for the link of a repository of GitHub.
#[track_caller]
fn open_github_form(name: &str) -> Page {
    let page = launch_project(name);
    open_popover(&page);
    page.get_by_test_id("add-import-source-btn").click();
    page.get_by_test_id("import-provider-github").click();
    page.get_by_test_id("import-source-type-github_issues")
        .click();
    page
}

fn label_of_a_link() {
    let page = open_github_form("import-link-label");
    let link = page.get_by_test_id("import-source-url-input");
    let label = page.get_by_test_id("import-source-label-input");
    expect(&page.get_by_test_id("import-source-field-info"))
        .to_have_accessible_description("Paste the full URL to your GitHub repository");

    link.fill("https://github.com/acme/web.git");
    expect(&label).to_have_value("web");
    label.fill("frontend");
    link.fill("https://github.com/acme/api");
    expect(&label).to_have_value("frontend");

    label.fill("");
    page.get_by_test_id("import-source-connect-btn").click();
    expect(&import_dialog(&page)).to_be_visible();
    assert_eq!(
        read(&page, "__mockImportSourcesAddCalls"),
        json!([{ "source": "github_issues", "url": "https://github.com/acme/api" }])
    );
}

fn escape_from_the_form() {
    let page = open_github_form("import-link-escape");
    expect(&page.get_by_test_id("import-source-form")).to_be_visible();
    page.press("Escape");
    expect(&page.get_by_test_id("import-source-type-github_issues")).to_be_visible();
    expect(&popover(&page)).to_be_visible();
}

fn new_script() {
    let page = launch_project("import-script");
    open_popover(&page);
    page.get_by_test_id("add-import-source-btn").click();
    page.get_by_test_id("import-provider-script").click();
    let name = page.get_by_test_id("import-source-name-input");
    let script = page.get_by_test_id("import-source-url-input");
    let label = page.get_by_test_id("import-source-label-input");
    let connect = page.get_by_test_id("import-source-connect-btn");

    expect(&name).to_be_focused();
    assert!(name.bounding_box().y < script.bounding_box().y);
    expect(&script).to_have_js_property("tagName", "TEXTAREA");

    // A link fills in the Label, and a command does not.
    script.fill(COMMAND);
    expect(&label).to_have_value("");

    expect(&connect).to_be_disabled();
    name.fill("   ");
    expect(&connect).to_be_disabled();
    name.fill("OpenSpec changes");
    expect(&connect).to_be_enabled();

    label.fill("openspec");
    connect.click();
    expect(&import_dialog(&page)).to_be_visible();
    assert_eq!(
        read(&page, "__mockImportSourcesAddCalls"),
        json!([{
            "source": "script",
            "url": COMMAND,
            "taskLabel": "openspec",
            "name": "OpenSpec changes",
        }])
    );
}

/// The form of the saved script.
#[track_caller]
fn edit_script(name: &str) -> Page {
    let page = open_with(name, &[script_source()]);
    page.get_by_test_id("import-source-menu-btn-script-src")
        .click();
    page.get_by_test_id("edit-source-script-src").click();
    page
}

/// What is sent when only the Name of the saved script changes.
fn renamed() -> Value {
    json!([{ "id": "script-src", "taskLabel": "openspec", "name": "Changes" }])
}

fn renames_a_script() {
    let page = edit_script("import-script-edit");
    expect(&page.get_by_test_id("import-source-url-readonly")).to_have_text(COMMAND);
    let name = page.get_by_test_id("import-source-name-input");
    expect(&name).to_have_value("OpenSpec changes");
    name.fill("Changes");
    page.get_by_test_id("import-source-save-btn").click();

    expect(&page.get_by_test_id("import-source-script-src")).to_contain_text("Changes");
    assert_eq!(read(&page, "__mockImportSourcesUpdateCalls"), renamed());
}

/// What a script says of an item that it has. An item without a date has an empty text there.
fn script_item(id: &str, created_at: &str) -> Value {
    json!({
        "externalId": id,
        "externalSource": "script",
        "externalUrl": "",
        "title": format!("Item {id}"),
        "displayId": id,
        "body": "",
        "labels": [],
        "assignee": null,
        "state": "",
        "stateCategory": "open",
        "createdAt": created_at,
        "updatedAt": created_at,
        "alreadyImported": false,
        "attachmentCount": 0,
    })
}

fn items_of_a_script() {
    let page = open_with("import-script-dialog", &[script_source(), github_source()]);
    let mut item = script_item("add-login", "");
    item["title"] = json!("Add login");
    item["body"] = json!("Why: nobody can sign in.");
    item["labels"] = json!(["ui"]);
    item["updatedAt"] = json!("2025-01-01T00:00:00.000Z");
    put(&page, &json!({ "__mockImportReconcile": [item] }));
    let dialog = import_dialog(&page);
    let closed = dialog.get_by_role(&Role::exactly("button", "Closed"));

    page.get_by_test_id("import-source-github-src").click();
    expect(&closed).to_be_visible();
    page.press("Escape");
    expect(&dialog).to_have_count(0);

    // A script has no such toggle, because its items have no state.
    page.get_by_test_id("import-sources-btn").first().click();
    page.get_by_test_id("import-source-script-src").click();
    let row = page.get_by_test_id("import-issue-add-login");
    expect(&row).to_be_visible();
    expect(&closed).to_have_count(0);
    expect(&row).to_contain_text("openspec");
    expect(&row).to_contain_text("ui");
    expect(&row).not().to_contain_text("ago");

    row.click();
    page.get_by_test_id("import-execute-btn").click();
    let wanted = json!({
        "source": "script",
        "sourceId": "script-src",
        "taskLabel": "openspec",
    });
    poll(|| read(&page, "__lastImportExecuteInput")).until(|sent| matches(sent, &wanted));
}

fn no_name_no_save() {
    let page = edit_script("import-script-clear-name");
    let name = page.get_by_role(&Role::named("textbox", "Name"));
    let save = page.get_by_test_id("import-source-save-btn");
    expect(&name).to_have_value("OpenSpec changes");
    // Spaces are no name either. Enter in the field has to be refused as the button is.
    for no_name in ["", "   "] {
        name.fill(no_name);
        expect(&save).to_be_disabled();
        name.press("Enter");
        expect(&name).to_be_visible();
    }

    // Only this one arrives, which shows that the others sent nothing.
    name.fill("Changes");
    expect(&save).to_be_enabled();
    save.click();
    poll(|| read(&page, "__mockImportSourcesUpdateCalls")).to_be(renamed());
}

fn newest_first() {
    let page = open_with("import-script-sort", &[script_source()]);
    // In this order none of them is where it has to be.
    put(
        &page,
        &json!({ "__mockImportReconcile": [
            script_item("undated", ""),
            script_item("older", "2025-01-01T00:00:00.000Z"),
            script_item("newer", "2025-06-01T00:00:00.000Z"),
        ] }),
    );
    page.get_by_test_id("import-source-script-src").click();
    let rows = page.locator(r#"[data-testid^="import-issue-"]"#);
    expect(&rows).to_have_count(3);
    poll(|| rows.evaluate_all("(rows) => rows.map((row) => row.getAttribute('data-testid'))"))
        .to_be(json!([
            "import-issue-newer",
            "import-issue-older",
            "import-issue-undated",
        ]));
}

fn nothing_found() {
    let page = open_with("import-first-sync", &[script_source()]);
    page.evaluate(
        "() => {
          window.electronAPI.backlog.importReconcile = () => new Promise((resolve) => {
            window.__releaseSync = () => resolve({ issues: [], added: 0, updated: 0, removed: 0 });
          });
        }",
    );
    page.get_by_test_id("import-source-script-src").click();
    let nothing_found = page.get_by_text("No items found");
    poll(|| page.evaluate("() => typeof window.__releaseSync")).to_be("function");
    expect(&nothing_found).to_have_count(0);

    page.evaluate("() => { window.__releaseSync(); }");
    expect(&nothing_found).to_be_visible();
}

fn no_repository_folder() {
    let page = launch_project("import-no-repo-folder");
    open_popover(&page);
    page.get_by_test_id("add-import-source-btn").click();
    expect(&page.get_by_test_id("import-provider-script")).to_be_visible();
    expect(&page.get_by_test_id("import-provider-repo-folder")).to_have_count(0);
}
