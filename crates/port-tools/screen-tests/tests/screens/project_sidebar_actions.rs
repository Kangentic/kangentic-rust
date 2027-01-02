//! What a project in the sidebar can be asked for: its menu, a new name, to be deleted, to be moved, and to be found again when its folder
//! is gone. Which project opens after the open one went away, and that each delete is answered once, belong to it.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, settle_frames};
use crate::board::toast_count_right_now;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::screens::project_groups::press_while_composing;

pub const FILE: File = File::free(&[
    (
        "Project Sidebar Actions > active project row is a lit tile with no accent strip and no inline action buttons",
        look_of_the_open_one,
    ),
    (
        "Project Sidebar Actions > context menu shows core actions without groups",
        menu_without_groups,
    ),
    (
        "Project Sidebar Actions > inline rename saves on Enter",
        rename_saves,
    ),
    (
        "Project Sidebar Actions > inline rename cancels on Escape",
        rename_cancels,
    ),
    (
        "Project Sidebar Actions > the rename field keeps the keys of an input method and a drag inside it",
        rename_keeps_its_keys,
    ),
    (
        "Project Sidebar Actions > Edit columns opens the column manager of that project, which opens first",
        edit_columns,
    ),
    (
        "Project Sidebar Actions > Move down and Move up take a project one row along, and stop at the ends",
        one_row_along,
    ),
    (
        "Project Sidebar Actions > Enter and Space open the project of a row, and on its button only the menu",
        keys_on_a_row,
    ),
    (
        "Project Sidebar Actions > context menu Delete opens confirmation dialog",
        delete_asks_first,
    ),
    (
        "Project Sidebar Actions > a delete answers in one toast, which names the folder when it stayed on disk",
        delete_answers,
    ),
    (
        "Project Sidebar Actions > deleting the open project opens the most recently opened project left, and only that one",
        next_after_a_delete,
    ),
    (
        "Project Sidebar Actions > the open project removed by main: the next project opens in its place",
        next_after_the_core_removed_one,
    ),
    (
        "Project Sidebar Actions > overflow button on the active row opens the same context menu as right-click",
        menu_by_the_button,
    ),
    (
        "Project Relocation > settings General tab Move confirms and updates the project path",
        moves,
    ),
    (
        "Project Relocation > missing-path push shows the Project Folder Not Found dialog",
        folder_is_gone,
    ),
    (
        "Project Relocation > missing-path push shows its dialog with the sidebar folded too",
        folder_is_gone_with_a_folded_sidebar,
    ),
    (
        "Project Relocation > Locate Folder toasts success only when the guarded re-open actually lands",
        located,
    ),
    (
        "Project Relocation > Locate Folder does not toast success when the guarded re-open fails",
        located_and_does_not_open,
    ),
]);

#[track_caller]
fn open() -> Page {
    let page = launch_page();
    create_project(&page, "TestProject");
    page
}

fn sidebar(page: &Page) -> Locator {
    page.locator(".bg-surface-raised").first()
}

/// The name of a project where the sidebar has it.
fn name(page: &Page, project: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid^="project-name-"]:text("{project}")"#
    ))
}

