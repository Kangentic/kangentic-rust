//! Groups of projects in the sidebar: how they are made, named, folded, moved and deleted, and which menu a right click opens where.
//! Dragging projects between them is in `dragging.rs`.
use crate::app::{create_project, launch_page, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Button, Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::steps::must;

mod dragging;

pub const FILE: File = File::free(&[
    (
        "Project Groups > right-clicking the list background offers the create actions",
        background_menu,
    ),
    (
        "Project Groups > background menu \"Add project\" reaches the add-project flow and closes the menu",
        background_add_project,
    ),
    (
        "Project Groups > right-clicking a project row does not open the background menu",
        menu_of_a_row,
    ),
    (
        "Project Groups > the group dialog creates nothing until it has a name, and Escape leaves",
        dialog_needs_a_name,
    ),
    (
        "Project Groups > the Enter of an input method makes no group, and Cancel leaves",
        dialog_and_input_method,
    ),
    (
        "Project Groups > the group dialog keeps its name when the core refuses, and says why",
        refused_group,
    ),
    (
        "Project Groups > collapse hides the group's projects",
        collapse,
    ),
    (
        "Project Groups > can rename a group via context menu",
        rename_by_the_menu,
    ),
    (
        "Project Groups > can rename a group via overflow button",
        rename_by_the_button,
    ),
    (
        "Project Groups > can delete a group and projects become ungrouped",
        delete,
    ),
    (
        "Project Groups > context menu removes project from group",
        remove_from_the_group,
    ),
    (
        "Sidebar Footer Actions > clicking Add project from the footer menu closes it",
        footer_add_project,
    ),
    (
        "Sidebar Footer Actions > Escape closes the footer caret menu",
        footer_escape,
    ),
    (
        "Sidebar Footer Actions > clicking outside the footer caret menu closes it",
        footer_click_outside,
    ),
    (
        "GroupContextMenu - move up/down > Move down reorders the group one position later",
        move_down,
    ),
    (
        "GroupContextMenu - move up/down > Move up reorders the group one position earlier",
        move_up,
    ),
    (
        "GroupContextMenu - move up/down > right-clicking a group header does not open the background menu",
        menu_of_a_group,
    ),
    (
        "GroupContextMenu - move up/down > clicking outside the open group context menu closes it",
        menu_click_outside,
    ),
    (
        "GroupContextMenu - move up/down > Escape closes the open group context menu",
        menu_escape,
    ),
    (
        "Drag and drop > a group dragged by its header takes its projects along and does not fold",
        dragging::a_whole_group,
    ),
    (
        "Drag and drop > a group dragged under a search keeps the groups the search hides",
        dragging::a_group_under_a_search,
    ),
    (
        "Drag and drop > with every project in a group, one dragged to the top of the list leaves its group",
        dragging::to_the_top_of_the_list,
    ),
    (
        "Drag and drop > a project from the group below lands last in the group above",
        dragging::up_into_a_group,
    ),
    (
        "Drag and drop > an ungrouped project lands last in the last group",
        dragging::into_the_last_group,
    ),
    (
        "Drag and drop > from the slot down onto a collapsed header, the project joins that group at the top",
        dragging::onto_a_folded_group,
    ),
    (
        "Drag and drop > Escape during a cross-group drag closes the slot and writes nothing",
        dragging::escape,
    ),
    (
        "Drag and drop > releasing a drag over its own row writes nothing",
        dragging::back_onto_itself,
    ),
    (
        "Drag and drop > a grouped project dropped on an ungrouped row leaves its group",
        dragging::out_of_a_group,
    ),
    (
        "Drag and drop > a drag under a search lands beside the visible row and keeps the hidden ones in place",
        dragging::under_a_search,
    ),
    (
        "Drag and drop > within a group, the top project still moves to the bottom",
        dragging::within_a_group,
    ),
]);

#[track_caller]
fn open() -> Page {
    let page = launch_page();
    create_project(&page, "Alpha");
    create_project(&page, "Beta");
    page
}

/// Asks for a new group in the menu of the footer. While that menu goes away it looks like any other, so this waits until it is gone.
#[track_caller]
fn click_new_group(page: &Page) {
    page.get_by_test_id("sidebar-footer-more-button").click();
    page.get_by_test_id("sidebar-new-group-button").click();
    footer_menu(page).wait_detached(5_000);
}

/// The dialog that asks for the name of a new group.
fn name_dialog(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-name-dialog")
}

fn group_name(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-name-input")
}

/// Presses a key while an input method still writes a word.
#[track_caller]
pub fn press_while_composing(field: &Locator, key: &str) {
    field.evaluate_with(
        "(field, key) => {
          field.dispatchEvent(new KeyboardEvent('keydown', { key, isComposing: true, bubbles: true, cancelable: true }));
        }",
        key,
    );
}

