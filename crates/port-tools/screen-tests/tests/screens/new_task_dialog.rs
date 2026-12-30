//! The forms that make a task and change one: the choice of the branch, of worktree or project folder, and that a save runs once.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::board::{create_task, let_any_close_finish};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "BranchPicker > clicking chip opens dropdown with branch list",
        chip_opens_the_list,
    ),
    (
        "BranchPicker > selecting a branch closes dropdown and updates chip",
        select_a_branch,
    ),
    (
        "BranchPicker > Escape closes dropdown without closing parent dialog",
        escape_closes_the_list_alone,
    ),
    (
        "BranchPicker > chip dropdown keeps its fixed w-64 width and no inline width is applied",
        list_keeps_its_width,
    ),
    (
        "Worktree placement > offers Worktree and Project in the New Task dialog",
        offers_both_places,
    ),
    (
        "Worktree placement > choosing Project selects it and deselects Worktree",
        choose_project,
    ),
    (
        "Worktree placement > choosing Worktree again reselects it",
        choose_worktree_again,
    ),
    (
        "Worktree placement > arrow keys move the selection within the group",
        arrow_keys,
    ),
    (
        "Worktree placement > with Worktrees off in the project settings, the dialog offers no placement choice",
        worktrees_off,
    ),
    (
        "Worktree placement > choosing Project states the project folder and its checked-out branch",
        project_names_folder_and_branch,
    ),
    (
        "Worktree placement > created task receives use_worktree: 0 when Project is chosen",
        created_in_the_project,
    ),
    (
        "Worktree placement > created task has use_worktree: null when the placement is untouched",
        created_untouched,
    ),
    (
        "Worktree placement > created task keeps use_worktree: null when the selected option is clicked again",
        created_after_the_same_choice,
    ),
    (
        "Worktree placement > task detail edit mode placement reflects and flips worktree state",
        placement_in_the_edit_form,
    ),
    (
        "To Do Edit Branch Config > custom branch name is saved to task",
        custom_branch_is_saved,
    ),
    (
        "To Do Edit Branch Config > invalid branch name shows error and disables Save",
        invalid_branch,
    ),
    (
        "To Do Edit Branch Config > cancel resets custom branch name",
        cancel_forgets_the_branch,
    ),
    (
        "To Do Edit Branch Config > non-backlog task edit labels the field Base branch and keeps the placement control",
        base_branch_past_to_do,
    ),
    (
        "To Do Edit Branch Config > non-backlog task edit hides the placement control once the task has a worktree_path",
        no_placement_with_a_worktree,
    ),
    (
        "Save double-submit guard > Save disables while in flight and calls tasks.update exactly once",
        save_runs_once,
    ),
    (
        "Create double-submit guard > Create disables while in flight and creates exactly one task",
        create_runs_once,
    ),
    (
        "Structural worktree blockers > a project that is itself a worktree gets a disabled Worktree option and a hint that says so",
        project_is_a_worktree,
    ),
    (
        "Structural worktree blockers > keyboard nav never selects the disabled Worktree option, and the created task keeps use_worktree: null",
        keys_skip_the_disabled_option,
    ),
]);

const TITLE_FIELD: &str = r#"input[placeholder="Task title"]"#;
/// The line below the row of the branch, which says where the agent will run.
const HINT: &str = r#"[data-testid="task-branch-row"] ~ [data-testid="field-hint"]"#;

/// The board of a new project.
#[track_caller]
fn open_board() -> Page {
    let page = launch_page();
    create_project(&page, "New task dialog");
    page
}

/// A project whose folder is a worktree itself. The page asks about the folder once and keeps the answer, so it has to be there
/// before the project is.
#[track_caller]
fn open_board_in_a_worktree() -> Page {
    let page = launch_page();
    page.evaluate("() => { window.__mockProbePathOverrides = { isInsideWorktree: true }; }");
    create_project(&page, "Nested worktree");
    page
}

/// Opens the form for a new task in To Do.
#[track_caller]
fn open_form(page: &Page) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    page.locator(TITLE_FIELD).wait_visible(15_000);
}

#[track_caller]
fn open_board_with_form() -> Page {
    let page = open_board();
    open_form(&page);
    page
}

