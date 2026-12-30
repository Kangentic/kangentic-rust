//! The Column Manager around its fields. Without these a user can lose edits by a click beside it or by a save that failed for one
//! column, remove another column than the one meant, or read a value in the overview that its column does not have.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::gestures::click_past_drag_swallow;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "BoardManagerDialog extended > backdrop click with no dirty state closes the manager",
        backdrop_when_clean,
    ),
    (
        "BoardManagerDialog extended > backdrop click with dirty state opens discard confirm instead of closing",
        backdrop_when_dirty,
    ),
    (
        "BoardManagerDialog extended > save fan-out: succeeded row clears dirty dot; failed row stays dirty; dialog stays open",
        half_a_save,
    ),
    (
        "BoardManagerDialog extended > To Do column collapses Agent and Sessions to inline explanations",
        to_do_explains,
    ),
    (
        "BoardManagerDialog extended > To Do and Done say that no agent runs there and have no \"Start an agent here\" switch",
        no_agent_switch,
    ),
    (
        "BoardManagerDialog extended > auto_spawn-off column collapses the dependent sections with a \"Start an agent here\" hint",
        column_without_agent,
    ),
    (
        "BoardManagerDialog extended > toggling \"Start an agent here\" expands and collapses the dependent sections in place",
        agent_switch,
    ),
    (
        "BoardManagerDialog extended > clicking Done column header opens manager with Done tab active",
        done_header,
    ),
    (
        "BoardManagerDialog extended > the toolbar Column Manager button opens the manager on All columns",
        toolbar_button,
    ),
    (
        "BoardManagerDialog extended > discard confirm shows 3 bullets when 3 columns are dirty",
        three_bullets,
    ),
    (
        "BoardManagerDialog extended > discard confirm renders \"Untitled column\" for a new draft with empty name",
        untitled_draft,
    ),
    (
        "BoardManagerDialog extended > remove control aria-label and tip name the column; confirm body shows the column",
        removal_names_its_target,
    ),
    (
        "BoardManagerDialog extended > the removal control falls back to \"Untitled\" when the column name is blank",
        removal_of_a_blank_name,
    ),
    (
        "BoardManagerDialog extended > Sessions: the conversation row is a two-option radiogroup that saves, carrying the spawn strategy with it",
        conversation_row,
    ),
    (
        "BoardManagerDialog extended > picking the option that matches the resolved default still writes an explicit override",
        picks_the_default,
    ),
    (
        "BoardManagerDialog extended > maximize toggle flips via the header button and the panel.maximize hotkey",
        maximize,
    ),
    (
        "BoardManagerDialog extended > overview lists every column, reflects unsaved edits, and navigates on row click",
        overview_shows_drafts,
    ),
    (
        "BoardManagerDialog extended > overview gives each column its declared share of the width",
        overview_widths,
    ),
    (
        "BoardManagerDialog extended > overview Session chip leads Isolated with the Split icon, and Main has none",
        overview_session_chip,
    ),
    (
        "BoardManagerDialog extended > the column rail marks a column set to Isolated with the named Split icon, and a Main column with none",
        rail_session_icon,
    ),
    (
        "BoardManagerDialog extended > overview labels a column the way its form does, and ellipsizes what does not fit",
        overview_labels,
    ),
    (
        "BoardManagerDialog extended > overview permission cell reads the project default agent, not Claude, when no column override is set",
        overview_default_agent,
    ),
    (
        "BoardManagerDialog extended > Remove column is absent on the All columns overview, and returns when a column is selected",
        no_removal_on_the_overview,
    ),
    (
        "BoardManagerDialog extended > Save is disabled until something changes, and stays enabled across columns",
        save_needs_a_change,
    ),
    (
        "BoardManagerDialog extended > Mod+PageDown / Mod+PageUp cycle the selected column with wraparound",
        page_keys,
    ),
    (
        "BoardManagerDialog extended > ArrowUp/ArrowDown navigate the rail with wraparound; suppressed when a drag handle is focused",
        arrow_keys,
    ),
    (
        "BoardManagerDialog extended > To Do has no drag handle; custom columns do",
        drag_handles,
    ),
    (
        "BoardManagerDialog extended > drag reorder marks the board dirty and persists on save",
        drag_reorder,
    ),
]);

