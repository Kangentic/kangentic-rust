//! Without these a rename or delete can hit another project than the one clicked, a cancelled folder dialog can add a project, and a
//! backlog search result can open the backlog and show nothing.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "rename and delete from a project menu hit that row and leave an open task window open",
        rename_and_delete,
    ),
    (
        "a project menu asked for at the window edge stays inside the window",
        menu_at_the_edge,
    ),
    (
        "a cancelled folder dialog adds no project, and the next pick adds one",
        cancelled_folder,
    ),
    (
        "a backlog hit of the search drops the search text, scrolls to the row and opens it",
        backlog_hit,
    ),
    (
        "a backlog hit that is gone opens the backlog and no dialog",
        backlog_hit_that_is_gone,
    ),
    (
        "a right click in the rename field opens the project menu, as 0.74.0 does",
        menu_in_the_field,
    ),
    (
        "a project deleted while its menu is open takes no other project with it",
        deleted_meanwhile,
    ),
    (
        "two clicks on Add project while the folder dialog is open ask for two dialogs, as 0.74.0 does",
        two_dialogs,
    ),
]);

/// Three projects, one task, and more items in the backlog than fit on the screen.
#[track_caller]
fn open() -> Page {
    open_in(900)
}

#[track_caller]
fn open_in(height: u32) -> Page {
    let how = Open {
        size: Some((1600, height)),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/board_gaps_projects.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
    page
}

fn row(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("project-row-proj-{name}"))
}

/// The menu of a project is the box that holds Project Settings.
fn menu(page: &Page) -> Locator {
    page.locator("[data-dismissable-layer]")
        .having_text("Project Settings")
}

fn add_project(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-new-project-button")
}

#[track_caller]
fn open_menu(page: &Page, name: &str) {
    row(page, name).right_click();
}

#[track_caller]
fn choose(page: &Page, name: &'static str) {
    menu(page).get_by_role(&Role::named("button", name)).click();
}

/// Answers the question whether to delete.
#[track_caller]
fn confirm_delete(page: &Page) {
    page.get_by_test_id("sidebar-area")
        .get_by_role(&Role::exactly("button", "Delete"))
        .click();
}

#[track_caller]
fn expect_stored(page: &Page, names: &[&str]) {
    let stored = || {
        page.evaluate(
            "async () => (await window.electronAPI.projects.list()).map((project) => project.name).sort()",
        )
    };
    poll(stored).to_be(json!(names));
}

fn rename_and_delete() {
    let page = open();
    page.locator(r#"[data-task-id="task-open"]"#).click();
    let window = page.get_by_test_id("task-detail-dialog");
    expect(&window).to_be_visible();

    // The last row, while the first is the open project.
    open_menu(&page, "Gamma");
    choose(&page, "Rename");
    let input = row(&page, "Gamma").locator("input");
    expect(&input).to_have_value("Gamma");
    input.fill("Delta");
    input.press("Enter");
    expect_stored(&page, &["Alpha", "Beta", "Delta"]);
    expect(&window).to_be_visible();

    open_menu(&page, "Beta");
    choose(&page, "Delete");
    confirm_delete(&page);
    expect_stored(&page, &["Alpha", "Delta"]);
    expect(&row(&page, "Beta")).to_have_count(0);
    expect(&row(&page, "Alpha")).to_have_attribute("data-active", "true");
    expect(&window).to_be_visible();
}

fn menu_at_the_edge() {
    let page = open();
    row(&page, "Beta").evaluate(
        "(node) => {
          node.dispatchEvent(new MouseEvent('contextmenu', {
            bubbles: true, cancelable: true, button: 2,
            clientX: window.innerWidth - 4, clientY: window.innerHeight - 4,
          }));
        }",
    );
    expect(&menu(&page)).to_be_visible();
    let is_inside = || {
        menu(&page).evaluate(
            "(node) => {
              const box = node.getBoundingClientRect();
              return box.right <= window.innerWidth && box.bottom <= window.innerHeight;
            }",
        )
    };
    poll(is_inside).to_be(true);
}

