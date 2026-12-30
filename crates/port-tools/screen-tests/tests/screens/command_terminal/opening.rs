//! The button of the Command Terminal, several terminals and several projects, and what comes back after a restart.
use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::common::{App, Entry, MULTI, RESTORE, Setup, restored_terminal, terminal};
use crate::app::{launch_page, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, Text, pattern};
use crate::steps::set_timeout;
use crate::terminal::ensure_command_terminal;

const ALPHA: (&str, &str) = ("proj-cmd-a", "Project Alpha");
const BETA: (&str, &str) = ("proj-cmd-b", "Project Beta");
const FOREGROUND: (&str, &str) = ("proj-cmd-bg-foreground", "Foreground Project");
const BACKGROUND: (&str, &str) = ("proj-cmd-bg-background", "Background Project");
const RELOADED: &str = "proj-cmd-hard-reload";
/// What the page may take after its start until it has the terminals that run already.
const BOOT: u64 = 8_000;
const SOON: u64 = 3_000;
/// Long enough for an answer that is late to be drawn, if anything drew it.
const LATE: u32 = 20;

fn two_projects() -> Setup {
    Setup {
        projects: vec![ALPHA, BETA],
        ..Setup::of(ALPHA.0, ALPHA.1)
    }
}

/// The project in the background has a terminal in slot-2, and the open one has none.
fn terminal_in_another_project() -> Setup {
    let mut running = terminal("bg-sess-1", "slot-2");
    running["projectId"] = json!(BACKGROUND.0);
    Setup {
        projects: vec![FOREGROUND, BACKGROUND],
        terminals: vec![running],
        ..Setup::of(FOREGROUND.0, FOREGROUND.1)
    }
}

/// The app loads again while two terminals go on, with this layout saved.
fn reloaded(layout: Value) -> Setup {
    let mut second = terminal("hr-sess-2", "slot-2");
    second["commandTerminalBranch"] = json!("feature/two");
    Setup {
        terminals: vec![terminal("hr-sess-1", "slot-1"), second],
        config: json!({ "commandTerminalWorkspace": layout }),
        ..Setup::of(RELOADED, "Hard Reload Project")
    }
}

/// A saved layout with two windows. Each place is x, y, width and height as parts of the room.
fn saved_layout(state: &str, places: [[f64; 4]; 2], tiles: &Value) -> Value {
    let window = |slot: &str, [x, y, w, h]: [f64; 4]| {
        json!({
            "taskId": slot,
            "title": "Command Terminal",
            "geometry": { "x": x, "y": y, "w": w, "h": h },
            "restoreGeometry": null,
            "state": state,
        })
    };
    json!({
        "version": 1,
        "windows": [window("slot-1", places[0]), window("slot-2", places[1])],
        "tileTree": tiles,
        "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
        "focusedTaskId": "slot-1",
    })
}

/// The second terminal is on the left with 0.3 of the width. A new layout has the first one there and two halves, so one that looks like
/// this was taken from what was saved.
fn saved_tiles() -> Value {
    let tiles = json!({
        "kind": "split",
        "direction": "horizontal",
        "children": [{ "kind": "leaf", "taskId": "slot-2" }, { "kind": "leaf", "taskId": "slot-1" }],
        "sizes": [0.3, 0.7],
    });
    saved_layout("tiled", [[0.0, 0.0, 1.0, 1.0]; 2], &tiles)
}

fn icon(app: &App) -> Locator {
    app.page.get_by_test_id("board-command-terminal-icon")
}

/// The sign on the button that the panel is on its way.
fn waiting_sign(app: &App) -> Locator {
    app.page.get_by_test_id("board-command-terminal-opening")
}

fn backdrop(app: &App) -> Locator {
    app.page.get_by_test_id("command-window-backdrop")
}

/// What covers a terminal until its agent is on screen.
fn cover(app: &App) -> Locator {
    app.windows().get_by_test_id("launch-overlay")
}

fn project_row(app: &App, project: (&str, &str)) -> Locator {
    let (_, name) = project;
    app.page
        .locator(&format!(r#"[role="button"]:has-text("{name}")"#))
}

/// Opens a project from the list, and waits until it is the open one.
#[track_caller]
fn switch_to(app: &App, project: (&str, &str)) {
    project_row(app, project).click();
    poll(|| app.open_project()).to_be(Some(project.0.to_owned()));
}

/// Hides the panel by its keys.
#[track_caller]
fn hide_window(app: &App) {
    app.toggle();
    expect(&app.windows()).not().to_be_visible();
}

#[track_caller]
fn open_and_see(app: &App) {
    app.open();
    expect(&app.windows()).to_be_visible();
}

/// The page has a terminal for this project.
#[track_caller]
fn expect_a_terminal(app: &App, project: &str) {
    poll(|| !app.terminals_of(project).is_empty()).to_be(true);
}

#[track_caller]
fn expect_terminals(app: &App, project: &str, count: usize) {
    poll(|| app.terminals_of(project).len()).to_be(count);
}

/// Waits until the page has the one terminal of the project with numbered sessions.
#[track_caller]
fn only_terminal(app: &App) -> Entry {
    expect_terminals(app, MULTI, 1);
    app.terminals_of(MULTI).remove(0)
}

#[track_caller]
fn slots_of(app: &App, project: &str) -> Vec<String> {
    let entries = app.terminals_of(project).into_iter();
    entries.map(|entry| entry.slot).collect()
}

/// Sorted by their names.
#[track_caller]
fn sessions_of(app: &App, project: &str) -> Vec<String> {
    let entries = app.terminals_of(project).into_iter();
    let mut sessions: Vec<String> = entries.map(|entry| entry.session_id).collect();
    sessions.sort();
    sessions
}

/// The core says that a terminal of the numbered project runs in this slot, and which name it has.
#[track_caller]
fn fire_name(app: &App, session: &str, slot: &str, name: &str) {
    app.page.evaluate_with(
        "([projectId, id, slot, name]) => {
          window.__mockFireStatus(id, {
            id, taskId: id, projectId, pid: null, status: 'running', shell: '/bin/bash', cwd: '/mock/project',
            startedAt: new Date().toISOString(), exitCode: null, resuming: false, transient: true,
            commandTerminalSlot: slot, commandTerminalBranch: 'main', commandTerminalLabel: name,
          });
        }",
        [MULTI, session, slot, name],
    );
}

/// The core ends a terminal to start it again in its slot, as when it moves to another account. The page lets go of it.
#[track_caller]
fn end_to_start_again(app: &App, ended: &Entry) {
    let more = json!({ "commandTerminalSlot": ended.slot, "commandTerminalRespawn": true });
    app.fire_removed(MULTI, &ended.session_id, &more);
    expect_terminals(app, MULTI, 0);
}

/// What the page has for a session, or null.
#[track_caller]
fn session_row(app: &App, session: &str) -> Value {
    app.page.evaluate_with(
        "(id) => {
          const row = window.__zustandStores.session.getState().sessions.find((one) => one.id === id);
          return row ? { status: row.status, exitCode: row.exitCode, transient: row.transient === true } : null;
        }",
        session,
    )
}