const SESSIONS_HINT: &str =
    "Turn on \"Start an agent here\" in the Agent section to enable Sessions.";
/// The grip of a row of the rail, seen from its tab.
const GRIP: &str = "xpath=../*[@data-drag-handle]";

/// Places in a row of the overview: name, Start, Agent, Model, Effort, Permissions, Handoff, Session.
const AGENT: usize = 2;
const MODEL: usize = 3;
const EFFORT: usize = 4;
const PERMISSIONS: usize = 5;
const SESSION: usize = 7;

#[track_caller]
fn project_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("BoardMgr Ext {}", run_id()));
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

#[track_caller]
fn cancel(page: &Page) {
    manager(page)
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
}

fn discard_button(page: &Page) -> Locator {
    page.locator("button").having_text("Discard")
}

fn discard_question(page: &Page) -> Locator {
    page.locator("h3").having_text("Discard unsaved changes?")
}

/// Answers the question whether to discard, which has to be there.
#[track_caller]
fn confirm_discard(page: &Page) {
    discard_button(page).click();
    manager(page).wait_detached(2_000);
}

/// Closes the manager, whether it asks about edits or not.
#[track_caller]
fn close_manager(page: &Page) {
    cancel(page);
    // It closes or it asks, and a look right after the click could be too early for both.
    page.wait_for_function(
        r#"() => !document.querySelector('[data-testid="board-manager-dialog"]')
          || [...document.querySelectorAll('button')].some((button) => button.textContent.includes('Discard'))"#,
        (),
        2_000,
    );
    if discard_button(page).is_visible() {
        discard_button(page).click();
    }
    manager(page).wait_detached(2_000);
}

/// The row of a column in the rail.
fn tab(dialog: &Locator, column: &str) -> Locator {
    dialog.locator(&format!(
        "[data-testid=\"board-manager-tab\"][data-tab-name=\"{column}\"]"
    ))
}

fn overview_tab(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("board-manager-tab-all")
}

fn overview_rows(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("board-manager-overview-row")
}

fn overview_cell(dialog: &Locator, column: &str, place: usize) -> Locator {
    overview_rows(dialog)
        .having_text(column)
        .locator("td")
        .nth(place)
}

fn name_field(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-name")
}

fn save_button(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("board-manager-save")
}

fn remove_button(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("board-manager-delete")
}

fn switch(dialog: &Locator, name: &str) -> Locator {
    dialog.locator(&format!("[role=\"switch\"][aria-label=\"{name}\"]"))
}

/// The names of the columns, as the rail has them now.
#[track_caller]
fn rail_order(dialog: &Locator) -> Vec<String> {
    let names = dialog
        .get_by_test_id("board-manager-tab")
        .evaluate_all("(tabs) => tabs.map((tab) => tab.getAttribute('data-tab-name'))");
    serde_json::from_value(names).expect("each row of the rail has a name")
}

/// Loads the board from the core. The mock tells the page of no change that a test makes there.
#[track_caller]
fn reload_board(page: &Page) {
    page.evaluate("async () => { await window.__zustandStores.board.getState().loadBoard(); }");
}

/// Changes a column in the core, for a case that saved something the next one must not find.
#[track_caller]
fn put_back(page: &Page, column: &str, change: &Value) {
    page.evaluate_with(
        "async ({ column, change }) => {
          const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === column);
          await window.electronAPI.swimlanes.update({ id: lane.id, ...change });
        }",
        json!({ "column": column, "change": change }),
    );
    reload_board(page);
}

/// A column as the core has it.
#[track_caller]
fn saved_column(page: &Page, column: &str) -> Value {
    page.evaluate_with(
        "async (column) => (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === column)",
        column,
    )
}

