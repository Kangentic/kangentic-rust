//! What a project keeps while another one is open, and that nothing of it shows on, or is saved to, the board of the other.
//!
//! Whoever comes back sees the board, its profiles, automations and shortcuts, and the open task at once, from what the page kept. Only
//! then are they read again. What a switch asks the core is also compared with the original in `a_switch_does_what_the_original_did` of
//! the renderer's app crate.
use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::app::{WINDOW, let_it_settle, open_app_after, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Project switch warm cache > detail dialog open in A survives a switch to B and back",
        open_task_comes_back,
    ),
    (
        "Project switch warm cache > each board keeps its own profiles across a switch, and a save after it keeps them all",
        each_keeps_its_own,
    ),
    (
        "Project switch warm cache > a Column Manager opened before the profiles load cannot save over them",
        opened_before_the_profiles,
    ),
    (
        "Project switch warm cache > the Column Manager closes on a project change, and reads and follows the profile list when reopened",
        follows_the_profiles,
    ),
    (
        "Project switch warm cache > a Save still running when the project changes writes to the board it was made on",
        save_while_switching,
    ),
    (
        "Project switch warm cache > a board never shows another board profiles, automations or shortcuts",
        shows_nothing_of_another,
    ),
]);

const ALPHA: &str = "proj-warm-a";
const BETA: &str = "proj-warm-b";
const ALPHA_TASK: &str = "task-warm-a";
const BETA_TASK: &str = "task-warm-b";
const FIRST_COLUMN: &str = "lane-warm-0";
const THIRD_COLUMN: &str = "lane-warm-2";

/// Alpha has two Board Profiles, and Beta has none.
const PROFILES: &str = "window.__mockBoardProfilesByProject = {
  'proj-warm-a': [
    { id: 'profile-upgrade', name: 'Upgrade', columns: {} },
    { id: 'profile-fable', name: 'Fable', columns: {} },
  ],
};";