/// The project whose panel was open, as it is saved for the next start.
#[track_caller]
fn saved_open_project(app: &App) -> Option<String> {
    app.page.read(
        "async () => (await window.electronAPI.config.getGlobal()).commandTerminalOpenProjectId ?? null",
        (),
    )
}

/// The slots from left to right, and the part of the width that the first one has.
#[track_caller]
fn expect_tiles(app: &App, slots: [&str; 2], first: f64) {
    poll(|| app.tiles().map(|tiles| tiles.slots).unwrap_or_default()).to_be(slots);
    let sizes = app.tiles().map(|tiles| tiles.sizes).unwrap_or_default();
    let size = sizes.first().copied().unwrap_or_default();
    assert!((size - first).abs() <= 0.001);
}

/// Whether the panel fades in. One that comes back after a restart does not.
fn fading() -> Text {
    pattern("overlay-backdrop-in", "")
}

pub fn button_with_a_project() {
    let app = Setup::with_agent().launch();
    expect(&app.page.get_by_test_id("board-command-terminal")).to_be_visible();
}

pub fn no_button_without_a_project() {
    let page = launch_page();
    expect(&page.get_by_test_id("welcome-open-project")).to_be_visible();
    expect(&page.get_by_test_id("board-command-terminal"))
        .not()
        .to_be_visible();
}

