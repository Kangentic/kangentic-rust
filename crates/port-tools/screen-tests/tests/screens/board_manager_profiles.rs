//! Board Profiles in the Column Manager. A profile is picked by its name, so without these two of them can look the same. A user can
//! also lose a profile that was saved, change the board for all tasks while editing one, or read values that belong to another.
use crate::app::{create_project, launch_page, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "BoardManagerDialog Board Profiles > rail shows the Profile section defaulting to Default",
        starts_on_default,
    ),
    (
        "BoardManagerDialog Board Profiles > Escape in the profile-name dialog closes only that dialog",
        escape_in_the_name_dialog,
    ),
    (
        "BoardManagerDialog Board Profiles > creating a profile selects it and swaps in its management actions",
        creates_and_selects,
    ),
    (
        "BoardManagerDialog Board Profiles > a duplicate profile name cannot be created, whatever its case or surrounding whitespace",
        duplicate_name,
    ),
    (
        "BoardManagerDialog Board Profiles > an empty name cannot be submitted",
        empty_name,
    ),
    (
        "BoardManagerDialog Board Profiles > renaming allows keeping the profile's own name",
        keeps_its_own_name,
    ),
    (
        "BoardManagerDialog Board Profiles > a profile-only change survives Save and reopen",
        survives_a_save,
    ),
    (
        "BoardManagerDialog Board Profiles > structure edits are suppressed while a profile is selected",
        no_structure_edits,
    ),
    (
        "BoardManagerDialog Board Profiles > All columns shows the selected profile's values and chips what it sets",
        overview_of_a_profile,
    ),
    (
        "BoardManagerDialog Board Profiles > All columns chips per profile key, keeps rows clean on a profile-only edit, and dashes a profile-off column",
        overview_chips,
    ),
    (
        "BoardManagerDialog Board Profiles > the rail marks a column the selected profile runs Isolated, and drops it on Default",
        rail_of_a_profile,
    ),
    (
        "BoardManagerDialog Board Profiles > column identity is not editable while a profile is selected",
        no_identity_edits,
    ),
]);

/// Places in a row of the overview: name, Start, Agent, Model, Effort, Permissions, Handoff, Session.
const START: usize = 1;
const AGENT: usize = 2;
const MODEL: usize = 3;
const EFFORT: usize = 4;
const PERMISSIONS: usize = 5;
const SESSION: usize = 7;

const CHANGED: &str = r#"[data-state="changed"]"#;
const UNCHANGED: &str = r#"[data-state="unchanged"]"#;
const NOT_APPLICABLE: &str = r#"[data-state="not-applicable"]"#;

#[track_caller]
fn project_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("BoardMgr Profiles {}", run_id()));
    page
}

/// Runs a case on the page they share. A manager that it left open is closed, and its edits are discarded.
#[track_caller]
fn on_shared_page(case: impl FnOnce(&Page)) {
    let page = shared(project_page);
    case(&page);
    if manager(&page).is_visible() {
        close_manager(&page);
    }
}

fn manager(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-dialog")
}

/// Opens the manager by a click on the name of a column.
#[track_caller]
fn open_manager(page: &Page, column: &str) -> Locator {
    page.locator(&format!("[data-swimlane-name=\"{column}\"]"))
        .locator(&format!("text={column}"))
        .click();
    let dialog = manager(page);
    expect(&dialog).timeout(3_000).to_be_visible();
    dialog
}

/// Closes the manager, whether it asks about edits or not.
#[track_caller]
fn close_manager(page: &Page) {
    // A case can end with the dialog for the name still open, which lies over the manager.
    if name_input(page).is_visible() {
        page.get_by_test_id("profile-name-cancel").click();
        name_input(page).wait_hidden(2_000);
    }
    let dialog = manager(page);
    dialog.get_by_role(&Role::named("button", "Cancel")).click();
    // It closes or it asks, and a look right after the click could be too early for both.
    page.wait_for_function(
        r#"() => !document.querySelector('[data-testid="board-manager-dialog"]')
          || [...document.querySelectorAll('button')].some((button) => button.textContent.includes('Discard'))"#,
        (),
        2_000,
    );
    let discard = page.locator("button").having_text("Discard");
    if discard.is_visible() {
        discard.click();
    }
    dialog.wait_detached(2_000);
}