/// What the mock says of an agent from now on, for a manager that opens after this.
#[track_caller]
fn set_agent_list_overrides(page: &Page, overrides: &Value) {
    page.evaluate_with(
        "async (overrides) => {
          window.__mockAgentListOverrides = overrides;
          await window.__zustandStores.config.getState().loadAgentList();
        }",
        overrides,
    );
}

#[track_caller]
fn set_project_default_agent(page: &Page, agent: &str) {
    page.evaluate_with(
        "async (agent) => {
          const [project] = await window.electronAPI.projects.list();
          await window.electronAPI.projects.setDefaultAgent(project.id, agent);
          const store = window.__zustandStores.project;
          await store.getState().loadCurrent();
          const seen = store.getState().currentProject?.default_agent ?? null;
          if (seen !== agent) throw new Error(`the default agent is ${seen} and not ${agent}`);
        }",
        agent,
    );
}

fn backdrop_when_clean() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        // The left edge of the window, away from the dialog.
        page.mouse_click(10.0, 540.0);
        dialog.wait_detached(2_000);
    });
}

fn backdrop_when_dirty() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        name_field(page).fill("Dirty rename");
        page.mouse_click(10.0, 540.0);
        expect(&dialog).to_be_visible();
        expect(&discard_question(page))
            .timeout(1_500)
            .to_be_visible();

        page.locator("button").having_text("Keep editing").click();
        cancel(page);
        confirm_discard(page);
    });
}

/// Two columns are saved, and the core refuses one of them. The other must not be sent again, and the refused one must not be lost.
fn half_a_save() {
    on_shared_page(|page| {
        page.evaluate(
            "() => {
              const update = window.electronAPI.swimlanes.update;
              window.__realUpdate = update;
              window.electronAPI.swimlanes.update = async (input, ...rest) => {
                if (input.name === 'TestingFail') throw new Error('Simulated IPC failure');
                return update(input, ...rest);
              };
            }",
        );
        let dialog = open_manager(page, "Code Review");
        name_field(page).fill("ReviewsSucceed");
        tab(&dialog, "Testing").click();
        name_field(page).fill("TestingFail");
        save_button(&dialog).click();

        // The row has its new name only once it is saved. Before that nothing below would say anything about it.
        let saved = tab(&dialog, "ReviewsSucceed");
        saved.wait_visible(2_000);
        // Cancel does nothing while the save still runs, and Save can be pressed again when it is over.
        dialog
            .locator(r#"[data-testid="board-manager-save"]:not([disabled])"#)
            .wait_visible(2_000);
        expect(&dialog).timeout(2_000).to_be_visible();
        expect(&saved.get_by_test_id("board-manager-tab-dirty"))
            .timeout(2_000)
            .to_be_hidden();
        expect(&tab(&dialog, "Testing").get_by_test_id("board-manager-tab-dirty")).to_be_visible();

        page.evaluate("() => { window.electronAPI.swimlanes.update = window.__realUpdate; }");
        cancel(page);
        confirm_discard(page);
        put_back(page, "ReviewsSucceed", &json!({ "name": "Code Review" }));
    });
}

fn to_do_explains() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "To Do");
        expect(&dialog.get_by_text("Sessions don't run in To Do columns, so Agent doesn't apply."))
            .to_be_visible();
        expect(&dialog.get_by_text_exactly("Sessions don't run in To Do columns.")).to_be_visible();
        // What is folded away has no fields, and the switch for the handoff is one of them.
        expect(&dialog.get_by_test_id("column-agent-override")).to_have_count(0);
        expect(&dialog.get_by_test_id("column-session-target")).to_have_count(0);
        expect(&switch(&dialog, "Receive context from prior agent")).to_have_count(0);
    });
}