fn cancelled_folder() {
    let page = open();
    page.evaluate("() => { window.__mockSelectFolderCancel = true; }");
    add_project(&page).click();
    poll(|| page.evaluate("() => window.__mockSelectFolderLastOptions !== undefined")).to_be(true);
    page.evaluate(
        "() => {
          window.__mockSelectFolderCancel = false;
          window.__mockFolderPath = '/mock/My Projects/Ünïcode folder';
        }",
    );
    // This one is surely later than anything the cancelled one did.
    add_project(&page).click();
    expect_stored(&page, &["Alpha", "Beta", "Gamma", "Ünïcode folder"]);
    let path = || {
        page.evaluate(
            "async () => (await window.electronAPI.projects.list())
              .find((project) => project.name === 'Ünïcode folder')?.path",
        )
    };
    poll(path).to_be("/mock/My Projects/Ünïcode folder");
}

/// Searches everywhere and opens the result with this title.
#[track_caller]
fn open_hit(page: &Page, title: &str) {
    page.press("Control+Shift+F");
    expect(&page.get_by_test_id("search-palette")).to_be_visible();
    page.get_by_test_id("search-palette-input").fill("Backlog");
    page.locator(r#"[data-result-kind="backlog"]"#)
        .having_text(title)
        .click();
    expect(&page.get_by_test_id("search-palette")).to_have_count(0);
}

fn backlog_hit() {
    let page = open_in(600);
    page.press("Control+Shift+B");
    // Drawn, and below what can be seen. 0.74.0 does not scroll to a row so far down that the table has not drawn it.
    let wanted = page.locator(r#"[data-row-id="backlog-18"]"#);
    expect(&wanted).not().to_be_in_viewport();
    let search = page.get_by_test_id("backlog-search");
    search.fill("row 2");
    expect(&wanted).to_have_count(0);
    open_hit(&page, "Backlog row 18");
    let dialog = page.get_by_test_id("new-backlog-task-dialog");
    expect(&dialog.get_by_test_id("backlog-task-title")).to_have_value("Backlog row 18");
    expect(&search).to_have_value("");
    expect(&wanted).to_be_in_viewport();
}

fn backlog_hit_that_is_gone() {
    let page = open();
    open_hit(&page, "Backlog removed row");
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    // This one is surely later than anything the gone one did.
    open_hit(&page, "Backlog row 18");
    expect(&page.get_by_test_id("new-backlog-task-dialog")).to_have_count(1);
    expect(&page.get_by_test_id("backlog-task-title")).to_have_value("Backlog row 18");
}

fn menu_in_the_field() {
    let page = open();
    open_menu(&page, "Gamma");
    choose(&page, "Rename");
    let input = row(&page, "Gamma").locator("input");
    expect(&input).to_be_focused();
    input.right_click();
    expect(&menu(&page)).to_be_visible();
}

fn deleted_meanwhile() {
    let page = open();
    open_menu(&page, "Beta");
    expect(&menu(&page)).to_be_visible();
    page.evaluate(
        "async () => {
          await window.electronAPI.projects.delete('proj-Beta');
          window.__mockFireProjectListChanged();
        }",
    );
    expect(&row(&page, "Beta")).to_have_count(0);
    // 0.74.0 leaves the menu of the gone project open, and its Delete still asks and answers.
    expect(&menu(&page)).to_be_visible();
    choose(&page, "Delete");
    confirm_delete(&page);
    // The notice comes once this second delete has answered.
    expect(&page.get_by_test_id("toast").having_text("Project deleted")).to_be_visible();
    expect_stored(&page, &["Alpha", "Gamma"]);
    expect(&row(&page, "Alpha")).to_be_visible();
    expect(&row(&page, "Gamma")).to_be_visible();
}

fn two_dialogs() {
    let page = open();
    page.evaluate(
        "() => {
          window.__dialogs = 0;
          window.electronAPI.dialog.selectFolder = () => {
            window.__dialogs += 1;
            return new Promise(() => {});
          };
        }",
    );
    add_project(&page).click();
    add_project(&page).click();
    let count = || -> Value { page.evaluate("() => window.__dialogs") };
    poll(count).to_be(2);
}