/// Opens Project Alpha. The scripts run before the mock.
#[track_caller]
fn open(first: &[&str]) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let seed = include_str!("seeds/project_switch_warm_cache.js");
    let page = open_app_after(&how, first, &[seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

/// An automation of this column, for before the mock.
fn automation_on(column: &str) -> String {
    let rows = json!([{
        "swimlane_id": column, "name": "Greet", "type": "send_message", "config": { "message": "Hello" },
    }]);
    format!("window.__mockAutomations = {rows};")
}

/// The tab of the agent in the panel below the board, which is there for the open project only.
fn agent_tab(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"button:has-text("{task}")"#))
}

#[track_caller]
fn expect_agent_tab(page: &Page, task: &str) {
    expect(&agent_tab(page, task))
        .timeout(3_000)
        .to_be_visible();
}

#[track_caller]
fn switch_to_alpha(page: &Page) {
    page.locator(r#"[role="button"]:has-text("Project Alpha")"#)
        .click();
    expect_agent_tab(page, "alpha-task");
}

#[track_caller]
fn switch_to_beta(page: &Page) {
    page.locator(r#"[role="button"]:has-text("Project Beta")"#)
        .click();
    expect_agent_tab(page, "beta-task");
}

/// Opens a project with no click in the sidebar, as a notice does. An open window lies over the sidebar, and a click there closes it.
#[track_caller]
fn open_from_outside(page: &Page, project: &str) {
    page.evaluate_with(
        "(id) => { window.__mockFireProjectAutoOpened(id); }",
        project,
    );
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#)).first()
}

fn task_window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn shortcut(page: &Page) -> Locator {
    task_window(page).get_by_test_id("shortcut-pill-alpha-editor")
}

fn manager(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-dialog")
}

#[track_caller]
fn open_manager(page: &Page) {
    page.get_by_test_id("column-manager-button").click();
    manager(page).wait_visible(3_000);
}

#[track_caller]
fn close_manager(page: &Page) {
    page.press("Escape");
    manager(page).wait_detached(3_000);
}

fn save_button(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-save")
}

fn description(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-description")
}

/// Opens the tab of a column in the Column Manager. The id finds its name, so no name is assumed.
#[track_caller]
fn open_column(page: &Page, column: &str) {
    let name: String = page.read(
        "async (id) => (await window.electronAPI.swimlanes.list()).find((lane) => lane.id === id)?.name ?? ''",
        column,
    );
    assert_ne!(name, "");
    page.get_by_test_id("board-manager-tab")
        .having_text(name)
        .click();
}

fn profile_choice(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-profile-select")
}

fn new_profile(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-profile-new")
}

/// The profiles that can be chosen. The first one is there on every board.
#[track_caller]
fn expect_profiles(page: &Page, names: &[&str]) {
    expect(&profile_choice(page).locator("option")).to_have_texts(names);
}

#[track_caller]
fn add_profile(page: &Page, name: &str) {
    new_profile(page).click();
    page.get_by_test_id("profile-name-input").fill(name);
    page.get_by_test_id("profile-name-confirm").click();
}

#[track_caller]
fn save(page: &Page) {
    save_button(page).click();
    manager(page).wait_detached(3_000);
}

/// The names of the profiles that the core has for a project, whatever the page keeps.
#[track_caller]
fn saved_profiles(page: &Page, project: &str) -> Vec<String> {
    page.read(
        "async (id) => (await window.electronAPI.boardConfig.getBoardProfiles(id)).map((profile) => profile.name)",
        project,
    )
}

/// Gives Project Alpha these profiles in the core, as an agent does. The page does not hear of it.
#[track_caller]
fn write_profiles(page: &Page, profiles: &[(&str, &str)]) {
    page.evaluate_with(
        "([profiles, project]) => window.electronAPI.boardConfig.setBoardProfiles(
          profiles.map(([id, name]) => ({ id, name, columns: {} })), project)",
        (profiles, ALPHA),
    );
}

/// The page reads the profiles of the open project again.
#[track_caller]
fn load_profiles(page: &Page) {
    page.evaluate("() => window.__zustandStores.board.getState().loadBoardProfiles()");
}

/// The names in the three lists that the page keeps for the open board, for where no screen shows them.
#[track_caller]
fn board_lists(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const board = window.__zustandStores.board.getState();
          return {
            profiles: board.boardProfiles.map((profile) => profile.name),
            automations: board.automations.map((automation) => automation.name),
            shortcuts: board.shortcuts.map((shortcut) => shortcut.label),
          };
        }",
    )
}

/// The Column Manager reads the profiles and the automations itself. With no answer it shows only what the switch brought.
#[track_caller]
fn hold_reads(page: &Page) {
    page.evaluate(
        "() => {
          const { automations } = window.electronAPI;
          const { list } = automations;
          window.__restoreAutomationList = () => { automations.list = list; };
          automations.list = () => new Promise(() => {});
          window.__mockHoldBoardProfileReads = true;
        }",
    );
}

#[track_caller]
fn release_reads(page: &Page) {
    page.evaluate(
        "() => {
          window.__restoreAutomationList();
          window.__mockHoldBoardProfileReads = false;
          window.__mockReleaseBoardProfileReads?.();
        }",
    );
}

#[track_caller]
fn release_profiles(page: &Page) {
    page.evaluate("() => { window.__mockReleaseBoardProfileReads?.(); }");
}

#[track_caller]
fn forget_asked(page: &Page) {
    page.evaluate("() => { window.__resetIpcCallCounts(); }");
}

/// How often the page has asked the core for each thing since `forget_asked`. What it did not ask for is not there.
#[track_caller]
fn asked(page: &Page) -> BTreeMap<String, u32> {
    page.read("() => window.__getIpcCallCounts()", ())
}

fn times(asked: &BTreeMap<String, u32>, what: &str) -> u32 {
    asked.get(what).copied().unwrap_or(0)
}