fn no_agent_switch() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Executing");
        let start_agent = switch(&dialog, "Start an agent here");
        expect(&start_agent).to_be_visible();
        for column in ["To Do", "Done"] {
            tab(&dialog, column).click();
            let reason = format!("Sessions don't run in {column} columns, so Agent doesn't apply.");
            expect(&dialog.get_by_text(reason)).to_be_visible();
            expect(&start_agent).to_have_count(0);
        }
    });
}

fn column_without_agent() {
    on_shared_page(|page| {
        page.evaluate(
            "async () => {
              await window.electronAPI.swimlanes.create({
                name: 'NoSpawnCol',
                color: '#6b7280',
                icon: null,
                permission_mode: null,
                auto_spawn: false,
                auto_command: null,
                plan_exit_target_id: null,
                agent_override: null,
                model_override: null,
                effort_override: null,
                handoff_context: false,
              });
            }",
        );
        reload_board(page);
        let column = page.locator(r#"[data-swimlane-name="NoSpawnCol"]"#);
        poll(|| column.is_visible()).timeout(3_000).to_be(true);

        // The switch stays, because it is the way back. All that needs an agent is gone and points to it.
        let dialog = open_manager(page, "NoSpawnCol");
        expect(&switch(&dialog, "Start an agent here")).to_be_visible();
        expect(&dialog.get_by_test_id("column-agent-override")).to_have_count(0);
        expect(&dialog.get_by_text(SESSIONS_HINT)).to_be_visible();
        expect(&switch(&dialog, "Receive context from prior agent")).to_have_count(0);

        close_manager(page);
        page.evaluate(
            "async () => {
              const lanes = await window.electronAPI.swimlanes.list();
              await window.electronAPI.swimlanes.delete(lanes.find((lane) => lane.name === 'NoSpawnCol').id);
            }",
        );
        reload_board(page);
    });
}

fn agent_switch() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let agent = dialog.get_by_test_id("column-agent-override");
        let hint = dialog.get_by_text(SESSIONS_HINT);
        expect(&agent).to_be_visible();
        expect(&hint).to_have_count(0);

        let start_agent = switch(&dialog, "Start an agent here");
        expect(&start_agent).to_have_attribute("aria-checked", "true");
        start_agent.click();
        expect(&start_agent).to_have_attribute("aria-checked", "false");
        expect(&agent).to_have_count(0);
        expect(&start_agent).to_be_visible();
        expect(&hint).to_be_visible();

        start_agent.click();
        expect(&start_agent).to_have_attribute("aria-checked", "true");
        expect(&agent).to_be_visible();
    });
}

/// Done is drawn by a part of its own, whose name is a button.
fn done_header() {
    on_shared_page(|page| {
        page.locator(r#"[data-swimlane-name="Done"]"#)
            .locator("button")
            .having_text("Done")
            .click();
        let dialog = manager(page);
        dialog.wait_visible(3_000);
        expect(&tab(&dialog, "Done")).to_have_attribute("aria-selected", "true");
    });
}

fn toolbar_button() {
    on_shared_page(|page| {
        page.get_by_test_id("column-manager-button").click();
        let dialog = manager(page);
        dialog.wait_visible(3_000);
        expect(&overview_tab(&dialog)).to_have_attribute("aria-selected", "true");
    });
}

fn three_bullets() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        name_field(page).fill("Renamed1");
        tab(&dialog, "Testing").click();
        name_field(page).fill("Renamed2");
        tab(&dialog, "Executing").click();
        name_field(page).fill("Renamed3");

        cancel(page);
        expect(&discard_question(page))
            .timeout(1_500)
            .to_be_visible();
        let items = page.locator("ul li");
        poll(|| items.count()).timeout(2_000).to_be(3);
        // Their order is not promised.
        let texts = items
            .evaluate_all("(items) => items.map((item) => item.textContent).join(' ')")
            .to_string();
        assert!(texts.contains("Renamed1"), "it lists {texts}");
        assert!(texts.contains("Renamed2"), "it lists {texts}");
        assert!(texts.contains("Renamed3"), "it lists {texts}");
        confirm_discard(page);
    });
}