pub fn icon_shows_an_idle_terminal() {
    let app = Setup::with_agent().launch();
    // The panel at the bottom has the task, and not the Command Terminal.
    expect(&app.page.locator(r#"button:has-text("regular-task")"#)).to_be_visible();
    expect(&app.page.locator(r#"button:has-text("ephemeral-uuid")"#))
        .not()
        .to_be_visible();

    let icon = icon(&app);
    expect(&icon).to_be_visible();
    expect(&icon).to_have_attribute("data-activity", "idle");
    expect(&icon).to_have_attribute("data-mark", "terminal-idle");

    expect(&app.windows()).not().to_be_visible();
    open_and_see(&app);
    expect(&app.page.get_by_test_id("command-bar-label")).to_have_text("Command Terminal 1");
    hide_window(&app);
    expect(&icon)
        .timeout(SOON)
        .to_have_attribute("data-activity", "idle");
}

pub fn menu_items() {
    let app = Setup::with_agent().launch();
    open_and_see(&app);
    app.page.locator(r#"[aria-label="Actions"]"#).click();
    expect(&app.page.locator(r#"button:has-text("Open folder")"#)).to_be_visible();
    expect(&app.page.get_by_role(&Role::named("button", "Commands"))).to_be_visible();
    expect(&app.page.get_by_test_id("command-bar-kebab-stop")).to_be_visible();
}

pub fn maximize_and_hide_keys() {
    let app = Setup::with_agent().launch();
    open_and_see(&app);
    // To maximize is a thing of the panel, which holds all terminals. A terminal has no button for it.
    let of_window = Role::named("button", pattern("maximize", "i"));
    expect(&app.windows().get_by_role(&of_window)).to_have_count(0);
    let button = app.page.get_by_test_id("command-terminal-panel-maximize");
    expect(&button).to_have_accessible_name("Maximize panel");
    expect(&app.panel()).to_have_attribute("data-maximized", "false");

    button.click();
    expect(&app.panel()).to_have_attribute("data-maximized", "true");
    expect(&button).to_have_accessible_name("Restore panel");

    app.page.press("Control+Shift+M");
    expect(&app.panel()).to_have_attribute("data-maximized", "false");

    app.page.press("Control+Shift+W");
    expect(&app.windows()).not().to_be_visible();
    // The terminal goes on.
    expect(&icon(&app))
        .not()
        .timeout(SOON)
        .to_have_attribute("data-activity", "rest");
}

pub fn click_beside_the_panel() {
    let app = Setup::with_agent().launch();
    open_and_see(&app);
    expect(&backdrop(&app)).to_be_visible();
    // The corner is beside the panel. A press that begins or ends on the panel hides nothing.
    backdrop(&app).click_with(Click {
        position: Some((5.0, 5.0)),
        ..Click::default()
    });
    expect(&app.windows()).not().to_be_visible();
    expect(&icon(&app))
        .not()
        .timeout(SOON)
        .to_have_attribute("data-activity", "rest");
}

pub fn survives_a_project_switch() {
    let app = two_projects().launch();
    open_and_see(&app);
    hide_window(&app);
    expect_a_terminal(&app, ALPHA.0);

    project_row(&app, BETA).click();
    expect(&icon(&app)).to_have_attribute("data-activity", "rest");

    project_row(&app, ALPHA).click();
    expect_a_terminal(&app, ALPHA.0);
    open_and_see(&app);
}

pub fn closes_on_a_project_switch() {
    let app = two_projects().launch();
    open_and_see(&app);
    app.switch_behind_panel(BETA.0);
    expect(&app.windows()).not().to_be_visible();
}

pub fn each_project_has_its_own() {
    let app = two_projects().launch();
    open_and_see(&app);
    hide_window(&app);
    expect_a_terminal(&app, ALPHA.0);

    project_row(&app, BETA).click();
    expect(&icon(&app)).to_have_attribute("data-activity", "rest");
    open_and_see(&app);
    hide_window(&app);
    expect_a_terminal(&app, BETA.0);

    // Each one keeps its own on the way there and back.
    project_row(&app, ALPHA).click();
    expect_a_terminal(&app, ALPHA.0);
    project_row(&app, BETA).click();
    expect_a_terminal(&app, BETA.0);
}

pub fn deleting_a_project() {
    let app = two_projects().launch();
    open_and_see(&app);
    hide_window(&app);
    expect_a_terminal(&app, ALPHA.0);

    project_row(&app, BETA).click();
    expect(&icon(&app)).to_have_attribute("data-activity", "rest");

    project_row(&app, ALPHA).right_click();
    app.page.locator(r#"button:has-text("Delete")"#).click();
    // The question has a button of that name too.
    app.page
        .locator(r#"button:has-text("Delete"):not([disabled])"#)
        .last()
        .click();
    expect(&project_row(&app, ALPHA)).not().to_be_visible();
}

pub fn toolbar_opens_and_rail_hides() {
    let app = Setup::numbered().launch();
    let page = &app.page;
    let add = page.get_by_test_id("command-terminal-new");
    expect(&icon(&app)).to_have_attribute("data-plus", "false");
    expect(&add).to_have_count(0);

    page.get_by_test_id("board-command-terminal").click();
    ensure_command_terminal(page);
    app.expect_windows(1);
    // One more terminal starts from the head of the rail alone. The header and the title bar have nothing for it.
    expect(&add).to_have_count(1);
    let header = page.get_by_test_id("command-terminal-panel-header");
    expect(&header.get_by_test_id("command-terminal-new")).to_have_count(0);
    let in_title_bar = page
        .get_by_test_id("titlebar-actions")
        .get_by_role(&Role::named("button", "Command Terminal"));
    expect(&in_title_bar).to_have_count(0);
    let rail = page.get_by_test_id("command-terminal-rail");
    let add_in_rail = rail.get_by_test_id("command-terminal-new");
    expect(&add_in_rail).to_have_text("Add terminal");
    assert!(add_in_rail.bounding_box().y - rail.bounding_box().y < 24.0);
    expect(&icon(&app)).to_have_attribute("data-plus", "false");

    // The panel lies over the toolbar, so the rail of the app hides it, also when it is maximized.
    page.get_by_test_id("command-terminal-panel-maximize")
        .click();
    page.get_by_test_id("app-rail-command-terminal").click();
    app.expect_windows(0);
    expect(&add).to_have_count(0);
}

pub fn titles() {
    let app = Setup::numbered().launch();
    app.open_terminals(2);
    expect_terminals(&app, MULTI, 2);
    let first = app.window_in("slot-1").get_by_test_id("command-bar-label");
    let second = app.window_in("slot-2").get_by_test_id("command-bar-label");
    expect(&first).to_have_text("Command Terminal 1");
    expect(&second).to_have_text("Command Terminal 2");

    // Only the number tells two terminals apart. The order of the windows does not matter here.
    let labels = app.page.get_by_test_id("command-bar-label");
    let mut titles = labels.all_text_contents();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles.iter().collect::<BTreeSet<_>>().len(), 2);
    titles.sort();
    assert_eq!(titles, ["Command Terminal 1", "Command Terminal 2"]);

    // The core names a terminal after what it was asked first. The other one keeps its number.
    let entry = in_slot_one(&app);
    fire_name(&app, &entry.session_id, "slot-1", "Fix the login redirect");
    expect(&first)
        .timeout(SOON)
        .to_have_text("Fix the login redirect");
    expect(&second).to_have_text("Command Terminal 2");
}

/// The terminal in slot-1 of the numbered project.
#[track_caller]
fn in_slot_one(app: &App) -> Entry {
    let mut entries = app.terminals_of(MULTI).into_iter();
    entries
        .find(|entry| entry.slot == "slot-1")
        .expect("slot-1 has a terminal")
}

pub fn stopping_one_of_two() {
    let app = Setup::numbered().launch();
    app.open_terminals(2);
    app.windows()
        .first()
        .get_by_test_id("command-bar-terminate-button")
        .click();
    app.expect_windows(1);
    expect(&app.windows().first()).to_be_visible();
}

pub fn stopping_the_last() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    // A terminal that just started has no activity. With one, the way back to `rest` is a change.
    let only = only_terminal(&app);
    app.page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().updateActivity(id, 'idle'); }",
        &only.session_id,
    );
    expect(&icon(&app)).to_have_attribute("data-activity", "idle");

    app.page
        .get_by_test_id("command-bar-terminate-button")
        .click();
    app.expect_windows(0);
    expect(&backdrop(&app)).not().timeout(SOON).to_be_visible();
    expect(&app.page.get_by_test_id("command-terminal-new")).to_have_count(0);
    expect(&icon(&app)).to_have_attribute("data-activity", "rest");
}

pub fn ended_by_the_core() {
    let app = Setup::numbered().launch();
    app.open_terminals(2);
    expect_terminals(&app, MULTI, 2);
    let ended = in_slot_one(&app);
    app.end_from_outside(MULTI, &ended.session_id, "slot-1");

    app.expect_windows(1);
    assert_eq!(app.window_slots(), ["slot-2"]);
    assert_eq!(slots_of(&app, MULTI), ["slot-2"]);
}

pub fn ended_to_start_again() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    let moving = only_terminal(&app);
    end_to_start_again(&app, &moving);
    app.expect_windows(1);

    fire_name(&app, "moved-terminal", &moving.slot, "Moved terminal");
    poll(|| sessions_of(&app, MULTI)).to_be(["moved-terminal"]);
    app.expect_windows(1);
    assert_eq!(app.window_slots(), [moving.slot]);
}

/// The window waits 60 seconds for the next terminal of its slot, which never comes when its start is refused.
pub fn next_terminal_never_comes() {
    let app = Setup {
        has_clock: true,
        ..Setup::numbered()
    }
    .launch();
    app.open_with(1);
    let moving = only_terminal(&app);
    end_to_start_again(&app, &moving);
    app.expect_windows(1);

    app.page.fast_forward(55_000);
    app.expect_windows(1);
    app.page.fast_forward(10_000);
    app.expect_windows(0);
}

pub fn next_terminal_comes_in_time() {
    let app = Setup {
        has_clock: true,
        ..Setup::numbered()
    }
    .launch();
    app.open_with(1);
    let moving = only_terminal(&app);
    end_to_start_again(&app, &moving);

    app.page.fast_forward(30_000);
    fire_name(&app, "moved-before-timeout", &moving.slot, "Moved terminal");
    poll(|| sessions_of(&app, MULTI)).to_be(["moved-before-timeout"]);

    // The 60 seconds are over now. Nobody counts them any longer.
    app.page.fast_forward(60_000);
    app.expect_windows(1);
    assert_eq!(app.window_slots(), [moving.slot]);
}

pub fn last_one_ended_by_the_core() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    let only = only_terminal(&app);
    app.fire_removed(MULTI, &only.session_id, &json!({}));
    app.expect_windows(0);
    expect(&backdrop(&app)).not().timeout(SOON).to_be_visible();
}

pub fn exit_before_the_removal() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    let ended = only_terminal(&app);
    let session = ended.session_id.as_str();
    assert_eq!(
        session_row(&app, session),
        json!({ "status": "running", "exitCode": null, "transient": true })
    );

    // The core says first that the program is gone. The slot is kept, because the second message has to find its window by it.
    app.page.evaluate_with(
        "([projectId, id]) => { window.__mockFireExit(id, 1, projectId, false); }",
        [MULTI, session],
    );
    assert_eq!(app.sessions_by_slot(MULTI), json!({ "slot-1": session }));
    assert_eq!(app.window_slots(), ["slot-1"]);
    app.expect_windows(1);
    assert_eq!(
        session_row(&app, session),
        json!({ "status": "exited", "exitCode": 1, "transient": true })
    );

    app.end_from_outside(MULTI, session, "slot-1");
    app.expect_windows(0);
    assert_eq!(app.window_slots(), [""; 0]);
    assert_eq!(app.terminals_of(MULTI), Vec::<Entry>::new());
    poll(|| session_row(&app, session)).to_be(Value::Null);
}

pub fn removal_in_another_project() {
    let app = terminal_in_another_project().launch();
    poll(|| app.sessions_by_slot(BACKGROUND.0))
        .timeout(BOOT)
        .to_be(json!({ "slot-2": "bg-sess-1" }));

    // Two windows, so that the open project has one in the same slot, which the message could close by mistake.
    app.open_terminals(2);
    expect_terminals(&app, FOREGROUND.0, 2);
    let before = app.sessions_by_slot(FOREGROUND.0);
    let mut slots = slots_of(&app, FOREGROUND.0);
    slots.sort();
    assert_eq!(slots, ["slot-1", "slot-2"]);
    assert!(!sessions_of(&app, FOREGROUND.0).contains(&"bg-sess-1".to_owned()));

    app.end_from_outside(BACKGROUND.0, "bg-sess-1", "slot-2");
    poll(|| app.sessions_by_slot(BACKGROUND.0)).to_be(json!({}));
    assert_eq!(app.window_slots(), ["slot-1", "slot-2"]);
    app.expect_windows(2);
    assert_eq!(app.sessions_by_slot(FOREGROUND.0), before);
}

pub fn removal_while_stopping() {
    let app = Setup::numbered().launch();
    app.open_terminals(2);
    // The core says that the terminal is gone before it has answered the Stop.
    app.page.evaluate_with(
        "(projectId) => {
          window.electronAPI.sessions.killTransient = async (id) => {
            window.__mockFireRemoved(id, { id, projectId, transient: true }, projectId);
          };
        }",
        MULTI,
    );
    app.windows()
        .first()
        .get_by_test_id("command-bar-terminate-button")
        .click();
    app.expect_windows(1);
    poll(|| app.window_slots().len()).timeout(2_000).to_be(1);
}

pub fn skips_a_held_slot() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    app.run_unseen(MULTI, "phone-started-terminal", "slot-2");
    app.add_terminal(2);
    assert_eq!(app.window_slots(), ["slot-1", "slot-3"]);
}