/// Counts from here on how often the page reads the automations.
#[track_caller]
fn count_automation_reads(page: &Page) {
    page.evaluate(
        "() => {
          const { automations } = window.electronAPI;
          const { list } = automations;
          window.__automationReads = 0;
          automations.list = (projectId) => {
            window.__automationReads += 1;
            return list(projectId);
          };
        }",
    );
}

/// Waits until a switch has asked for the automations again.
#[track_caller]
fn wait_for_automation_read(page: &Page) {
    poll(|| page.read::<u32>("() => window.__automationReads", ())).until(|reads| *reads > 0);
}

/// Gives the board a shortcut from the next read on.
#[track_caller]
fn serve_shortcut(page: &Page) {
    page.evaluate(
        "() => {
          window.electronAPI.boardConfig.getShortcuts = async () => [
            { id: 'shortcut-warm', label: 'Alpha editor', command: 'echo ready', source: 'local' },
          ];
        }",
    );
}

/// The next change of a column is made, and its answer waits. So a Save still runs when the project changes.
#[track_caller]
fn hold_next_column_update(page: &Page) {
    page.evaluate(
        "() => {
          const { swimlanes } = window.electronAPI;
          const { update } = swimlanes;
          window.__columnUpdateHeld = false;
          swimlanes.update = async (input, projectId) => {
            swimlanes.update = update;
            const saved = await update(input, projectId);
            await new Promise((resolve) => {
              window.__releaseColumnUpdate = resolve;
              window.__columnUpdateHeld = true;
            });
            return saved;
          };
        }",
    );
}

#[track_caller]
fn wait_for_held_update(page: &Page) {
    poll(|| page.evaluate("() => window.__columnUpdateHeld")).to_be(true);
}

#[track_caller]
fn release_column_update(page: &Page) {
    page.evaluate("() => { window.__releaseColumnUpdate(); }");
}