fn untitled_draft() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        dialog.get_by_test_id("board-manager-add-column").click();
        expect(&name_field(page)).to_have_value("New column");
        name_field(page).fill("");

        cancel(page);
        expect(&discard_question(page))
            .timeout(1_500)
            .to_be_visible();
        expect(&page.locator("ul li")).to_contain_text("Untitled column");
        confirm_discard(page);
    });
}

/// The button only says "Remove column", so its name and the question have to say which one.
fn removal_names_its_target() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let remove = remove_button(&dialog);
        expect(&remove).to_have_attribute("aria-label", "Remove column \"Code Review\"");
        expect(&remove).to_have_accessible_name("Remove column \"Code Review\"");

        remove.click();
        let question = page.locator("h3").having_text("Remove column");
        expect(&question).timeout(1_500).to_be_visible();
        let target = page.get_by_test_id("board-manager-remove-target");
        expect(&target).to_have_text("Code Review");
        // Its place stands on the same line. The rail says which one it is, so another order of the columns breaks nothing here.
        let names = rail_order(&dialog);
        let place = names.iter().position(|name| name == "Code Review");
        let place = place.expect("the rail has the column") + 1;
        expect(&target.locator("..")).to_contain_text(format!("{place} of {}", names.len()));

        // The question and the manager below it both have a Cancel. Escape closes only the one on top.
        page.press("Escape");
        expect(&question).timeout(1_500).to_be_hidden();
        expect(&dialog).to_be_visible();
        assert!(
            !saved_column(page, "Code Review").is_null(),
            "the column is gone"
        );
    });
}

/// A name can stand empty while nobody saves, and the removal can be asked for meanwhile.
fn removal_of_a_blank_name() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        name_field(page).fill("   ");
        let remove = remove_button(&dialog);
        expect(&remove).to_have_attribute("aria-label", "Remove column \"Untitled\"");
        expect(&remove).to_have_accessible_name("Remove column \"Untitled\"");

        remove.click();
        let question = page.locator("h3").having_text("Remove column");
        expect(&question).timeout(1_500).to_be_visible();
        expect(&page.get_by_test_id("board-manager-remove-target")).to_have_text("Untitled");

        page.press("Escape");
        expect(&question).timeout(1_500).to_be_hidden();
        expect(&dialog).to_be_visible();
    });
}

fn conversation_row() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let session = dialog.get_by_test_id("column-session-target");
        expect(&session).to_be_visible();
        expect(&session).to_have_attribute("role", "radiogroup");
        // The spawn strategy has no control of its own.
        expect(&dialog.get_by_test_id("column-session-spawn-strategy")).to_have_count(0);

        let main = dialog.get_by_test_id("column-session-target-main");
        let isolated = dialog.get_by_test_id("column-session-target-isolated");
        expect(&main).to_have_attribute("aria-checked", "true");
        // One line on the row, all of it behind the info icon, and a tip for each option.
        expect(&dialog.get_by_text(
            "Main continues the task's conversation, and Isolated starts a new one on every entry.",
        ))
        .to_be_visible();
        let about = Role::named("button", "About Which conversation this column uses");
        expect(&dialog.get_by_role(&about))
            .to_have_accessible_description(pattern("unless you give this one its own", ""));
        expect(&main).to_have_accessible_description(
            "Share the task's conversation with the other columns.",
        );
        expect(&isolated)
            .to_have_accessible_description("Start a new conversation on every entry.");
        // The icon is the one that marks an isolated conversation everywhere, and the word names it.
        expect(&isolated.get_by_test_id("isolated-icon")).to_have_count(1);
        expect(&main.get_by_test_id("isolated-icon")).to_have_count(0);
        expect(&isolated).to_have_accessible_name("Isolated");

        isolated.click();
        expect(&isolated).to_have_attribute("aria-checked", "true");
        expect(&main).to_have_attribute("aria-checked", "false");
        save_button(&dialog).click();
        dialog.wait_detached(3_000);

        let saved = saved_column(page, "Code Review");
        assert_eq!(saved["session_target"], "isolated");
        // It goes along with the target. Left behind, an isolated column would resume its last conversation in place of a new one.
        assert_eq!(saved["session_spawn_strategy"], "always_spawn_new");

        put_back(
            page,
            "Code Review",
            &json!({ "session_target": "main", "session_spawn_strategy": "create_or_resume" }),
        );
    });
}