#[track_caller]
fn close_form(page: &Page) {
    page.press("Escape");
    page.locator(TITLE_FIELD).wait_hidden(2_000);
}

/// Sends the form off, and waits until it is gone.
#[track_caller]
fn send_form(page: &Page) {
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    page.locator(TITLE_FIELD).wait_hidden(3_000);
}

fn chip(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-chip")
}

fn worktree_option(page: &Page) -> Locator {
    page.get_by_test_id("worktree-option-worktree")
}

fn project_option(page: &Page) -> Locator {
    page.get_by_test_id("worktree-option-project")
}

#[track_caller]
fn expect_checked(option: &Locator, is_checked: bool) {
    expect(option).to_have_attribute("aria-checked", if is_checked { "true" } else { "false" });
}

/// The task with this title, as the core has it.
#[track_caller]
fn task_titled(page: &Page, title: &str) -> Value {
    let tasks: Vec<Value> = page.read("() => window.electronAPI.tasks.list()", Value::Null);
    let task = tasks.into_iter().find(|task| task["title"] == title);
    present(task, "task with this title")
}

/// Its `use_worktree` is there and null, so the task follows the setting.
#[track_caller]
fn assert_follows_the_setting(task: &Value) {
    assert_eq!(task.get("use_worktree"), Some(&Value::Null));
}

/// The card of a task in any column.
fn card(page: &Page, title: &str) -> Locator {
    page.get_by_test_id("swimlane")
        .locator(&format!("text={title}"))
        .first()
}