#[track_caller]
fn create_group(page: &Page, name: &str) {
    click_new_group(page);
    let field = group_name(page);
    expect(&field).to_be_focused();
    field.fill(name);
    field.press("Enter");
    expect(&name_dialog(page)).to_have_count(0);
}

/// Moves a project into a group by the list beside its menu.
#[track_caller]
fn move_to_group(page: &Page, name: &str, group: &str) {
    project(page, name).right_click();
    let menu = page.get_by_test_id("project-context-menu");
    menu.locator("text=Move to group").hover();
    page.get_by_test_id("project-move-to-group-list")
        .locator(&format!("text={group}"))
        .click();
    expect(&menu).to_have_count(0);
}

fn footer_menu(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-footer-menu")
}

/// The menu of a project or of a group.
fn menu(page: &Page) -> Locator {
    page.locator(".fixed.bg-surface-raised")
}

fn background_menu_of(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-background-menu")
}

/// The headers of all groups.
fn groups(page: &Page) -> Locator {
    page.locator(r#"[data-testid^="project-group-"]"#)
}

/// The name of a project where the sidebar has it.
fn project(page: &Page, name: &str) -> Locator {
    page.locator(".bg-surface-raised")
        .first()
        .locator(&format!(r#"[data-testid^="project-name-"]:text("{name}")"#))
}

fn first_text(page: &Page, text: &str) -> Locator {
    page.locator(&format!("text={text}")).first()
}

/// Right clicks the empty space below the projects, which is part of the list and not of the footer.
#[track_caller]
fn open_background_menu(page: &Page) -> Locator {
    let list = page.get_by_test_id("sidebar-project-list").bounding_box();
    let (x, _) = list.middle();
    page.mouse_move(x, list.bottom() - 20.0);
    must("the mouse", page.engine().mouse_down(Button::Right));
    must("the mouse", page.engine().mouse_up(Button::Right));
    let menu = background_menu_of(page);
    expect(&menu).to_be_visible();
    menu
}

/// Adding a project now ends in a notice. A project that really opens would draw the sidebar anew, which can close a menu too.
#[track_caller]
fn let_no_folder_be_there(page: &Page) {
    page.evaluate("() => { window.__mockProbePathOverrides = { exists: false }; }");
}

fn background_menu() {
    let page = open();
    let menu = open_background_menu(&page);
    expect(&menu.get_by_test_id("sidebar-background-add-project")).to_be_visible();
    menu.get_by_test_id("sidebar-background-new-group").click();
    let field = group_name(&page);
    expect(&field).to_be_focused();
    field.fill("FromBackgroundMenu");
    field.press("Enter");
    expect(&first_text(&page, "FromBackgroundMenu")).to_be_visible();
}

fn background_add_project() {
    let page = open();
    let_no_folder_be_there(&page);
    open_background_menu(&page)
        .get_by_test_id("sidebar-background-add-project")
        .click();
    expect(&background_menu_of(&page)).to_have_count(0);
    // Only the notice shows that a project was asked for, and not just the menu closed.
    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't open that folder");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("It may have been moved or renamed.");
}

fn menu_of_a_row() {
    let page = open();
    page.locator(r#"[data-testid^="project-name-"]:text("Alpha")"#)
        .right_click();
    expect(&menu(&page).having_text("Open in Explorer")).to_be_visible();
    expect(&background_menu_of(&page)).to_have_count(0);
}

fn dialog_needs_a_name() {
    let page = open();
    click_new_group(&page);
    let confirm = page.get_by_test_id("sidebar-name-confirm");
    expect(&confirm).to_be_disabled();
    group_name(&page).fill("   ");
    expect(&confirm).to_be_disabled();
    page.press("Escape");
    expect(&name_dialog(&page)).to_have_count(0);
    expect(&groups(&page)).to_have_count(0);
}

/// Enter takes the word that an input method offers, and the group is not made with it.
fn dialog_and_input_method() {
    let page = open();
    click_new_group(&page);
    let field = group_name(&page);
    field.fill("Clients");
    press_while_composing(&field, "Enter");
    settle_frames(&page, 2);
    expect(&field).to_have_value("Clients");
    page.get_by_test_id("sidebar-name-cancel").click();
    expect(&name_dialog(&page)).to_have_count(0);
    expect(&groups(&page)).to_have_count(0);
}

fn refused_group() {
    let page = open();
    page.evaluate(
        "() => {
          const { projectGroups } = window.electronAPI;
          const { create } = projectGroups;
          projectGroups.create = async () => {
            projectGroups.create = create;
            throw new Error('database is locked');
          };
        }",
    );
    click_new_group(&page);
    let field = group_name(&page);
    field.fill("Clients");
    field.press("Enter");
    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't create group");
    expect(&toast.get_by_test_id("toast-body")).to_have_text("Database is locked.");
    expect(&field).to_have_value("Clients");
    expect(&groups(&page)).to_have_count(0);
    // The same name goes through once the core takes it.
    page.get_by_test_id("sidebar-name-confirm").click();
    expect(&name_dialog(&page)).to_have_count(0);
    expect(&groups(&page)).to_have_text("Clients");
}

fn collapse() {
    let page = open();
    expect(&page.get_by_test_id("sidebar-projects-count")).to_have_text("2");
    create_group(&page, "MyGroup");
    let (alpha, beta) = (project(&page, "Alpha"), project(&page, "Beta"));
    for name in ["Alpha", "Beta"] {
        move_to_group(&page, name, "MyGroup");
    }
    expect(&alpha).to_be_visible();
    expect(&beta).to_be_visible();

    // The name, because the header has buttons too.
    let name = groups(&page).locator("text=MyGroup");
    name.click();
    expect(&alpha).to_be_hidden();
    expect(&beta).to_be_hidden();
    // A folded group counts what goes on in it, and nothing does.
    expect(&groups(&page)).to_have_text("MyGroup");

    name.click();
    expect(&alpha).to_be_visible();
    expect(&beta).to_be_visible();
}

/// Chooses Rename in the open menu, and gives the only group this name.
#[track_caller]
fn rename_to(page: &Page, name: &str) {
    menu(page).locator("text=Rename").click();
    let field = groups(page).locator("input");
    field.fill(name);
    field.press("Enter");
    expect(&first_text(page, name)).to_be_visible();
}

fn rename_by_the_menu() {
    let page = open();
    create_group(&page, "OldName");
    expect(&first_text(&page, "OldName")).to_be_visible();
    groups(&page).right_click();
    rename_to(&page, "NewName");
}

fn rename_by_the_button() {
    let page = open();
    create_group(&page, "OverflowRename");
    groups(&page)
        .locator(r#"[data-testid^="group-menu-"]"#)
        .click();
    rename_to(&page, "RenamedViaOverflow");
}

fn delete() {
    let page = open();
    create_group(&page, "Temp");
    move_to_group(&page, "Alpha", "Temp");
    groups(&page).right_click();
    menu(&page).locator("text=Delete").click();
    let question = page.get_by_role(&Role::named("heading", "Delete Group"));
    expect(&question).to_be_visible();
    page.locator(r#"button:has-text("Delete")"#).last().click();
    expect(&groups(&page)).to_be_hidden();
    expect(&first_text(&page, "Alpha")).to_be_visible();
}

fn remove_from_the_group() {
    let page = open();
    create_group(&page, "Team");
    move_to_group(&page, "Alpha", "Team");
    first_text(&page, "Alpha").right_click();
    let menu = menu(&page);
    expect(&menu).to_be_visible();
    menu.locator("text=Remove from group").click();
    expect(&first_text(&page, "Alpha")).to_be_visible();
}

#[track_caller]
fn open_footer_menu(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-footer-more-button").click();
    let menu = footer_menu(page);
    expect(&menu).to_be_visible();
    menu
}

fn footer_add_project() {
    let page = open();
    let_no_folder_be_there(&page);
    let menu = open_footer_menu(&page);
    page.get_by_test_id("sidebar-new-project-button").click();
    menu.wait_detached(5_000);
}

fn footer_escape() {
    let page = open();
    let sidebar = page.locator(".bg-surface-raised").first().bounding_box();
    let menu = open_footer_menu(&page);
    // It must not hang over the board.
    let area = menu.bounding_box();
    assert!(
        area.right() <= sidebar.right() + 2.0,
        "{area:?} {sidebar:?}"
    );
    page.press("Escape");
    menu.wait_detached(5_000);
}

fn footer_click_outside() {
    let page = open();
    let menu = open_footer_menu(&page);
    page.mouse_click(900.0, 300.0);
    menu.wait_detached(5_000);
}

/// Waits until one group stands above another.
#[track_caller]
fn expect_order(page: &Page, upper: &str, lower: &str) {
    let is_right = || {
        let names = groups(page).all_text_contents();
        let place = |name: &str| names.iter().position(|text| text.contains(name));
        place(upper) < place(lower)
    };
    poll(is_right).to_be(true);
}

#[track_caller]
fn create_groups(page: &Page, names: [&str; 2]) {
    for name in names {
        create_group(page, name);
    }
}

fn move_down() {
    let page = open();
    create_groups(&page, ["First", "Second"]);
    groups(&page).first().right_click();
    menu(&page).locator("text=Move down").click();
    expect_order(&page, "Second", "First");
}

fn move_up() {
    let page = open();
    create_groups(&page, ["GroupA", "GroupB"]);
    groups(&page).last().right_click();
    menu(&page).locator("text=Move up").click();
    expect_order(&page, "GroupB", "GroupA");
}

fn menu_of_a_group() {
    let page = open();
    create_group(&page, "NoBackgroundLeak");
    groups(&page).right_click();
    let menu = menu(&page).having_text("Move up");
    expect(&menu).to_be_visible();
    expect(&background_menu_of(&page)).to_have_count(0);
    // The only group is the first and the last.
    expect(&menu.locator(r#"button:has-text("Move up")"#)).to_be_disabled();
    expect(&menu.locator(r#"button:has-text("Move down")"#)).to_be_disabled();
}

/// The menu of a new group with this name.
#[track_caller]
fn open_group_menu(page: &Page, name: &str) -> Locator {
    create_group(page, name);
    groups(page).right_click();
    let menu = menu(page);
    expect(&menu).to_be_visible();
    menu
}

fn menu_click_outside() {
    let page = open();
    let menu = open_group_menu(&page, "ClickOutside");
    page.mouse_click(900.0, 600.0);
    expect(&menu).to_be_hidden();
}

fn menu_escape() {
    let page = open();
    let menu = open_group_menu(&page, "EscapeGroup");
    page.press("Escape");
    expect(&menu).to_be_hidden();
}