/// The default is what the empty field shows. To pick the same value is to pin it, so that a later change of the default does not
/// reach this column.
fn picks_the_default() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let agent = dialog.locator(r#"input[data-testid="column-agent-override"]"#);
        expect(&agent).to_have_attribute("placeholder", "Claude Code");
        agent.click();
        // The menu hangs on the body of the page and not in the dialog.
        page.get_by_test_id("column-agent-override-option-claude")
            .click();
        expect(&agent).to_have_value("Claude Code");
        save_button(&dialog).click();
        dialog.wait_detached(3_000);

        assert_eq!(
            saved_column(page, "Code Review")["agent_override"],
            "claude"
        );
        put_back(page, "Code Review", &json!({ "agent_override": null }));
    });
}

fn maximize() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let button = dialog.get_by_test_id("dialog-maximize");
        expect(&button).to_have_attribute("aria-label", "Maximize dialog");
        button.click();
        expect(&button).to_have_attribute("aria-label", "Restore dialog");
        page.press("ControlOrMeta+Shift+M");
        expect(&button).to_have_attribute("aria-label", "Maximize dialog");
    });
}

fn overview_shows_drafts() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let name = dialog.get_by_test_id("board-manager-name");
        name.fill("Reviewed");
        let count = dialog.get_by_test_id("board-manager-tab").count();
        overview_tab(&dialog).click();

        let rows = overview_rows(&dialog);
        expect(&rows).to_have_count(count);
        let edited = rows.having_text("Reviewed");
        expect(&edited).to_be_visible();
        edited.click();
        expect(&name).to_have_value("Reviewed");
    });
}

/// The first row of the table holds the names of groups and says nothing of widths. When only that row counted, all columns were
/// equally wide and a permission was cut in the middle of a letter. Permissions asks for more than twice the room of Start.
fn overview_widths() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        overview_tab(&dialog).click();
        expect(&overview_rows(&dialog).first()).to_be_visible();

        let widths = dialog
            .locator("table thead tr:last-child th")
            .evaluate_all(
                "(cells) => Object.fromEntries(
                  cells.map((cell) => [(cell.textContent ?? '').trim(), cell.getBoundingClientRect().width]),
                )",
            );
        let width = |label: &str| widths[label].as_f64().unwrap_or_default();
        assert!(width("Start") > 0.0, "the widths are {widths}");
        assert!(
            width("Permissions") > width("Start") * 1.5,
            "the widths are {widths}"
        );
        assert!(
            width("Agent") > width("Start") * 1.5,
            "the widths are {widths}"
        );
    });
}

fn overview_session_chip() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        dialog
            .get_by_test_id("column-session-target-isolated")
            .click();
        overview_tab(&dialog).click();

        let chip =
            overview_cell(&dialog, "Code Review", SESSION).locator(r#"[data-state="changed"]"#);
        expect(&chip).to_have_text("Isolated");
        expect(&chip.get_by_test_id("isolated-icon")).to_have_count(1);
        let other = overview_cell(&dialog, "Executing", SESSION);
        expect(&other).to_have_text("Main");
        expect(&other.get_by_test_id("isolated-icon")).to_have_count(0);
    });
}

fn rail_session_icon() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        // Only in the rail, because the form has such an icon too.
        let icon = tab(&dialog, "Code Review").get_by_test_id("isolated-icon");
        expect(&icon).to_have_count(0);
        dialog
            .get_by_test_id("column-session-target-isolated")
            .click();
        // Nothing is saved yet.
        expect(&icon).to_have_count(1);
        // No word stands beside it, so it has to name itself.
        expect(&icon).to_have_accessible_name("Isolated session");
        expect(&tab(&dialog, "Executing").get_by_test_id("isolated-icon")).to_have_count(0);
    });
}