/// The core counts every terminal that runs, and those of a phone have no window here.
pub fn slots_filled_from_a_phone() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    let add = app.page.get_by_test_id("command-terminal-new");
    expect(&add).to_be_enabled();

    let from_phone = [
        ("phone-started-terminal-2", "slot-2"),
        ("phone-started-terminal-3", "slot-3"),
        ("phone-started-terminal-4", "slot-4"),
    ];
    for (session, slot) in from_phone {
        app.run_unseen(MULTI, session, slot);
    }
    poll(|| {
        app.running_among(&from_phone.map(|(session, _)| session))
            .len()
    })
    .to_be(3);
    expect(&add).timeout(SOON).to_be_disabled();
    app.expect_windows(1);

    app.end_from_outside(MULTI, "phone-started-terminal-3", "slot-3");
    expect(&add).timeout(SOON).to_be_enabled();
}

pub fn four_are_the_most() {
    let app = Setup::numbered().launch();
    app.open_with(1);
    let add = app.page.get_by_test_id("command-terminal-new");
    expect(&add).to_be_enabled();
    for count in 2..=4 {
        app.add_terminal(count);
    }
    app.expect_windows(4);
    expect(&add).timeout(SOON).to_be_disabled();
    expect(&add).to_have_accessible_description("Stop one of the four to add another");
}