fn open_task_comes_back() {
    let page = open(&[]);
    let card = card(&page, ALPHA_TASK);
    card.wait_visible(5_000);
    card.click();
    let window = task_window(&page);
    expect(&window).to_be_visible();

    open_from_outside(&page, BETA);
    expect_agent_tab(&page, "beta-task");
    expect(&window).not().timeout(3_000).to_be_visible();

    open_from_outside(&page, ALPHA);
    expect(&window).timeout(3_000).to_be_visible();
    // Its agent ran on all the time, so there is nothing to resume.
    expect(&window.locator(r#"button:has-text("Resume session")"#)).to_have_count(0);
}

fn each_keeps_its_own() {
    let page = open(&[PROFILES, &automation_on(FIRST_COLUMN)]);
    // The first visit of a project writes a setting, after which nothing that was kept counts. So the first way back reads all.
    switch_to_beta(&page);
    switch_to_alpha(&page);
    open_manager(&page);
    expect_profiles(&page, &["Default", "Upgrade", "Fable"]);
    close_manager(&page);

    switch_to_beta(&page);
    open_manager(&page);
    expect(&profile_choice(&page)).to_be_enabled();
    expect_profiles(&page, &["Default"]);
    close_manager(&page);

    shows_what_was_kept(&page);
    says_why_the_profiles_are_off(&page);

    // A profile added after the way back joins the others.
    release_profiles(&page);
    add_profile(&page, "Nightly");
    save(&page);
    poll(|| saved_profiles(&page, ALPHA)).to_be(["Upgrade", "Fable", "Nightly"]);
    assert_eq!(saved_profiles(&page, BETA), Vec::<String>::new());

    fills_an_empty_list(&page);
    shows_a_change_from_meanwhile(&page);
}

/// Alpha shows its profiles before the core has answered.
#[track_caller]
fn shows_what_was_kept(page: &Page) {
    page.evaluate("() => { window.__mockHoldBoardProfileReads = true; }");
    forget_asked(page);
    switch_to_alpha(page);
    open_manager(page);
    expect_profiles(page, &["Default", "Upgrade", "Fable"]);
    // A project of which nothing is kept has its board read first.
    assert_eq!(times(&asked(page), "tasks.list"), 0);
}

#[track_caller]
fn says_why_the_profiles_are_off(page: &Page) {
    let reason = "Profiles haven't loaded yet";
    let tip = page.get_by_role(&Role::of("tooltip"));
    // The dialog still grows, which would take the control from under the pointer.
    let_it_settle(page);
    for control in [profile_choice(page), new_profile(page)] {
        expect(&control).to_be_disabled();
        expect(&control).to_have_accessible_description(reason);
        // The description is there without the mouse, so it does not prove the tip.
        control.hover();
        expect(&tip).to_have_text(reason);
        page.mouse_move(0.0, 0.0);
        expect(&tip).to_have_count(0);
    }
}

/// Alpha was left before its automations were there, so it kept an empty list. The way back has to fill it.
#[track_caller]
fn fills_an_empty_list(page: &Page) {
    let greet = manager(page).get_by_text("Greet");
    page.evaluate(
        "() => {
          const { automations } = window.electronAPI;
          const { list } = automations;
          window.__answerAutomations = () => { automations.list = list; };
          automations.list = async () => [];
        }",
    );
    switch_to_beta(page);
    switch_to_alpha(page);
    open_manager(page);
    open_column(page, FIRST_COLUMN);
    expect(&description(page)).to_be_visible();
    expect(&greet).to_have_count(0);
    close_manager(page);

    switch_to_beta(page);
    page.evaluate("() => { window.__answerAutomations(); }");
    count_automation_reads(page);
    switch_to_alpha(page);
    wait_for_automation_read(page);
    hold_reads(page);
    open_manager(page);
    open_column(page, FIRST_COLUMN);
    expect(&greet.first()).to_be_visible();
    close_manager(page);
    release_reads(page);
}

/// Profiles and a shortcut change while Beta is open. The way back shows them, and reads nothing else.
#[track_caller]
fn shows_a_change_from_meanwhile(page: &Page) {
    switch_to_beta(page);
    write_profiles(page, &[("profile-agent", "Added by an agent")]);
    serve_shortcut(page);
    forget_asked(page);
    count_automation_reads(page);
    switch_to_alpha(page);
    wait_for_automation_read(page);
    settle_frames(page, 2);
    // Read before a window is opened, which asks for things of its own.
    let asked = asked(page);
    for what in [
        "tasks.list",
        "tasks.listArchived",
        "tasks.listArchivedPreview",
        "swimlanes.list",
        "backlog.list",
        "config.get",
        "config.getGlobal",
        "sessions.list",
        "sessions.getUsage",
        "sessions.getActivity",
        "sessions.getActivityReasons",
        "sessions.getEventsCache",
    ] {
        assert_eq!(times(&asked, what), 0, "{what}");
    }
    hold_reads(page);
    open_manager(page);
    expect_profiles(page, &["Default", "Added by an agent"]);
    close_manager(page);
    card(page, ALPHA_TASK).click();
    expect(&shortcut(page)).to_be_visible();
}

fn opened_before_the_profiles() {
    let page = open(&[PROFILES, "window.__mockHoldBoardProfileReads = true;"]);
    open_manager(&page);
    expect(&profile_choice(&page)).to_be_disabled();
    expect(&new_profile(&page)).to_be_disabled();

    release_profiles(&page);
    expect_profiles(&page, &["Default", "Upgrade", "Fable"]);
    add_profile(&page, "Nightly");
    save(&page);
    poll(|| saved_profiles(&page, ALPHA)).to_be(["Upgrade", "Fable", "Nightly"]);
}

fn follows_the_profiles() {
    let page = open(&[PROFILES]);
    open_manager(&page);
    open_from_outside(&page, BETA);
    expect_agent_tab(&page, "beta-task");
    expect(&manager(&page)).to_have_count(0);

    reads_again_after_a_failure(&page);

    // The chosen profile is deleted. The field alone would prove nothing, because a browser shows the first choice when the chosen one is
    // gone. The buttons beside it follow what the app has chosen.
    profile_choice(&page).select_option("profile-fable");
    let delete = page.get_by_test_id("board-manager-profile-delete");
    expect(&delete).to_be_visible();
    write_profiles(&page, &[("profile-upgrade", "Upgrade")]);
    load_profiles(&page);
    expect_profiles(&page, &["Default", "Upgrade"]);
    expect(&delete).to_have_count(0);
    expect(&new_profile(&page)).to_have_text("New profile");

    // An agent writes the list while a new profile is not saved yet.
    add_profile(&page, "Nightly");
    expect_profiles(&page, &["Default", "Upgrade", "Nightly"]);
    write_profiles(
        &page,
        &[
            ("profile-upgrade", "Upgrade"),
            ("profile-agent", "Added by an agent"),
        ],
    );
    load_profiles(&page);
    settle_frames(&page, 2);
    expect_profiles(&page, &["Default", "Upgrade", "Nightly"]);
    // The page did get the list of the agent, which no screen shows now.
    assert_eq!(
        board_lists(&page)["profiles"],
        json!(["Upgrade", "Added by an agent"])
    );
    save(&page);
    poll(|| saved_profiles(&page, ALPHA)).until(|names| names.iter().any(|name| name == "Nightly"));
}

/// The way back to Alpha gets no profiles. Opening the Column Manager reads them again, and it stays open.
#[track_caller]
fn reads_again_after_a_failure(page: &Page) {
    page.evaluate(
        "() => {
          const { boardConfig } = window.electronAPI;
          const { getBoardProfiles } = boardConfig;
          window.__failedProfileReads = 0;
          window.__restoreProfileReads = () => { boardConfig.getBoardProfiles = getBoardProfiles; };
          boardConfig.getBoardProfiles = async () => {
            window.__failedProfileReads += 1;
            throw new Error('profile read failed');
          };
        }",
    );
    open_from_outside(page, ALPHA);
    expect_agent_tab(page, "alpha-task");
    poll(|| page.read::<u32>("() => window.__failedProfileReads", ())).until(|reads| *reads > 0);
    page.evaluate("() => { window.__restoreProfileReads(); }");
    open_manager(page);
    expect(&profile_choice(page)).to_be_enabled();
    expect_profiles(page, &["Default", "Upgrade", "Fable"]);
}