/// The overview once had words of its own: "Gpt 5.5" for a model, and Claude's names for the permissions of every agent. The long
/// one of Codex does not fit its column, so it also shows the dots at its end and the whole text in the tip.
fn overview_labels() {
    on_shared_page(|page| {
        set_agent_list_overrides(
            page,
            &json!({
                "codex": {
                    "found": true,
                    "capabilities": {
                        "supportsModelOverride": true, "models": ["gpt-5.5"], "effortLevels": [],
                    },
                },
            }),
        );
        let dialog = open_manager(page, "Code Review");
        // Each menu hangs on the body of the page and not in the dialog.
        dialog
            .locator(r#"input[data-testid="column-agent-override"]"#)
            .click();
        page.get_by_test_id("column-agent-override-option-codex")
            .click();
        let model = dialog.locator(r#"input[data-testid="column-model-override"]"#);
        model.click();
        page.locator(r#"[data-model-option][data-model-id="gpt-5.5"]"#)
            .click();
        expect(&model).to_have_value("gpt-5.5");
        let permission = dialog.locator(r#"input[data-testid="column-permission-mode"]"#);
        permission.click();
        page.get_by_test_id("column-permission-mode-option-acceptEdits")
            .click();
        expect(&permission).to_have_value("Workspace Write, Never Ask");

        overview_tab(&dialog).click();
        let cell = |place| overview_cell(&dialog, "Code Review", place);
        expect(&cell(AGENT)).to_have_text("Codex CLI");
        expect(&cell(MODEL)).to_have_text("gpt-5.5");
        // Nobody chose an effort. Such a value has its whole text in the tip too.
        let effort = cell(EFFORT).locator(r#"[data-state="unchanged"]"#);
        expect(&effort).to_have_text("Default");
        expect(&effort).to_have_accessible_description("Default");
        let permission = cell(PERMISSIONS).locator(r#"[data-state="changed"]"#);
        expect(&permission).to_have_accessible_description("Workspace Write, Never Ask");
        let label = permission.locator("span").evaluate(
            "(element) => ({
              textOverflow: getComputedStyle(element).textOverflow,
              clipped: element.scrollWidth > element.clientWidth,
            })",
        );
        assert_eq!(
            label,
            json!({ "textOverflow": "ellipsis", "clipped": true })
        );

        set_agent_list_overrides(page, &json!({}));
    });
}

/// A column without an agent of its own has the project's. While that is Claude, a cell that always speaks Claude's words looks right,
/// so this project has another one.
fn overview_default_agent() {
    on_shared_page(|page| {
        set_project_default_agent(page, "codex");
        let dialog = open_manager(page, "Code Review");
        let permission = dialog.locator(r#"input[data-testid="column-permission-mode"]"#);
        permission.click();
        page.get_by_test_id("column-permission-mode-option-default")
            .click();
        expect(&permission).to_have_value("Ask for approval");

        overview_tab(&dialog).click();
        let chip =
            overview_cell(&dialog, "Code Review", PERMISSIONS).locator(r#"[data-state="changed"]"#);
        expect(&chip).to_have_text("Ask for approval");

        close_manager(page);
        set_project_default_agent(page, "claude");
    });
}

fn no_removal_on_the_overview() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let remove = remove_button(&dialog);
        expect(&remove).to_be_visible();
        overview_tab(&dialog).click();
        expect(&overview_rows(&dialog).first()).to_be_visible();
        expect(&remove).to_have_count(0);
        tab(&dialog, "Code Review").click();
        expect(&remove).to_be_visible();
    });
}

fn save_needs_a_change() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let save = save_button(&dialog);
        expect(&save).to_be_disabled();
        name_field(page).fill("One");
        expect(&save).to_be_enabled();
        // It is about all columns, and not only about the one that is open.
        tab(&dialog, "Testing").click();
        name_field(page).fill("Two");
        expect(&save).to_be_enabled();
    });
}