pub fn place_holds_for_all_projects() {
    let app = two_projects().launch();
    app.open_terminals(2);
    let before = app.panel_area();
    app.drag_panel(-300.0, 50.0);
    poll(|| app.panel_area().x)
        .timeout(SOON)
        .until(|x| *x < before.x - 250.0);
    let for_two = app.panel_area();

    // One terminal in the other project is at the place for one.
    app.hide();
    switch_to(&app, BETA);
    app.open_with(1);
    assert!((app.panel_area().x - for_two.x).abs() > 250.0);

    // Two are where the first project had its two.
    app.add_terminal(2);
    poll(|| (app.panel_area().x - for_two.x).abs())
        .timeout(SOON)
        .until(|apart| *apart <= 3.0);
    let there = app.panel_area();
    assert!((there.y - for_two.y).abs() <= 3.0);
    assert!((there.width - for_two.width).abs() <= 3.0);
    assert!((there.height - for_two.height).abs() <= 3.0);
}

pub fn returning_to_a_project() {
    set_timeout(30_000);
    let app = two_projects().launch();
    app.open_terminals(2);
    expect_terminals(&app, ALPHA.0, 2);
    let of_alpha = sessions_of(&app, ALPHA.0);

    // The other project gets one new terminal, however many windows there were.
    app.hide();
    switch_to(&app, BETA);
    app.open_with(1);
    poll(|| app.starts_in(BETA.0)).to_be(1);
    expect_terminals(&app, BETA.0, 1);

    // Those of the first project go on.
    let sessions = sessions_of(&app, ALPHA.0);
    assert_eq!(sessions.len(), 2);
    let ids: Vec<&str> = sessions.iter().map(String::as_str).collect();
    let mut running = app.running_among(&ids);
    running.sort();
    assert_eq!(running, sessions);

    let windows = app.window_slots();
    assert_eq!(windows.len(), 1);
    assert!(slots_of(&app, BETA.0).contains(&windows[0]));
    assert_eq!(app.starts_in(BETA.0), 1);
    hide_window(&app);

    // Back there, both windows show the terminals from before.
    switch_to(&app, ALPHA);
    app.open_with(2);
    poll(|| app.window_slots()).to_be(["slot-1", "slot-2"]);
    poll(|| sessions_of(&app, ALPHA.0)).to_be(of_alpha);
    assert_eq!(app.starts_in(ALPHA.0), 2);
}

/// Every project has a slot-1, and what is shown in one of them must not be shown in the other.
pub fn changes_of_one_project() {
    set_timeout(45_000);
    let app = two_projects().launch();
    let show_changes = app.page.get_by_text_exactly("Show changes");
    let open_menu = || {
        let windows = app.window_ids();
        assert_eq!(windows.keys().collect::<Vec<_>>(), ["slot-1"]);
        app.page
            .get_by_test_id(&format!("window-frame-{}", windows["slot-1"]))
            .get_by_role(&Role::exactly("button", "Actions"))
            .click();
    };

    switch_to(&app, BETA);
    app.open_with(1);
    poll(|| slots_of(&app, BETA.0)).to_be(["slot-1"]);
    app.hide();

    switch_to(&app, ALPHA);
    app.open_with(1);
    poll(|| slots_of(&app, ALPHA.0)).to_be(["slot-1"]);
    open_menu();
    show_changes.click();
    poll(|| app.shown_changes().len()).timeout(SOON).to_be(1);
    let of_alpha = app.shown_changes();
    app.hide();

    switch_to(&app, BETA);
    app.open_with(1);
    open_menu();
    expect(&show_changes).to_be_visible();
    assert_eq!(app.shown_changes(), of_alpha);
    assert_eq!(app.starts_in(BETA.0), 1);
}

pub fn saved_layout_without_terminals() {
    const PROJECT: &str = "proj-cmd-restart";
    let app = Setup {
        config: json!({ "commandTerminalWorkspace": saved_tiles() }),
        ..Setup::of(PROJECT, "Restart Project")
    }
    .launch();
    // The two windows are known before the panel opens, so one window means that the other was left out.
    poll(|| {
        app.page.evaluate(
            "() => window.__zustandStores.config.getState().globalConfig.commandTerminalWorkspace?.windows?.length ?? 0",
        )
    })
    .to_be(2);
    app.open_with(1);
    poll(|| app.starts_in(PROJECT)).to_be(1);
}