fn name_input(page: &Page) -> Locator {
    page.get_by_test_id("profile-name-input")
}

fn new_button(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-profile-new")
}

fn profile_select(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-profile-select")
}

/// Goes back to the columns themselves. Default is the choice without a value.
#[track_caller]
fn select_default(page: &Page) {
    profile_select(page).select_option("");
}

/// Makes a profile, which is then the selected one.
#[track_caller]
fn create_profile(page: &Page, name: &str) {
    new_button(page).click();
    let input = name_input(page);
    expect(&input).timeout(2_000).to_be_visible();
    input.fill(name);
    page.get_by_test_id("profile-name-confirm").click();
    expect(&input).timeout(2_000).to_be_hidden();
}

/// Chooses the first option of a field.
#[track_caller]
fn pick_first_option(page: &Page, field: &str) {
    manager(page)
        .locator(&format!("input[data-testid=\"{field}\"]"))
        .click();
    // The menu hangs on the body of the page and not in the dialog.
    page.locator(&format!("[data-testid^=\"{field}-option-\"]"))
        .first()
        .click();
}

#[track_caller]
fn open_overview(page: &Page) {
    manager(page)
        .get_by_test_id("board-manager-tab-all")
        .click();
}

fn overview_row(page: &Page, column: &str) -> Locator {
    manager(page)
        .get_by_test_id("board-manager-overview-row")
        .having_text(column)
}

fn overview_cell(page: &Page, column: &str, place: usize) -> Locator {
    overview_row(page, column).locator("td").nth(place)
}

/// The row of a column in the rail.
fn tab(page: &Page, column: &str) -> Locator {
    manager(page).locator(&format!(
        "[data-testid=\"board-manager-tab\"][data-tab-name=\"{column}\"]"
    ))
}

fn starts_on_default() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        expect(&page.get_by_test_id("board-manager-profile-bar")).to_be_visible();
        expect(&profile_select(page)).to_have_value("");
        // The actions that need a profile are not there at all, and not only disabled.
        expect(&new_button(page)).to_be_visible();
        expect(&page.get_by_test_id("board-manager-profile-delete")).to_have_count(0);
        close_manager(page);
    });
}

/// Both dialogs listen for Escape, and the one below must not take what was meant for the one on top.
fn escape_in_the_name_dialog() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Planning");
        // With an edit, an Escape that goes through shows as a question.
        let name = page.get_by_test_id("board-manager-name");
        name.fill("Planning edited");
        new_button(page).click();
        let input = name_input(page);
        expect(&input).timeout(2_000).to_be_visible();

        page.press("Escape");
        expect(&input).timeout(2_000).to_be_hidden();
        expect(&dialog).to_be_visible();
        expect(&page.locator("h3").having_text("Discard unsaved changes?")).to_have_count(0);
        expect(&name).to_have_value("Planning edited");
        close_manager(page);
    });
}

fn creates_and_selects() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        create_profile(page, "Complex");
        expect(&profile_select(page)).not().to_have_value("");
        expect(&page.get_by_test_id("board-manager-profile-duplicate")).to_be_visible();
        expect(&page.get_by_test_id("board-manager-profile-rename")).to_be_visible();
        expect(&page.get_by_test_id("board-manager-profile-delete")).to_be_visible();
        // It stays, so that the row of actions does not jump at each switch.
        expect(&new_button(page)).to_be_visible();
        // The form says whose values it shows.
        expect(&page.get_by_test_id("board-manager-active-profile-pill")).to_have_text("Complex");
        close_manager(page);
    });
}

fn duplicate_name() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        create_profile(page, "Heavy");
        select_default(page);
        new_button(page).click();
        let input = name_input(page);
        let confirm = page.get_by_test_id("profile-name-confirm");
        let error = page.get_by_test_id("profile-name-error");

        input.fill("Heavy");
        expect(&error).to_be_visible();
        expect(&error).to_have_text("A profile named \"Heavy\" already exists.");
        expect(&confirm).to_be_disabled();

        // It names what was compared, which has no spaces around it.
        input.fill("  heavy  ");
        expect(&error).to_have_text("A profile named \"heavy\" already exists.");
        expect(&confirm).to_be_disabled();

        input.fill("HEAVY");
        expect(&confirm).to_be_disabled();

        input.fill("Heavyweight");
        expect(&error).to_have_count(0);
        expect(&confirm).to_be_enabled();
        close_manager(page);
    });
}