fn page_keys() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "To Do");
        let to_do = tab(&dialog, "To Do");
        expect(&to_do).to_have_attribute("aria-selected", "true");
        page.press("ControlOrMeta+PageDown");
        expect(&tab(&dialog, "Planning")).to_have_attribute("aria-selected", "true");
        page.press("ControlOrMeta+PageUp");
        expect(&to_do).to_have_attribute("aria-selected", "true");
        // The overview stands above the first column.
        page.press("ControlOrMeta+PageUp");
        expect(&overview_tab(&dialog)).to_have_attribute("aria-selected", "true");
    });
}

fn arrow_keys() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "To Do");
        let to_do = tab(&dialog, "To Do");
        let planning = tab(&dialog, "Planning");
        // The keys work only while something in the rail has the focus, and a click gives it.
        to_do.click();
        expect(&to_do).to_have_attribute("aria-selected", "true");
        page.press("ArrowDown");
        expect(&planning).to_have_attribute("aria-selected", "true");
        page.press("ArrowUp");
        expect(&to_do).to_have_attribute("aria-selected", "true");
        page.press("ArrowUp");
        expect(&overview_tab(&dialog)).to_have_attribute("aria-selected", "true");

        // On a grip the arrows belong to the drag by keyboard, also before one has begun.
        to_do.click();
        planning.locator(GRIP).focus();
        page.press("ArrowDown");
        expect(&to_do).to_have_attribute("aria-selected", "true");
        expect(&planning).to_have_attribute("aria-selected", "false");
    });
}

fn drag_handles() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        expect(&tab(&dialog, "To Do").locator(GRIP)).to_have_count(0);
        expect(&tab(&dialog, "Code Review").locator(GRIP)).to_have_count(1);
    });
}

/// Drags a row of the rail by its grip, this many rows down.
#[track_caller]
fn drag_rail_row_down(page: &Page, column: &str, rows: f64) {
    let row = tab(&manager(page), column);
    let grip = row.locator(GRIP);
    // This waits until it stands still, because the dialog grows as it opens.
    grip.hover();
    let (x, y) = grip.bounding_box().middle();
    let height = row.bounding_box().height;
    page.mouse_down();
    // The drag begins after 5 pixels.
    page.mouse_move_in(x, y + 8.0, 3);
    page.mouse_move_in(x, y + height * rows, 20);
    // The drag library has to see the last move before the button goes up.
    settle_frames(page, 2);
    page.mouse_up();
}

fn drag_reorder() {
    on_shared_page(|page| {
        let dialog = open_manager(page, "Code Review");
        let save = save_button(&dialog);
        let before = rail_order(&dialog);
        // On a busy computer a drop can land where the row was. Save can be pressed as soon as the order is another one.
        let can_save = dialog.locator(r#"[data-testid="board-manager-save"]:not([disabled])"#);
        for _ in 0..3 {
            drag_rail_row_down(page, "Code Review", 2.0);
            if can_save.comes_to_be("visible", 1_000) {
                break;
            }
        }
        poll(|| rail_order(&dialog)).until(|order| *order != before);
        expect(&save).to_be_enabled();
        let after = rail_order(&dialog);

        click_past_drag_swallow(&save, &dialog, "detached");
        dialog.wait_detached(3_000);
        let saved: Vec<String> = page.read(
            "async () => (await window.electronAPI.swimlanes.list())
              .sort((one, other) => one.position - other.position).map((lane) => lane.name)",
            (),
        );
        assert_eq!(saved, after);

        page.evaluate_with(
            "async (names) => {
              const lanes = await window.electronAPI.swimlanes.list();
              await window.electronAPI.swimlanes.reorder(
                names.map((name) => lanes.find((lane) => lane.name === name).id),
              );
            }",
            &before,
        );
        reload_board(page);
    });
}