pub fn reload_with_running_terminals() {
    let app = reloaded(saved_tiles()).launch();
    poll(|| app.terminals_of(RELOADED).len())
        .timeout(BOOT)
        .to_be(2);
    // Each one is in the slot that the core has for it, with its branch. The number alone would not show two that were swapped.
    assert_eq!(
        app.sessions_by_slot(RELOADED),
        json!({ "slot-1": "hr-sess-1", "slot-2": "hr-sess-2" })
    );
    let mut entries = app.terminals_of(RELOADED);
    entries.sort_by(|first, second| first.slot.cmp(&second.slot));
    let branches: Vec<_> = entries
        .iter()
        .map(|entry| entry.branch.as_deref())
        .collect();
    assert_eq!(branches, [Some("main"), Some("feature/two")]);

    app.open_with(2);
    assert_eq!(app.starts_in(RELOADED), 0);
    expect_tiles(&app, ["slot-2", "slot-1"], 0.3);
}

/// Settings from before the panel hold windows that float. The panel tiles them.
pub fn saved_floating_windows() {
    let places = [[0.1, 0.1, 0.4, 0.6], [0.5, 0.1, 0.4, 0.6]];
    let app = reloaded(saved_layout("floating", places, &Value::Null)).launch();
    poll(|| app.terminals_of(RELOADED).len())
        .timeout(BOOT)
        .to_be(2);
    app.open_with(2);
    expect_tiles(&app, ["slot-1", "slot-2"], 0.5);
    assert_eq!(app.starts_in(RELOADED), 0);
}

/// The ids sort the other way round than the slots, and slot-1 is free. So a place in a sorted list gives a wrong slot for both.
pub fn survivors_keep_their_slots() {
    const PROJECT: &str = "proj-cmd-slot-mismatch";
    let app = Setup {
        terminals: vec![terminal("sm-zzz", "slot-2"), terminal("sm-aaa", "slot-3")],
        ..Setup::of(PROJECT, "Slot Mismatch Project")
    }
    .launch();
    poll(|| app.sessions_by_slot(PROJECT))
        .timeout(BOOT)
        .to_be(json!({ "slot-2": "sm-zzz", "slot-3": "sm-aaa" }));
    app.open_with(2);
    poll(|| app.window_slots()).to_be(["slot-2", "slot-3"]);
    assert_eq!(app.starts_in(PROJECT), 0);
}

pub fn survivor_beside_a_new_terminal() {
    const PROJECT: &str = "proj-cmd-orphan-race";
    let app = Setup::of(PROJECT, "Orphan Race Project").launch();
    app.open_with(1);
    expect_terminals(&app, PROJECT, 1);
    hide_window(&app);

    // The core had one more all the time, in the slot that the new one took.
    app.run_unseen(PROJECT, "orphaned-pty", "slot-1");
    poll(|| app.running_among(&["orphaned-pty"]).len()).to_be(1);
    // The new one keeps the slot, and the other gets another.
    expect_terminals(&app, PROJECT, 2);
    assert!(sessions_of(&app, PROJECT).contains(&"orphaned-pty".to_owned()));

    // The list of projects counts both, so both need a window.
    app.open_with(2);
    assert_eq!(count_in_sidebar(&app, PROJECT), "2");
    assert_eq!(app.starts_in(PROJECT), 1);
}

/// The number of terminals beside a project in the list. It is not there for none.
#[track_caller]
fn count_in_sidebar(app: &App, project: &str) -> String {
    let count = app
        .page
        .get_by_test_id(&format!("project-terminals-{project}"));
    if count.count() == 0 {
        return "0".to_owned();
    }
    count
        .first()
        .get_attribute("data-count")
        .expect("it says how many")
}

/// The page has lost which terminal belongs to the slot, and the core still runs one. To start another would leave that one without a
/// window.
pub fn window_takes_the_running_terminal() {
    const PROJECT: &str = "proj-cmd-adopt";
    let app = Setup {
        terminals: vec![terminal("ad-sess-1", "slot-1")],
        ..Setup::of(PROJECT, "Adopt Project")
    }
    .launch();
    poll(|| app.terminals_of(PROJECT).len())
        .timeout(BOOT)
        .to_be(1);

    app.page
        .evaluate("() => { window.__zustandStores.session.setState({ transientSessions: {} }); }");
    app.open_with(1);
    poll(|| app.sessions_by_slot(PROJECT)).to_be(json!({ "slot-1": "ad-sess-1" }));
    assert_eq!(app.starts_in(PROJECT), 0);
}

pub fn survivor_in_another_project() {
    let app = terminal_in_another_project().launch();
    // The page has it while the other project is still the open one.
    poll(|| app.sessions_by_slot(BACKGROUND.0))
        .timeout(BOOT)
        .to_be(json!({ "slot-2": "bg-sess-1" }));

    switch_to(&app, BACKGROUND);
    app.open_with(1);
    poll(|| app.window_slots()).to_be(["slot-2"]);
    assert_eq!(app.starts_in(BACKGROUND.0), 0);
}