fn empty_name() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        new_button(page).click();
        let confirm = page.get_by_test_id("profile-name-confirm");
        expect(&confirm).to_be_disabled();
        name_input(page).fill("   ");
        expect(&confirm).to_be_disabled();
        close_manager(page);
    });
}

fn keeps_its_own_name() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        create_profile(page, "Deep");
        page.get_by_test_id("board-manager-profile-rename").click();
        expect(&name_input(page)).to_have_value("Deep");
        expect(&page.get_by_test_id("profile-name-confirm")).to_be_enabled();
        expect(&page.get_by_test_id("profile-name-error")).to_have_count(0);
        close_manager(page);
    });
}

/// A profile is kept apart from the columns. A save that only looks for changed columns finds none and drops it.
fn survives_a_save() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Planning");
        create_profile(page, "Persisted");
        expect(&page.get_by_test_id("column-effort-override"))
            .timeout(2_000)
            .to_be_visible();
        dialog.get_by_role(&Role::named("button", "Save")).click();
        dialog.wait_detached(3_000);

        open_manager(page, "Planning");
        let option = profile_select(page)
            .locator("option")
            .having_text("Persisted");
        expect(&option).to_have_count(1);
        close_manager(page);
    });
}

/// All profiles have the same columns in the same order. A change of them under one profile would change the board for every task.
fn no_structure_edits() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        let add = page.get_by_test_id("board-manager-add-column");
        let remove = page.get_by_test_id("board-manager-delete");
        let grips = page.locator("[data-drag-handle]");
        expect(&add).to_be_visible();
        expect(&remove).to_be_visible();
        assert!(grips.count() > 0, "no column can be dragged on Default");

        create_profile(page, "Structured");
        expect(&add).to_have_count(0);
        expect(&remove).to_be_hidden();
        expect(&grips).to_have_count(0);

        select_default(page);
        expect(&add).to_be_visible();
        expect(&remove).to_be_visible();
        assert!(
            grips.count() > 0,
            "no column can be dragged after the way back"
        );
        close_manager(page);
    });
}

/// The table once read only the columns, and so showed another model than the one a task on this profile starts with.
fn overview_of_a_profile() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Planning");
        create_profile(page, "Haiku planning");
        let model = dialog.locator(r#"input[data-testid="column-model-override"]"#);
        model.click();
        // The menu hangs on the body of the page and not in the dialog.
        page.locator(r#"[data-model-option][data-model-id="haiku"]"#)
            .click();
        expect(&model).to_have_value(pattern("haiku", "i"));

        open_overview(page);
        let planning = overview_cell(page, "Planning", MODEL);
        expect(&planning.locator(CHANGED)).to_have_text(pattern("haiku", "i"));
        // A column that the profile leaves alone keeps its own.
        expect(&overview_cell(page, "Executing", MODEL))
            .not()
            .to_contain_text(pattern("haiku", "i"));

        select_default(page);
        expect(&planning)
            .not()
            .to_contain_text(pattern("haiku", "i"));
        close_manager(page);
    });
}

/// Three marks of the table read three things. The chip reads what the profile sets, and not what the column has. The dot reads the
/// edits of the column itself. The dash reads the switch for the agent as the two together have it. Each part opens its own manager.
fn overview_chips() {
    on_shared_page(|page| {
        chips_of_two_keys(page);
        no_chip_for_what_the_column_pins(page);
        chip_for_a_cleared_pin(page);
        no_dot_for_a_profile_edit(page);
        dashes_without_an_agent(page);
    });
}

#[track_caller]
fn chips_of_two_keys(page: &Page) {
    open_manager(page, "Executing");
    create_profile(page, "Chip keys");
    pick_first_option(page, "column-effort-override");
    pick_first_option(page, "column-permission-mode");
    open_overview(page);
    expect(&overview_cell(page, "Executing", EFFORT).locator(CHANGED)).to_have_count(1);
    expect(&overview_cell(page, "Executing", PERMISSIONS).locator(CHANGED)).to_have_count(1);
    expect(&overview_cell(page, "Code Review", EFFORT).locator(UNCHANGED)).to_have_count(1);
    close_manager(page);
}