/// The row around that name.
fn row(page: &Page, project: &str) -> Locator {
    page.locator(r#"[role="button"]"#)
        .having(&name(page, project))
        .first()
}

fn test_row(page: &Page) -> Locator {
    sidebar(page)
        .locator(r#"[role="button"]:has-text("TestProject")"#)
        .first()
}

fn menu(page: &Page) -> Locator {
    page.locator(".fixed.bg-surface-raised")
}

#[track_caller]
fn open_menu(page: &Page, project: &str) {
    name(page, project).first().right_click();
}

#[track_caller]
fn choose(page: &Page, project: &str, action: &str) {
    open_menu(page, project);
    menu(page).locator(&format!("text={action}")).click();
}

#[track_caller]
fn expect_core_actions(page: &Page) {
    expect(&menu(page)).to_be_visible();
    for action in ["Rename", "Open in Explorer", "Project settings", "Delete"] {
        expect(&menu(page).locator(&format!("text={action}"))).to_be_visible();
    }
}

fn heading(page: &Page, words: &str) -> Locator {
    page.get_by_role(&Role::named("heading", words))
}

#[track_caller]
fn press(page: &Page, button: &str) {
    page.get_by_role(&Role::exactly("button", button)).click();
}

fn toast(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("toast").having_text(words)
}

fn toast_body(toast: &Locator) -> Locator {
    toast.get_by_test_id("toast-body")
}

fn look_of_the_open_one() {
    let page = open();
    let row = test_row(&page);
    expect(&row).to_have_attribute("data-active", "true");
    expect(&row).to_have_class(pattern("bg-surface-hover", ""));
    expect(&row)
        .not()
        .to_have_class(pattern("border-accent", ""));
    // All that a row can be asked for is in its menu.
    for label in [
        "Open in file explorer",
        "Project settings",
        "Delete project",
    ] {
        let button = sidebar(&page).locator(&format!(r#"button[aria-label="{label}"]"#));
        expect(&button).to_have_count(0);
    }
    // The button of the menu is there without the mouse over the row.
    let button = row.locator(r#"[data-testid^="project-menu-"]"#);
    expect(&button).to_have_class(pattern("opacity-100", ""));
    expect(&button)
        .not()
        .to_have_class(pattern("opacity-0", ""));
}

fn menu_without_groups() {
    let page = open();
    open_menu(&page, "TestProject");
    expect_core_actions(&page);
    expect(&menu(&page).locator("text=Move to group")).to_be_hidden();
}

/// The field in place of the name, which Rename in the menu opens.
#[track_caller]
fn rename_field(page: &Page) -> Locator {
    choose(page, "TestProject", "Rename");
    sidebar(page).locator("input.border-accent")
}

fn rename_saves() {
    let page = open();
    let field = rename_field(&page);
    expect(&menu(&page)).to_be_hidden();
    expect(&field).to_be_visible();
    expect(&field).to_have_value("TestProject");
    field.fill("RenamedProject");
    field.press("Enter");
    expect(&field).to_be_hidden();
    let renamed =
        sidebar(&page).locator(r#"[data-testid^="project-name-"]:text("RenamedProject")"#);
    expect(&renamed).to_be_visible();
}

fn rename_cancels() {
    let page = open();
    let field = rename_field(&page);
    field.fill("ShouldNotSave");
    field.press("Escape");
    expect(&field).to_be_hidden();
    let kept = sidebar(&page).locator(r#"[data-testid^="project-name-"]:text("TestProject")"#);
    expect(&kept).to_be_visible();
}

fn rename_keeps_its_keys() {
    let page = open();
    let field = rename_field(&page);
    field.fill("HalfWritten");
    for key in ["Enter", "Escape"] {
        press_while_composing(&field, key);
        settle_frames(&page, 2);
        expect(&field).to_have_value("HalfWritten");
    }

    // The mouse marks text here. The row does not come along.
    let (x, y) = field.bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x, y + 30.0, 4);
    settle_frames(&page, 2);
    expect(&page.get_by_test_id("sidebar-drag-ghost")).to_have_count(0);
    expect(&field).to_be_visible();
    page.mouse_up();

    field.press("Enter");
    expect(&name(&page, "HalfWritten")).to_be_visible();
}

fn edit_columns() {
    let page = open();
    create_project(&page, "OpenProject");
    expect(&row(&page, "OpenProject")).to_have_attribute("data-active", "true");
    let manager = page.get_by_test_id("board-manager-dialog");
    choose(&page, "TestProject", "Edit columns");
    expect(&manager).to_be_visible();
    expect(&row(&page, "TestProject")).to_have_attribute("data-active", "true");
    page.press("Escape");
    expect(&manager).to_have_count(0);

    // For the open project it is there at once.
    choose(&page, "TestProject", "Edit columns");
    expect(&manager).to_be_visible();
}

fn one_row_along() {
    let page = open();
    create_project(&page, "SecondProject");
    let names = page.locator(r#"[data-testid^="project-name-"]"#);
    let order = || names.all_text_contents();
    let before = order();
    assert_eq!(before.len(), 2, "{before:?}");
    let (upper, lower) = (before[0].as_str(), before[1].as_str());

    choose(&page, upper, "Move down");
    poll(order).to_be([lower, upper]);
    open_menu(&page, upper);
    let entry = |words: &str| menu(&page).locator(&format!(r#"button:has-text("{words}")"#));
    expect(&entry("Move down")).to_be_disabled();
    entry("Move up").click();
    poll(order).to_be([upper, lower]);
    open_menu(&page, upper);
    expect(&entry("Move up")).to_be_disabled();
}

fn keys_on_a_row() {
    let page = open();
    create_project(&page, "OtherProject");
    let (first, other) = (row(&page, "TestProject"), row(&page, "OtherProject"));
    expect(&other).to_have_attribute("data-active", "true");
    first.press("Enter");
    expect(&first).to_have_attribute("data-active", "true");
    other.press("Space");
    expect(&other).to_have_attribute("data-active", "true");

    first
        .locator(r#"[data-testid^="project-menu-"]"#)
        .press("Enter");
    expect_core_actions(&page);
    expect(&first).to_have_attribute("data-active", "false");
}

fn delete_asks_first() {
    let page = open();
    choose(&page, "TestProject", "Delete");
    expect(&heading(&page, "Delete Project")).to_be_visible();
    page.locator(r#"button:has-text("Cancel")"#).click();
    expect(&name(&page, "TestProject").first()).to_be_visible();
}

/// Deletes a project. The question and the row go at once, whatever the core still does.
#[track_caller]
fn delete(page: &Page, project: &str) {
    choose(page, project, "Delete");
    let question = heading(page, "Delete Project");
    expect(&question).to_be_visible();
    press(page, "Delete");
    expect(&question).to_be_hidden();
    expect(&name(page, project)).to_have_count(0);
}

fn delete_answers() {
    let page = open();
    let toasts = page.get_by_test_id("toast");

    // A program holds the folder of the first one, and the core takes its time.
    create_project(&page, "HeldProject");
    page.evaluate(
        "() => {
          window.__mockProjectDeleteDeferred = true;
          window.__mockProjectFolderLeft = { path: '/mock/projects/HeldProject/.kangentic', reported: true };
        }",
    );
    delete(&page, "HeldProject");
    assert_eq!(toast_count_right_now(&page, ""), 0);
    page.evaluate("() => { window.__mockProjectDeleteResolve(); }");
    expect(&toasts).to_have_count(1);
    expect(&toasts.get_by_test_id("toast-title")).to_have_text("Couldn't delete project folder");
    expect(&toast_body(&toasts))
        .to_have_text("/mock/projects/HeldProject/.kangentic is still on disk.");
    expect(&toasts.get_by_test_id("toast-reported")).to_be_visible();
    // Half a minute can lie between the click and this, so it waits for the person.
    assert_eq!(toasts.get_by_test_id("toast-countdown").count(), 0);

    toast_body(&toasts).click();
    poll(|| page.evaluate("() => window.__mockShowItemInFolderCalls ?? []"))
        .to_be(json!(["/mock/projects/HeldProject/.kangentic"]));
    expect(&toasts).that_stays().to_have_count(0);

    // One entry kept the folder, so the toast names it, and a click shows it.
    create_project(&page, "DeniedProject");
    page.evaluate(
        "() => {
          const path = '/mock/projects/DeniedProject/.kangentic';
          window.__mockShowItemInFolderCalls = [];
          window.__mockProjectFolderLeft = {
            path, blockedPath: path + '/worktrees/42/cache', reported: true,
          };
        }",
    );
    delete(&page, "DeniedProject");
    expect(&toasts.get_by_test_id("toast-title")).to_have_text("Couldn't delete project folder");
    expect(&toast_body(&toasts)).to_have_text("cache inside it can't be deleted.");
    toast_body(&toasts).click();
    poll(|| page.evaluate("() => window.__mockShowItemInFolderCalls")).to_be(json!([
        "/mock/projects/DeniedProject/.kangentic/worktrees/42/cache"
    ]));
    expect(&toasts).that_stays().to_have_count(0);

    // The worktree of a finished task stayed, and nobody asked for it: the core says so by itself. On Windows too the
    // name of the entry stands alone.
    page.evaluate(
        r"() => {
          const path = 'C:\\Users\\dev\\project\\.kangentic\\removed-worktrees\\42';
          window.__mockShowItemInFolderCalls = [];
          window.__mockFireWorktreeFolderLeft({
            path, blockedPath: path + '\\out\\locked', reported: true,
          });
        }",
    );
    expect(&toasts.get_by_test_id("toast-title")).to_have_text("Couldn't delete worktree folder");
    expect(&toast_body(&toasts)).to_have_text("locked inside it can't be deleted.");
    toast_body(&toasts).click();
    poll(|| page.evaluate("() => window.__mockShowItemInFolderCalls")).to_be(json!([
        r"C:\Users\dev\project\.kangentic\removed-worktrees\42\out\locked"
    ]));
    expect(&toasts).that_stays().to_have_count(0);

    // A delete that fails brings its project back.
    create_project(&page, "LockedProject");
    page.evaluate("() => { window.__mockProjectDeleteThrow = 'database is locked'; }");
    choose(&page, "LockedProject", "Delete");
    press(&page, "Delete");
    let failed = toast(&page, "Couldn't delete project");
    expect(&toast_body(&failed)).to_have_text("Database is locked.");
    expect(&name(&page, "LockedProject").first()).to_be_visible();

    // And one that leaves nothing behind gets the usual word alone.
    delete(&page, "LockedProject");
    expect(&toast(&page, "Project deleted")).to_be_visible();
    assert_eq!(toast_count_right_now(&page, "still on disk"), 0);
}

fn next_after_a_delete() {
    let page = open();
    create_project(&page, "RecentProject");
    create_project(&page, "OpenProject");
    expect(&row(&page, "OpenProject")).to_have_attribute("data-active", "true");

    // The oldest project goes to the top, so that the first of the list is not the one that was open last.
    let recent = page.evaluate(
        "async () => {
          const { projects } = window.electronAPI;
          const all = await projects.list();
          const idOf = (name) => {
            const found = all.find((project) => project.name === name);
            if (!found) throw new Error(`${name} is not in the list`);
            return found.id;
          };
          await projects.reorder([idOf('TestProject'), idOf('RecentProject'), idOf('OpenProject')]);
          window.__mockFireProjectListChanged();
          return idOf('RecentProject');
        }",
    );
    let rows = page.locator(r#"[role="button"][data-active]"#);
    expect(&rows.first()).to_contain_text("TestProject");

    page.evaluate("() => { window.electronAPI.projects.__openCalls.length = 0; }");
    row(&page, "OpenProject").right_click();
    menu(&page).locator("text=Delete").click();
    expect(&heading(&page, "Delete Project")).to_be_visible();
    press(&page, "Delete");

    expect(&row(&page, "OpenProject")).to_have_count(0);
    expect(&row(&page, "RecentProject")).to_have_attribute("data-active", "true");
    // It is the last step of a delete, so a second project would have been opened by now.
    expect(&toast(&page, "Project deleted")).to_be_visible();
    let opened = page.evaluate("() => window.electronAPI.projects.__openCalls");
    assert_eq!(opened, json!([recent]));
}

fn next_after_the_core_removed_one() {
    let page = open();
    create_project(&page, "RemovedProject");
    expect(&row(&page, "RemovedProject")).to_have_attribute("data-active", "true");

    // As when the data of a host is cleared: first the project goes, and then the page hears of it.
    page.evaluate(
        "async () => {
          const { projects } = window.electronAPI;
          const removed = (await projects.list()).find((project) => project.name === 'RemovedProject');
          if (!removed) throw new Error('RemovedProject is not in the list');
          await projects.delete(removed.id);
          window.__mockFireProjectListChanged();
        }",
    );
    expect(&row(&page, "RemovedProject")).to_have_count(0);
    expect(&row(&page, "TestProject")).to_have_attribute("data-active", "true");
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
}

fn menu_by_the_button() {
    let page = open();
    test_row(&page)
        .locator(r#"[data-testid^="project-menu-"]"#)
        .click();
    expect_core_actions(&page);
}

fn moves() {
    let page = open();
    // The dialog gives the folder to move into, and the project keeps the name of its own.
    set_folder(&page, "/mock/new-location");
    choose(&page, "TestProject", "Project settings");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_visible(3_000);
    press(&page, "General");
    expect(&page.get_by_test_id("project-location-path"))
        .to_have_text("/mock/projects/TestProject");
    let move_button = page.get_by_test_id("project-location-move");
    expect(&move_button).to_be_visible();
    move_button.click();

    let question = heading(&page, "Move Project Folder");
    expect(&question).to_be_visible();
    expect(&page.locator("p").having_text("From:")).to_contain_text("/mock/projects/TestProject");
    expect(&page.locator("p").having_text("To:")).to_contain_text("/mock/new-location/TestProject");
    press(&page, "Move Folder");
    expect(&question).to_be_hidden();

    // The search looks at the paths too.
    let search = page.get_by_test_id("project-sidebar-search");
    search.fill("new-location");
    expect(&name(&page, "TestProject").first()).to_be_visible();
    search.fill("/mock/projects/");
    expect(&name(&page, "TestProject")).to_have_count(0);
}

/// What the folder dialog answers the next time.
#[track_caller]
fn set_folder(page: &Page, folder: &str) {
    page.evaluate_with("(folder) => { window.__mockFolderPath = folder; }", folder);
}

/// The core says that the folder of this project is gone.
#[track_caller]
fn lose_folder(page: &Page, project: &Value) {
    page.evaluate_with(
        "(id) => { window.__mockFireProjectPathMissing(id); }",
        project,
    );
}

#[track_caller]
fn lose_first_folder(page: &Page) {
    let first = page.evaluate("async () => (await window.electronAPI.projects.list())[0].id");
    lose_folder(page, &first);
}

fn locate_button(page: &Page) -> Locator {
    page.get_by_role(&Role::named("button", "Locate Folder..."))
}

fn folder_is_gone() {
    let page = open();
    lose_first_folder(&page);
    let question = heading(&page, "Project Folder Not Found");
    expect(&question).to_be_visible();
    expect(&page.get_by_test_id("project-path-missing-dialog")).to_be_visible();
    expect(&locate_button(&page)).to_be_visible();
    page.locator(r#"button:has-text("Cancel")"#).click();
    expect(&question).to_be_hidden();
}

fn folder_is_gone_with_a_folded_sidebar() {
    let page = open();
    page.get_by_test_id("sidebar-collapse-button").click();
    expect(&page.get_by_test_id("sidebar-area")).to_have_attribute("data-open", "false");
    lose_first_folder(&page);
    expect(&page.get_by_test_id("project-path-missing-dialog")).to_be_visible();
    expect(&locate_button(&page)).to_be_visible();
}

/// The folder of `TestProject` is gone and gets found again, while `current` is open. Only for a project that is not open does the
/// dialog open it itself. `before` runs in the page when `current` is there.
#[track_caller]
fn locate_while_open(page: &Page, current: &str, before: &str, folder: &str) {
    let project: Option<String> = page.read(
        "async () => (await window.electronAPI.projects.list())
          .find((project) => project.name === 'TestProject')?.id ?? null",
        (),
    );
    let project = present(project, "TestProject");
    create_project(page, current);
    page.evaluate(before);
    lose_folder(page, &json!(project));
    expect(&heading(page, "Project Folder Not Found")).to_be_visible();
    set_folder(page, folder);
    locate_button(page).click();
}

fn located() {
    let page = open();
    locate_while_open(
        &page,
        "relocate-guard-landed-current",
        "() => {}",
        "/mock/relocate-guard-landed",
    );
    let relocated = toast(&page, "Project relocated");
    expect(&relocated).to_be_visible();
    expect(&toast_body(&relocated))
        .to_have_text("\"TestProject\" now points at /mock/relocate-guard-landed.");
}

fn located_and_does_not_open() {
    let page = open();
    locate_while_open(
        &page,
        "relocate-guard-failed-current",
        "() => {
          window.electronAPI.projects.open = async () => { throw new Error('Simulated reopen failure'); };
        }",
        "/mock/relocate-guard-failed",
    );
    // It was tried, and the page says why it failed.
    let failed = toast(&page, "Couldn't open project");
    expect(&failed).to_be_visible();
    expect(&toast_body(&failed)).to_have_text("Simulated reopen failure.");
    assert_eq!(toast_count_right_now(&page, "Project relocated"), 0);
    assert_eq!(toast_count_right_now(&page, "now points at"), 0);
}