fn save_while_switching() {
    let page = open(&[PROFILES, &automation_on(THIRD_COLUMN)]);
    saves_to_its_own_board(&page);

    // What the Save would still do after the switch is refused, and not done on the new board.
    switch_to_alpha(&page);
    open_manager(&page);
    open_column(&page, THIRD_COLUMN);
    description(&page).fill("Edited again");
    page.get_by_test_id("board-manager-add-column").click();
    expect(&page.get_by_test_id("board-manager-name")).to_have_value("New column");
    hold_next_column_update(&page);
    save_button(&page).click();
    wait_for_held_update(&page);

    open_from_outside(&page, BETA);
    expect_agent_tab(&page, "beta-task");
    release_column_update(&page);
    let refused = "Another project was opened before this column change was saved";
    expect(&page.get_by_text(refused)).to_be_visible();
    let columns: Vec<String> = page.read(
        "async () => (await window.electronAPI.swimlanes.list()).map((lane) => lane.name)",
        (),
    );
    assert!(
        !columns.iter().any(|name| name == "New column"),
        "{columns:?}"
    );
    expect(&page.locator(r#"[data-swimlane-name="New column"]"#)).to_have_count(0);
}

/// The project changes while a Save runs. Its profiles and automations go to Alpha, and the Column Manager of Beta stays open.
#[track_caller]
fn saves_to_its_own_board(page: &Page) {
    page.evaluate(
        "() => {
          const { automations } = window.electronAPI;
          const { replaceForColumn } = automations;
          window.__automationWriteProjects = [];
          automations.replaceForColumn = async (columnId, rows, projectId) => {
            window.__automationWriteProjects.push(projectId);
            return replaceForColumn(columnId, rows, projectId);
          };
        }",
    );
    open_manager(page);
    open_column(page, THIRD_COLUMN);
    description(page).fill("Edited before the switch");
    let switch = page.get_by_test_id("column-automation-enabled");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "false");
    add_profile(page, "Nightly");
    hold_next_column_update(page);
    save_button(page).click();
    wait_for_held_update(page);

    open_from_outside(page, BETA);
    expect_agent_tab(page, "beta-task");
    expect(&manager(page)).to_have_count(0);
    open_manager(page);

    release_column_update(page);
    // The notice comes in the same step in which the old window would have closed the new one.
    expect(&page.get_by_text("Board saved")).to_be_visible();
    expect(&manager(page)).to_be_visible();
    assert_eq!(saved_profiles(page, ALPHA), ["Upgrade", "Fable", "Nightly"]);
    assert_eq!(saved_profiles(page, BETA), Vec::<String>::new());
    let written = page.evaluate("() => window.__automationWriteProjects");
    assert_eq!(written, json!([ALPHA]));
    close_manager(page);
}