#[track_caller]
fn no_chip_for_what_the_column_pins(page: &Page) {
    let dialog = open_manager(page, "Code Review");
    let session = overview_cell(page, "Code Review", SESSION);
    // Planning has a permission of its own from the start.
    let permission = overview_cell(page, "Planning", PERMISSIONS);
    dialog
        .get_by_test_id("column-session-target-isolated")
        .click();
    open_overview(page);
    expect(&session.locator(CHANGED)).to_have_count(1);
    expect(&permission.locator(CHANGED)).to_have_count(1);

    create_profile(page, "Leaves alone");
    expect(&session.locator(UNCHANGED)).to_have_count(1);
    expect(&session.locator(CHANGED)).to_have_count(0);
    expect(&permission.locator(UNCHANGED)).to_have_count(1);

    select_default(page);
    expect(&session.locator(CHANGED)).to_have_count(1);
    expect(&permission.locator(CHANGED)).to_have_count(1);
    close_manager(page);
}

#[track_caller]
fn chip_for_a_cleared_pin(page: &Page) {
    let dialog = open_manager(page, "Planning");
    create_profile(page, "Clears pin");
    dialog
        .locator(r#"input[data-testid="column-permission-mode"]"#)
        .locator("..")
        .get_by_role(&Role::named("button", "Clear"))
        .click();
    open_overview(page);
    expect(&overview_cell(page, "Planning", PERMISSIONS).locator(CHANGED)).to_have_text("Default");
    close_manager(page);
}

#[track_caller]
fn no_dot_for_a_profile_edit(page: &Page) {
    open_manager(page, "Executing");
    let dot = overview_row(page, "Executing").locator(r#"[aria-label="unsaved changes"]"#);
    create_profile(page, "Profile only");
    pick_first_option(page, "column-effort-override");
    open_overview(page);
    expect(&overview_cell(page, "Executing", EFFORT).locator(CHANGED)).to_have_count(1);
    expect(&dot).to_have_count(0);

    // The same edit on Default does make a dot, so the look above can fail.
    select_default(page);
    tab(page, "Executing").click();
    pick_first_option(page, "column-effort-override");
    open_overview(page);
    expect(&dot).to_have_count(1);
    close_manager(page);
}

#[track_caller]
fn dashes_without_an_agent(page: &Page) {
    let dialog = open_manager(page, "Executing");
    create_profile(page, "Start off");
    dialog
        .locator(r#"[role="switch"][aria-label="Start an agent here"]"#)
        .click();
    open_overview(page);
    let start = |column: &str| overview_cell(page, column, START).get_by_role(&Role::of("switch"));
    let agent = |column: &str| overview_cell(page, column, AGENT).locator(NOT_APPLICABLE);
    expect(&start("Executing")).to_have_attribute("aria-checked", "false");
    expect(&start("Code Review")).to_have_attribute("aria-checked", "true");
    expect(&agent("Executing")).to_have_count(1);
    expect(&overview_cell(page, "Executing", MODEL).locator(NOT_APPLICABLE)).to_have_count(1);
    expect(&agent("Code Review")).to_have_count(0);

    select_default(page);
    expect(&agent("Executing")).to_have_count(0);
    expect(&start("Executing")).to_have_attribute("aria-checked", "true");
    close_manager(page);
}

/// The rail once read only the columns too, and showed no icon for a conversation that the profile sets apart.
fn rail_of_a_profile() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Executing");
        create_profile(page, "Rail isolated");
        let icon = tab(page, "Executing").get_by_test_id("isolated-icon");
        expect(&icon).to_have_count(0);
        dialog
            .get_by_test_id("column-session-target-isolated")
            .click();
        expect(&icon).to_have_count(1);
        select_default(page);
        expect(&icon).to_have_count(0);
        close_manager(page);
    });
}

/// Name, color and icon belong to all profiles, so under one of them the form explains that in place of the field.
fn no_identity_edits() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        let name = page.get_by_test_id("board-manager-name");
        expect(&name).to_be_visible();
        create_profile(page, "Light");
        expect(&name).to_have_count(0);
        close_manager(page);
    });
}