fn detail(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// Makes a task and opens it. One in To Do opens as a form.
#[track_caller]
fn open_new_task(page: &Page, title: &str) {
    create_task(page, title, "");
    card(page, title).click();
    detail(page).wait_visible(15_000);
}

/// Makes a task in Planning, and waits for its card there. `has_worktree` gives it one on disk, which the core does once it has
/// made it.
#[track_caller]
fn card_in_planning(page: &Page, title: &str, has_worktree: bool) -> Locator {
    create_task(page, title, "");
    page.evaluate_with(
        "async ({ title, hasWorktree }) => {
          const { tasks, swimlanes } = window.electronAPI;
          const task = (await tasks.list()).find((one) => one.title === title);
          const planning = (await swimlanes.list()).find((one) => one.name === 'Planning');
          await tasks.move({ taskId: task.id, targetSwimlaneId: planning.id, targetPosition: 0 });
          if (hasWorktree) {
            await tasks.update({ id: task.id, worktree_path: '/mock/worktrees/' + task.id.slice(0, 8) });
          }
          await window.__zustandStores.board.getState().loadBoard();
        }",
        json!({ "title": title, "hasWorktree": has_worktree }),
    );
    let card = page
        .locator(r#"[data-swimlane-name="Planning"]"#)
        .locator(&format!("text={title}"))
        .first();
    expect(&card).to_be_visible();
    card
}

/// Throws away what was typed into the form of a task.
#[track_caller]
fn discard(page: &Page) {
    page.press("Escape");
    page.locator(r#"button:has-text("Discard")"#).click();
    detail(page).wait_hidden(3_000);
}

fn chip_opens_the_list() {
    let page = open_board_with_form();
    expect(&chip(&page)).to_be_visible();
    expect(&chip(&page)).to_contain_text("main");

    chip(&page).click();
    let search = page.get_by_test_id("branch-picker-search");
    expect(&search).to_be_visible();
    expect(&page.locator(r#"button:has-text("develop")"#)).to_be_visible();
    expect(&page.locator(r#"button:has-text("feature/auth")"#)).to_be_visible();

    // The first Escape closes the list, the second one the form.
    page.press("Escape");
    expect(&search).not().to_be_visible();
    close_form(&page);
}

fn select_a_branch() {
    let page = open_board_with_form();
    chip(&page).click();
    page.locator(r#"button:has-text("develop")"#).click();
    expect(&page.get_by_test_id("branch-picker-search"))
        .not()
        .to_be_visible();
    expect(&chip(&page)).to_contain_text("develop");
    close_form(&page);
}

fn escape_closes_the_list_alone() {
    let page = open_board_with_form();
    chip(&page).click();
    let search = page.get_by_test_id("branch-picker-search");
    expect(&search).to_be_visible();
    page.press("Escape");
    expect(&search).not().to_be_visible();
    let_any_close_finish(&page);
    expect(&page.locator(TITLE_FIELD)).to_be_visible();
    close_form(&page);
}

/// The list below a chip has a width of its own. As narrow as the chip, it would cut off each name. Only the one in the settings
/// is as wide as its field.
fn list_keeps_its_width() {
    let page = open_board_with_form();
    let chip_box = present(chip(&page).try_bounding_box(), "place of the chip");
    chip(&page).click();
    let list = page.get_by_test_id("branch-picker-dropdown");
    expect(&list).to_be_visible();
    assert_eq!(list.evaluate("(element) => element.style.width"), "");
    // The width of the layout. The list grows as it opens, so its place on the screen would be too small.
    poll(|| list.evaluate("(element) => element.offsetWidth").as_f64())
        .timeout(3_000)
        .until(|width| width.is_some_and(|width| width > chip_box.width + 50.0));
    page.press("Escape");
    expect(&list).not().to_be_visible();
    close_form(&page);
}

fn offers_both_places() {
    let page = open_board_with_form();
    let group = page.get_by_test_id("worktree-placement");
    expect(&group).to_be_visible();
    expect(&group).to_have_attribute("role", "radiogroup");
    expect(&worktree_option(&page)).to_have_text("Worktree");
    expect(&project_option(&page)).to_have_text("Project");

    // The setting for worktrees is on, so that one is chosen.
    expect_checked(&worktree_option(&page), true);
    expect_checked(&project_option(&page), false);
    close_form(&page);
}

fn choose_project() {
    let page = open_board_with_form();
    project_option(&page).click();
    expect_checked(&project_option(&page), true);
    expect_checked(&worktree_option(&page), false);
    close_form(&page);
}

fn choose_worktree_again() {
    let page = open_board_with_form();
    project_option(&page).click();
    expect_checked(&worktree_option(&page), false);
    worktree_option(&page).click();
    expect_checked(&worktree_option(&page), true);
    close_form(&page);
}

/// The two are one stop for Tab, and the arrows go from one to the other. That is what their role promises.
fn arrow_keys() {
    let page = open_board_with_form();
    worktree_option(&page).focus();
    page.press("ArrowRight");
    expect_checked(&project_option(&page), true);
    expect(&project_option(&page)).to_be_focused();
    expect(&page.locator(TITLE_FIELD)).to_be_visible();
    // No tip came up with the arrow, so one Escape is enough.
    close_form(&page);
}

/// Turns the setting for worktrees over, the way a user does.
#[track_caller]
fn flip_worktrees(page: &Page, will_be_on: bool) {
    page.get_by_test_id("settings-button").click();
    let heading = page.locator(r#"h2:has-text("Settings")"#);
    heading.wait_visible(3_000);
    page.get_by_test_id("settings-tab-git").click();
    let switch = page.get_by_role(&Role::named("switch", "Worktrees"));
    switch.click();
    expect_checked(&switch, will_be_on);
    page.press("Escape");
    heading.wait_hidden(3_000);
}

/// The setting turns the whole thing off. Then there is nothing to choose, and the hint says where the agent runs.
fn worktrees_off() {
    let page = open_board();
    flip_worktrees(&page, false);
    open_form(&page);
    expect(&page.locator(HINT)).to_have_text("Runs in the project folder on main");
    expect(&page.get_by_test_id("worktree-placement")).to_have_count(0);
    close_form(&page);
    flip_worktrees(&page, true);
}

fn project_names_folder_and_branch() {
    let page = open_board_with_form();
    let hint = page.locator(HINT);
    expect(&hint).to_contain_text("Auto-generated branch will be created from");
    project_option(&page).click();
    expect(&hint).to_have_text("Runs in the project folder on main");
    close_form(&page);
}

fn created_in_the_project() {
    let page = open_board_with_form();
    page.locator(TITLE_FIELD).fill("Worktree Off Task");
    project_option(&page).click();
    send_form(&page);
    assert_eq!(task_titled(&page, "Worktree Off Task")["use_worktree"], 0);
}

fn created_untouched() {
    let page = open_board_with_form();
    page.locator(TITLE_FIELD).fill("Default Worktree Task");
    send_form(&page);
    assert_follows_the_setting(&task_titled(&page, "Default Worktree Task"));
}

/// A click on what is chosen already is no choice, so the task still follows the setting.
fn created_after_the_same_choice() {
    let page = open_board_with_form();
    page.locator(TITLE_FIELD).fill("Reclick Worktree Task");
    worktree_option(&page).click();
    send_form(&page);
    assert_follows_the_setting(&task_titled(&page, "Reclick Worktree Task"));
}

/// The form of a task that is there has the same control, with a value and a change of its own.
fn placement_in_the_edit_form() {
    let page = open_board();
    open_new_task(&page, "Detail Toggle State");
    let worktree = detail(&page).get_by_test_id("worktree-option-worktree");
    let project = detail(&page).get_by_test_id("worktree-option-project");
    expect_checked(&worktree, true);
    project.click();
    expect_checked(&project, true);
    expect_checked(&worktree, false);
    discard(&page);
}

fn custom_branch_is_saved() {
    let page = open_board();
    open_new_task(&page, "Custom Branch Save Task");
    // All that a task in To Do can say about its branch.
    let name = page.get_by_test_id("custom-branch-name-input");
    expect(&name).to_be_visible();
    expect(&chip(&page)).to_be_visible();
    expect(&page.get_by_test_id("worktree-placement")).to_be_visible();
    expect(&page.locator("text=Auto-generated branch will be created from")).to_be_visible();

    name.fill("feature/my-custom-branch");
    page.locator(r#"button:has-text("Save")"#).click();
    detail(&page).wait_hidden(3_000);
    let task = task_titled(&page, "Custom Branch Save Task");
    assert_eq!(task["branch_name"], "feature/my-custom-branch");
}

fn invalid_branch() {
    let page = open_board();
    open_new_task(&page, "Invalid Branch Task");
    page.get_by_test_id("custom-branch-name-input")
        .fill("..bad-branch");
    expect(&page.locator("text=Invalid git branch name")).to_be_visible();
    expect(&page.locator(r#"button:has-text("Save")"#)).to_be_disabled();
    discard(&page);
}

fn cancel_forgets_the_branch() {
    let page = open_board();
    open_new_task(&page, "Cancel Branch Task");
    let name = page.get_by_test_id("custom-branch-name-input");
    name.fill("feature/will-be-cancelled");
    page.locator(r#"button:has-text("Cancel")"#).click();
    // The old window is there until its animation is over, and its field still has the text.
    detail(&page).wait_hidden(3_000);

    card(&page, "Cancel Branch Task").click();
    detail(&page).wait_visible(5_000);
    expect(&name).to_have_value("");
    page.press("Escape");
    detail(&page).wait_hidden(3_000);
}

/// Past To Do the name of the branch is fixed. Only what it starts from can be chosen, and the place while no worktree is there.
fn base_branch_past_to_do() {
    let page = open_board();
    card_in_planning(&page, "Base Branch Shape", false).click();
    page.locator(r#".fixed input[placeholder="Task title"]"#)
        .wait_visible(15_000);
    expect(&page.get_by_test_id("custom-branch-name-input"))
        .not()
        .to_be_visible();
    expect(&chip(&page)).to_be_visible();
    expect(&page.get_by_text_exactly("Base branch")).to_be_visible();
    expect(&page.get_by_test_id("worktree-placement")).to_be_visible();
    page.press("Escape");
}

fn no_placement_with_a_worktree() {
    let page = open_board();
    card_in_planning(&page, "Worktree Path Hides Toggle", true).click();
    detail(&page).wait_visible(5_000);
    // The row is there, so the control is missing on its own.
    expect(&detail(&page).get_by_test_id("branch-picker-chip")).to_be_visible();
    expect(&detail(&page).get_by_test_id("worktree-placement"))
        .not()
        .to_be_visible();
    page.press("Escape");
    detail(&page).wait_hidden(3_000);
}

/// Lets the next call of the mock hang until `let_go`, and counts from zero. `call` is `Create` or `Update`.
#[track_caller]
fn hold(page: &Page, call: &str) {
    page.evaluate_with(
        "(call) => {
          window[`__mockTask${call}CallCount`] = 0;
          window[`__mockTask${call}Deferred`] = true;
        }",
        call,
    );
}

#[track_caller]
fn let_go(page: &Page, call: &str) {
    page.evaluate_with("(call) => { window[`__mockTask${call}Resolve`](); }", call);
}

#[track_caller]
fn assert_called_once(page: &Page, call: &str) {
    let calls = page.evaluate_with("(call) => window[`__mockTask${call}CallCount`]", call);
    assert_eq!(calls, 1);
}

fn save_runs_once() {
    let page = open_board();
    open_new_task(&page, "Save Double Submit Guard");
    // A new title goes to the core as one update.
    detail(&page)
        .locator(TITLE_FIELD)
        .fill("Save Double Submit Guard edited");
    hold(&page, "Update");
    let save = detail(&page)
        .locator("button")
        .having_text(pattern("^Save$", ""));
    save.click();
    // It keeps its word. A longer one would move the button beside it.
    expect(&save).to_be_disabled();
    expect(&save).to_have_text("Save");
    assert_called_once(&page, "Update");

    // The browser gives a disabled button no click, so this hands the page one. The save has to refuse it by itself.
    page.evaluate(
        "() => {
          const save = [...document.querySelectorAll('button')]
            .find((button) => button.textContent === 'Save' && button.disabled);
          save?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
        }",
    );
    assert_called_once(&page, "Update");

    let_go(&page, "Update");
    detail(&page).wait_hidden(3_000);
    assert_called_once(&page, "Update");
}

fn create_runs_once() {
    let page = open_board_with_form();
    page.locator(TITLE_FIELD).fill("Double Submit Guard");
    hold(&page, "Create");
    let create = page.locator(r#"button[type="submit"]"#);
    create.click();
    expect(&create).to_be_disabled();
    expect(&create).to_have_text("Create");
    assert_called_once(&page, "Create");

    // As Enter right after the click.
    page.evaluate(
        r#"() => { document.querySelector('button[type="submit"]')?.closest('form')?.requestSubmit(); }"#,
    );
    assert_called_once(&page, "Create");

    let_go(&page, "Create");
    page.locator(TITLE_FIELD).wait_hidden(3_000);
    assert_called_once(&page, "Create");
    let count = page.evaluate_with(
        "async (title) => {
          const tasks = await window.electronAPI.tasks.list();
          return tasks.filter((task) => task.title === title).length;
        }",
        "Double Submit Guard",
    );
    assert_eq!(count, 1);
}

/// Such a project gets no worktrees. So the form offers none, and says why.
fn project_is_a_worktree() {
    let page = open_board_in_a_worktree();
    open_form(&page);
    let worktree = worktree_option(&page);
    expect(&worktree).to_be_disabled();
    expect_checked(&worktree, false);
    expect(&worktree).to_have_accessible_description(pattern("itself a git worktree", ""));
    expect_checked(&project_option(&page), true);
    expect(&page.locator(HINT)).to_have_text("Runs in the project folder");
    // No branch will be made, so none is promised in the empty field.
    expect(&page.get_by_test_id("custom-branch-name-input"))
        .to_have_attribute("placeholder", "main");
}

/// The form shows Project as chosen in any case, so a key that chose the other one would show only in the task that is made.
fn keys_skip_the_disabled_option() {
    let page = open_board_in_a_worktree();
    open_form(&page);
    page.locator(TITLE_FIELD)
        .fill("Keyboard Nav Blocked Worktree");
    expect_checked(&project_option(&page), true);
    project_option(&page).focus();
    for key in ["ArrowRight", "ArrowLeft", "Home", "End"] {
        page.press(key);
        expect_checked(&project_option(&page), true);
        expect_checked(&worktree_option(&page), false);
    }
    send_form(&page);
    assert_follows_the_setting(&task_titled(&page, "Keyboard Nav Blocked Worktree"));
}