pub fn opened_during_the_restore() {
    let app = Setup {
        is_restore_held: true,
        ..Setup::restored(Vec::new())
    }
    .launch();
    // An empty panel would offer a start in the slot that the core is about to fill. The second press starts no second wait.
    app.toggle();
    app.toggle();
    app.expect_windows(0);
    assert_eq!(app.starts_in(RESTORE), 0);

    expect(&waiting_sign(&app)).to_be_visible();
    let button = app.page.get_by_test_id("board-command-terminal");
    expect(&button).to_have_attribute("aria-busy", "true");
    expect(&button).to_have_accessible_description("Resuming terminals...");

    app.run_unseen(RESTORE, "restored-1", "slot-1");
    app.release_restore();
    app.expect_windows(1);
    expect(&waiting_sign(&app)).to_have_count(0);
    poll(|| app.sessions_by_slot(RESTORE)).to_be(json!({ "slot-1": "restored-1" }));
    assert_eq!(app.starts_in(RESTORE), 0);
}

pub fn no_spinner() {
    let app = Setup::restored(vec![restored_terminal("restored-1", "slot-1")]).launch();
    app.page.evaluate(
        "() => {
          window.__sawSign = false;
          new MutationObserver(() => {
            if (document.querySelector('[data-testid=\"board-command-terminal-opening\"]')) window.__sawSign = true;
          }).observe(document.body, { childList: true, subtree: true });
        }",
    );
    app.open_with(1);
    assert_eq!(app.page.evaluate("() => window.__sawSign"), false);
}

/// It waits because too many agents run. There is nothing to show yet, and a new start would be refused.
pub fn queued_terminal() {
    let mut queued = resumed("queued-1", "slot-2");
    queued["status"] = json!("queued");
    let app = Setup::restored(vec![queued]).launch();
    poll(|| app.sessions_by_slot(RESTORE))
        .timeout(BOOT)
        .to_be(json!({ "slot-2": "queued-1" }));

    app.open_with(1);
    poll(|| app.window_slots()).to_be(["slot-2"]);
    expect(&cover(&app)).to_be_visible();
    assert_eq!(app.starts_in(RESTORE), 0);
}

/// A terminal whose conversation goes on after the restart.
fn resumed(id: &str, slot: &str) -> Value {
    let mut terminal = restored_terminal(id, slot);
    terminal["resuming"] = json!(true);
    terminal
}

pub fn resumed_terminal_is_covered() {
    let app = Setup::restored(vec![resumed("resumed-1", "slot-1")]).launch();
    app.open_with(1);
    expect(&cover(&app)).to_be_visible();
    expect(&cover(&app)).to_contain_text("Resuming conversation");
    assert_eq!(app.starts_in(RESTORE), 0);
}

/// The panel was open when the app ended.
fn was_open(terminals: Vec<Value>) -> Setup {
    Setup {
        config: json!({ "commandTerminalOpenProjectId": RESTORE }),
        ..Setup::restored(terminals)
    }
}

pub fn reopens_after_a_restart() {
    let app = was_open(vec![
        restored_terminal("restored-1", "slot-1"),
        restored_terminal("restored-2", "slot-2"),
    ])
    .launch();
    expect(&app.windows()).timeout(BOOT).to_have_count(2);
    expect(&backdrop(&app)).not().to_have_class(fading());
    assert_eq!(app.starts_in(RESTORE), 0);
    assert_eq!(saved_open_project(&app).as_deref(), Some(RESTORE));

    app.hide();
    app.toggle();
    expect(&backdrop(&app)).to_have_class(fading());
}

pub fn nothing_came_back() {
    let app = was_open(Vec::new()).launch();
    poll(|| saved_open_project(&app))
        .timeout(BOOT)
        .to_be(None::<String>);
    app.expect_windows(0);
    assert_eq!(app.starts_in(RESTORE), 0);
}

pub fn records_where_it_shows() {
    let app = Setup::restored(vec![restored_terminal("restored-1", "slot-1")]).launch();
    assert_eq!(saved_open_project(&app), None);
    app.open_with(1);
    poll(|| saved_open_project(&app)).to_be(Some(RESTORE.to_owned()));
    app.hide();
    poll(|| saved_open_project(&app)).to_be(None::<String>);
}

/// Presses the keys of the panel while the core still brings terminals back, and waits until the button says so.
#[track_caller]
fn wait_for_the_restore() -> App {
    let app = Setup {
        is_restore_held: true,
        ..two_projects()
    }
    .launch();
    app.toggle();
    expect(&waiting_sign(&app)).to_be_visible();
    app
}

/// Gives up the panel that is still on its way. The sign goes at once, and not with the core's answer.
#[track_caller]
fn give_up_opening(app: &App) {
    app.page
        .evaluate("() => { window.__zustandStores.session.getState().requestHideCommandBar(); }");
    expect(&waiting_sign(app)).timeout(SOON).to_have_count(0);
}

/// The core's answer comes now, and has the time to do something.
#[track_caller]
fn answer_late(app: &App) {
    app.release_restore();
    settle_frames(&app.page, LATE);
}

/// The panel is not there, and nobody wants it.
#[track_caller]
fn expect_no_panel(app: &App) {
    expect(&app.page.get_by_test_id("command-terminal-layer")).to_have_count(0);
    assert!(!app.is_panel_wanted());
}

pub fn hidden_while_it_waits() {
    let app = wait_for_the_restore();
    give_up_opening(&app);
    expect(&app.page.get_by_test_id("board-command-terminal"))
        .not()
        .to_have_attribute("aria-busy", "true");

    answer_late(&app);
    expect_no_panel(&app);
    app.expect_windows(0);
    expect(&waiting_sign(&app)).to_have_count(0);
    assert_eq!(app.starts_in(ALPHA.0), 0);
}

pub fn project_switch_while_it_waits() {
    let app = wait_for_the_restore();
    switch_to(&app, BETA);
    expect(&waiting_sign(&app)).timeout(SOON).to_have_count(0);

    answer_late(&app);
    expect_no_panel(&app);
    app.expect_windows(0);
    assert_eq!(app.starts_in(ALPHA.0), 0);
    assert_eq!(app.starts_in(BETA.0), 0);
}