fn shows_nothing_of_another() {
    let page = open(&[PROFILES, &automation_on(FIRST_COLUMN)]);
    let lists_of_alpha = json!({
        "profiles": ["Upgrade", "Fable"], "automations": ["Greet"], "shortcuts": ["Alpha editor"],
    });
    serve_shortcut(&page);
    page.evaluate("() => window.__zustandStores.board.getState().loadShortcuts()");
    poll(|| board_lists(&page)).to_be(lists_of_alpha.clone());

    shows_nothing_before_the_answers(&page);

    page.evaluate("() => { window.__restoreShortcuts(); }");
    release_reads(&page);
    switch_to_alpha(&page);
    poll(|| board_lists(&page)).to_be(lists_of_alpha);
    // The open project goes last, so that no other one is left to open.
    page.evaluate_with(
        "async (projects) => {
          for (const project of projects) await window.__zustandStores.project.getState().deleteProject(project);
        }",
        [BETA, ALPHA],
    );
    expect(&agent_tab(&page, "alpha-task")).to_have_count(0);
    let no_lists = json!({ "profiles": [], "automations": [], "shortcuts": [] });
    poll(|| board_lists(&page)).to_be(no_lists);
}

/// The first switch to Beta. The core does not answer, so only the switch itself can have emptied the three lists.
#[track_caller]
fn shows_nothing_before_the_answers(page: &Page) {
    let window = task_window(page);
    let shortcut = shortcut(page);
    card(page, ALPHA_TASK).click();
    expect(&shortcut).to_be_visible();
    page.press("Escape");
    expect(&window).to_have_count(0);

    page.evaluate(
        "() => {
          const { boardConfig } = window.electronAPI;
          const { getShortcuts } = boardConfig;
          window.__restoreShortcuts = () => { boardConfig.getShortcuts = getShortcuts; };
          boardConfig.getShortcuts = () => new Promise(() => {});
        }",
    );
    forget_asked(page);
    hold_reads(page);
    switch_to_beta(page);
    // Nothing was kept of Beta, so its board was read.
    let asked = asked(page);
    assert!(times(&asked, "tasks.list") > 0, "{asked:?}");

    open_manager(page);
    expect_profiles(page, &["Default"]);
    open_column(page, FIRST_COLUMN);
    expect(&description(page)).to_be_visible();
    expect(&manager(page).get_by_text("Greet")).to_have_count(0);
    close_manager(page);
    card(page, BETA_TASK).click();
    expect(&window).to_be_visible();
    expect(&shortcut).to_have_count(0);
    page.press("Escape");
    expect(&window).to_have_count(0);
}