pub fn back_before_the_answer() {
    let app = wait_for_the_restore();
    switch_to(&app, BETA);
    switch_to(&app, ALPHA);
    // The press was given up on the way out, so the answer belongs to nobody.
    answer_late(&app);
    expect_no_panel(&app);
    assert_eq!(app.starts_in(ALPHA.0), 0);
}

pub fn pressed_again_while_it_waits() {
    let app = wait_for_the_restore();
    count_panels(&app);
    give_up_opening(&app);
    app.toggle();
    expect(&waiting_sign(&app)).to_be_visible();

    app.release_restore();
    expect(&app.page.get_by_test_id("command-terminal-start-new")).to_be_visible();
    settle_frames(&app.page, LATE);
    // Both presses get their answer, and only the second one may show the panel.
    assert_eq!(app.page.evaluate("() => window.__panelsDrawn"), 1);
    expect(&waiting_sign(&app)).to_have_count(0);
    assert_eq!(app.starts_in(ALPHA.0), 0);
}

/// Counts from now on how often a panel comes into the page, by itself or inside of something else. One change can bring it in with what is
/// around it, and is then told twice, so each element counts once for each time.
#[track_caller]
fn count_panels(app: &App) {
    app.page.evaluate(
        "() => {
          const panel = '[data-testid=\"command-terminal-layer\"]';
          window.__panelsDrawn = 0;
          new MutationObserver((changes) => {
            const drawn = new Set();
            for (const added of changes.flatMap((change) => [...change.addedNodes])) {
              if (!(added instanceof Element)) continue;
              if (added.matches(panel)) drawn.add(added);
              added.querySelectorAll(panel).forEach((inner) => drawn.add(inner));
            }
            window.__panelsDrawn += drawn.size;
          }).observe(document.body, { childList: true, subtree: true });
        }",
    );
}

pub fn own_window_opens_while_it_waits() {
    let app = wait_for_the_restore();
    app.fire_other_windows(&[&format!("command-terminal:{}", ALPHA.0)]);
    answer_late(&app);
    expect_no_panel(&app);
    expect(&waiting_sign(&app)).to_have_count(0);
    assert_eq!(app.starts_in(ALPHA.0), 0);
}

/// A panel that comes back after a restart does not fade in. The next one that a user opens does, also when the first never came.
pub fn dropped_reopen() {
    let mut setup = was_open(vec![restored_terminal("restored-1", "slot-1")]);
    // The app waits once before it opens the panel again, and once while it opens. The second one never ends, so it can be given up.
    setup.after.push(
        "(() => {
          let waits = 0;
          window.electronAPI.sessions.waitForCommandTerminalRestore = () => {
            waits += 1;
            return waits === 2 ? new Promise(() => {}) : Promise.resolve();
          };
        })();"
            .to_owned(),
    );
    let app = setup.launch();
    expect(&waiting_sign(&app)).timeout(BOOT).to_be_visible();
    app.expect_windows(0);
    give_up_opening(&app);

    app.open_with(1);
    expect(&backdrop(&app)).to_have_class(fading());
    assert_eq!(app.starts_in(RESTORE), 0);
}

pub fn resumed_agent_on_screen() {
    // It draws a real terminal, which is slow without a graphics card.
    set_timeout(45_000);
    let app = Setup::restored(vec![resumed("resumed-1", "slot-1")]).launch();
    poll(|| app.sessions_by_slot(RESTORE))
        .timeout(BOOT)
        .to_be(json!({ "slot-1": "resumed-1" }));

    // The core has seen the agent on screen, and the page knows it. It still does after it has asked the core again.
    app.page.evaluate(
        "async () => {
          window.__mockFirstOutputSessions = { 'resumed-1': true };
          const { session } = window.__zustandStores;
          session.setState({ sessionFirstOutput: { ...session.getState().sessionFirstOutput, 'resumed-1': true } });
          await session.getState().syncSessions();
        }",
    );
    poll(|| {
        app.page.evaluate(
            "() => window.__zustandStores.session.getState().sessionFirstOutput['resumed-1'] === true",
        )
    })
    .to_be(true);

    app.open_with(1);
    settle_frames(&app.page, 3);
    expect(&cover(&app)).to_have_count(0);

    // The window decided that when it opened, and keeps to it.
    app.page
        .evaluate("() => { window.__zustandStores.session.setState({ sessionFirstOutput: {} }); }");
    settle_frames(&app.page, 3);
    expect(&cover(&app)).to_have_count(0);
    assert_eq!(app.starts_in(RESTORE), 0);
}

pub fn reopen_with_its_own_window() {
    let mut setup = was_open(vec![restored_terminal("restored-1", "slot-1")]);
    setup.after.push(format!(
        "window.__mockFirePopOutChanged(['command-terminal:{RESTORE}']);"
    ));
    let app = setup.launch();
    // The panel is in a window of its own, so to open it again only brings that one to the front.
    poll(|| {
        app.page.read::<usize>(
            "() => window.__mockPopOut.getCalls().filter((call) => call.type === 'focus').length",
            (),
        )
    })
    .timeout(10_000)
    .until(|count| *count > 0);
    expect(&app.page.get_by_test_id("command-terminal-layer")).to_have_count(0);

    // That window closes, and the panel comes to the app. That is not a restart.
    app.fire_other_windows(&[]);
    app.expect_windows(1);
    expect(&backdrop(&app)).to_have_class(fading());
    assert_eq!(app.starts_in(RESTORE), 0);
}
