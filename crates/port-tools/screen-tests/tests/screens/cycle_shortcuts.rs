//! The keys that go from terminal to terminal. Ctrl+Tab goes through those of this project, Ctrl+Shift+Tab through those of all
//! projects, and Ctrl+` through the projects. A terminal is a running agent of the board, or one of the Command Terminal.
//!
//! The orders have tests of their own. These look at where a press lands: the tab, the window or the panel that has the keyboard.
//! There are three projects, in this order: A with two agents and a Command Terminal, B with one agent, C with only a Command
//! Terminal. None has a saved layout, so a switch to B or C takes the short way through the restore.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{fill, mark_first_output, open_app, run_id, settle_frames, written_to_session};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Ctrl+Tab walks the agents, then the Command Terminal, wraps, and sends the terminal no Tab",
        walks_agents,
    ),
    (
        "a held Ctrl+Shift+Tab cycles once and its repeats never reach the terminal it landed on",
        held_keys,
    ),
    ("Ctrl+Tab focuses an agent's open task window", open_window),
    (
        "from Backlog Ctrl+Tab returns to the board, and with the panel hidden it opens the agent's window",
        from_backlog,
    ),
    (
        "Ctrl+Shift+Tab crosses into the next project and lands on its agent, then its Command Terminal",
        next_project,
    ),
    (
        "Ctrl+` and Ctrl+Shift+` walk the projects in sidebar order and wrap",
        walks_projects,
    ),
    (
        "under the Agent Monitor, a cycle key aimed at a terminal is swallowed, never typed into it",
        under_monitor,
    ),
    (
        "with a dialog open the cycle keys pass through and change nothing",
        with_dialog,
    ),
    (
        "a second Ctrl+Shift+Tab, pressed while the first project switch is still landing, steps on from the switch target",
        second_press,
    ),
    (
        "Ctrl+Tab, pressed while the switch to project B is still landing, stays inside project B",
        stays_inside,
    ),
    (
        "Ctrl+` pressed twice before the first project switch lands steps on from the switch in flight",
        twice,
    ),
    (
        "a project switch that fails releases the landing, so the next press steps from where the user really is",
        failed_switch,
    ),
    (
        "landing on a Command Terminal slot behind an expanded terminal brings that slot to the front",
        behind_expanded,
    ),
    (
        "Ctrl+Tab expands a bottom panel the user collapsed, on the target tab",
        collapsed_panel,
    ),
    (
        "a session a phone streams lands in its task window, since the panel has no tab for it",
        phone_session,
    ),
    (
        "a task window closed with its agent live is revived, not focused while hidden, when Ctrl+Tab lands on that agent",
        revived,
    ),
    (
        "a project whose Command Terminal is in a window of its own is skipped by the cycle",
        own_window,
    ),
]);

/// What one step may take.
const STEP: u64 = 8_000;
/// For a test with several such steps in a row, in milliseconds.
const SEVERAL_STEPS: u64 = 40_000;

/// The app with the three projects.
struct App {
    page: Page,
    project_a: String,
    project_b: String,
    project_c: String,
    task_a2: String,
    session_a1: String,
    session_a2: String,
    session_b1: String,
    session_command_a: String,
}

/// Where the user is.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    project: Option<String>,
    /// The session whose tab the panel shows.
    active: Option<String>,
    is_command_terminal_open: bool,
    view: String,
    /// The slot of the Command Terminal that is in front.
    command_slot: Option<String>,
    /// The task whose window is in front, and all that have one.
    task: Option<String>,
    tasks: Vec<String>,
    /// The window that has the keyboard.
    frame: Option<String>,
}

impl State {
    fn is_at(&self, project: &str) -> bool {
        self.project.as_deref() == Some(project)
    }

    fn shows(&self, session: &str) -> bool {
        self.active.as_deref() == Some(session)
    }

    /// The Command Terminal is open, with this slot in front.
    fn is_in_slot(&self, slot: &str) -> bool {
        self.is_command_terminal_open && self.command_slot.as_deref() == Some(slot)
    }
}

#[derive(Debug, Deserialize)]
struct CommandWindow {
    id: String,
    slot: String,
}

#[derive(Debug, Deserialize)]
struct CommandWindows {
    expanded: Option<String>,
    windows: Vec<CommandWindow>,
}

#[derive(Debug, Deserialize)]
struct TaskWindow {
    id: String,
    is_parked: bool,
}

impl App {
    #[track_caller]
    fn open() -> Self {
        Self::open_with((1600, 1100), false)
    }

    /// `has_second` gives project A a second Command Terminal, and a panel that fills the window.
    #[track_caller]
    fn open_with(size: (u32, u32), has_second: bool) -> Self {
        let run = run_id();
        let id = |start: &str| format!("{start}-{run}");
        let app = [
            ("PROJECT_A", id("proj-cycle-a")),
            ("PROJECT_B", id("proj-cycle-b")),
            ("PROJECT_C", id("proj-cycle-c")),
            ("TASK_A1", id("task-cycle-a1")),
            ("TASK_A2", id("task-cycle-a2")),
            ("TASK_B1", id("task-cycle-b1")),
            ("SESSION_A1", id("sess-cycle-a1")),
            ("SESSION_A2", id("sess-cycle-a2")),
            ("SESSION_B1", id("sess-cycle-b1")),
            ("SESSION_COMMAND_A", id("sess-cycle-cmd-a")),
            ("SESSION_COMMAND_C", id("sess-cycle-cmd-c")),
            ("SESSION_COMMAND_A_SECOND", id("sess-cycle-cmd-a-second")),
            ("RUN_ID", run.clone()),
        ];
        let values: Vec<(&str, &str)> = app
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let first = fill(include_str!("seeds/cycle_shortcuts.js"), &values);
        let second = fill(include_str!("seeds/cycle_shortcuts_second.js"), &values);
        let seeds: &[&str] = if has_second {
            &[&first, &second]
        } else {
            &[&first]
        };
        let page = open_app(
            &Open {
                size: Some(size),
                ..Open::default()
            },
            seeds,
        );
        page.locator(r#"[data-swimlane-name="Executing"]"#)
            .wait_visible(15_000);
        for (name, value) in &app {
            if name.starts_with("SESSION_") && (has_second || !name.ends_with("_SECOND")) {
                mark_first_output(&page, value);
            }
        }
        Self {
            page,
            project_a: id("proj-cycle-a"),
            project_b: id("proj-cycle-b"),
            project_c: id("proj-cycle-c"),
            task_a2: id("task-cycle-a2"),
            session_a1: id("sess-cycle-a1"),
            session_a2: id("sess-cycle-a2"),
            session_b1: id("sess-cycle-b1"),
            session_command_a: id("sess-cycle-cmd-a"),
        }
    }

    #[track_caller]
    fn state(&self) -> State {
        self.page.read(
            r#"() => {
              const stores = window.__zustandStores;
              const inFront = (state) => (
                state.focusedWindowId ? state.windows[state.focusedWindowId]?.anchor ?? null : null
              );
              const session = stores.session.getState();
              const windows = stores.window.getState();
              const frame = document.activeElement?.closest('[data-testid^="window-frame-"]');
              return {
                project: stores.project.getState().currentProject?.id ?? null,
                active: session.activeSessionId,
                isCommandTerminalOpen: session.commandBarVisible,
                view: stores.board.getState().activeView,
                commandSlot: inFront(stores.commandWindow.getState()),
                task: inFront(windows),
                tasks: Object.values(windows.windows).map((one) => one.anchor),
                frame: frame?.getAttribute('data-testid') ?? null,
              };
            }"#,
            Value::Null,
        )
    }

    /// Waits until the user is where `is_there` says.
    #[track_caller]
    fn expect(&self, is_there: impl Fn(&State) -> bool) {
        poll(|| self.state()).timeout(STEP).until(is_there);
    }

    /// Waits until a function of the page answers this.
    #[track_caller]
    fn expect_answer(&self, function: &str, wanted: &Value) {
        poll(|| self.page.evaluate(function))
            .timeout(STEP)
            .to_be(wanted.clone());
    }

    /// Waits until the window in front of a layer has the keyboard. `window` is the board's layer, `commandWindow` the other.
    #[track_caller]
    fn expect_keyboard_in_front(&self, layer: &str) {
        let id: String = self.page.read(
            "(layer) => window.__zustandStores[layer].getState().focusedWindowId",
            layer,
        );
        let frame = format!("window-frame-{id}");
        self.expect(|state| state.frame.as_deref() == Some(&frame));
    }

    #[track_caller]
    fn set_active(&self, session: &str) {
        self.page.evaluate_with(
            "(id) => { window.__zustandStores.session.getState().selectActiveSession(id); }",
            session,
        );
    }

    #[track_caller]
    fn open_task(&self, task: &str) {
        self.page.evaluate_with(
            "(id) => { window.__zustandStores.session.getState().setDetailTaskId(id); }",
            task,
        );
    }

    /// The terminal of a session in the panel. The session's tab has the same id and no terminal in it.
    fn terminal(&self, session: &str) -> Locator {
        let selector = format!("[data-session-id=\"{session}\"] .xterm-helper-textarea");
        self.page.locator(&selector).first()
    }

    #[track_caller]
    fn focus_terminal(&self, session: &str) {
        self.terminal(session).wait_attached(STEP);
        self.terminal(session).focus();
    }

    /// Takes the keyboard out of any terminal.
    #[track_caller]
    fn click_corner(&self) {
        self.page.locator("body").click_with(Click {
            position: Some((5.0, 5.0)),
            ..Click::default()
        });
    }

    #[track_caller]
    fn forget_written(&self) {
        self.page
            .evaluate("() => { window.electronAPI.sessions.__writeCalls.length = 0; }");
    }

    /// The agent got no Tab and no Shift+Tab, which is what a terminal makes of a key that nobody took.
    #[track_caller]
    fn expect_no_tab(&self, session: &str) {
        let written = written_to_session(&self.page, session);
        assert!(!written.contains('\t'), "it got {written:?}");
        assert!(!written.contains("\x1b[Z"), "it got {written:?}");
    }

    /// Goes to A's Command Terminal. After it in the list of all projects comes project B.
    #[track_caller]
    fn go_to_command_terminal_of_a(&self) {
        self.expect(|state| state.shows(&self.session_a1));
        self.set_active(&self.session_a2);
        self.focus_terminal(&self.session_a2);
        self.page.press("Control+Shift+Tab");
        self.expect(|state| state.command_slot.as_deref() == Some("slot-1"));
    }

    /// Makes each switch of the project wait until `release_opens`, as a slow one would. So a second press comes while the first
    /// has not landed.
    #[track_caller]
    fn hold_opens(&self) {
        self.page.evaluate(
            "() => {
              const projects = window.electronAPI.projects;
              const realOpen = projects.open;
              const held = [];
              window.__heldProjectOpens = held;
              projects.open = (projectId) => new Promise((resolve) => {
                const release = async () => { await realOpen.call(projects, projectId); resolve(); };
                held.push({ projectId, release });
              });
            }",
        );
    }

    #[track_caller]
    fn expect_held(&self, projects: &[&str]) {
        self.expect_answer(
            "() => window.__heldProjectOpens?.map((held) => held.projectId) ?? []",
            &json!(projects),
        );
    }

    /// One after the other, as the core does it.
    #[track_caller]
    fn release_opens(&self) {
        self.page.evaluate(
            "async () => {
              const held = window.__heldProjectOpens ?? [];
              for (const entry of held.splice(0)) await entry.release();
            }",
        );
    }

    /// Makes each switch fail with a plain error, which is a toast. A missing folder would open a dialog, and no key goes past one.
    #[track_caller]
    fn fail_opens(&self) {
        self.page.evaluate(
            "() => {
              const failed = [];
              window.__failedProjectOpens = failed;
              window.electronAPI.projects.open = async (projectId) => {
                failed.push(projectId);
                throw new Error('Mock project open failed');
              };
            }",
        );
    }

    #[track_caller]
    fn command_windows(&self) -> CommandWindows {
        self.page.read(
            "() => {
              const state = window.__zustandStores.commandWindow.getState();
              const windows = Object.values(state.windows);
              return {
                expanded: state.expandedWindowId,
                windows: windows.map((one) => ({ id: one.id, slot: one.anchor })),
              };
            }",
            Value::Null,
        )
    }

    #[track_caller]
    fn window_of(&self, task: &str) -> Option<TaskWindow> {
        self.page.read(
            "(task) => {
              const windows = Object.values(window.__zustandStores.window.getState().windows);
              const found = windows.find((one) => one.anchor === task);
              return found ? { id: found.id, is_parked: found.parked === true } : null;
            }",
            task,
        )
    }
}

fn walks_agents() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.focus_terminal(&app.session_a1);
    app.forget_written();

    app.page.press("Control+Tab");
    app.expect(|state| state.shows(&app.session_a2));
    // The Command Terminal is closed. The press opens it, and has to wait until its window is there.
    app.page.press("Control+Tab");
    app.expect(|state| state.is_in_slot("slot-1"));
    app.expect_keyboard_in_front("commandWindow");
    // After the last one comes the first agent, on the board without the Command Terminal.
    app.page.press("Control+Tab");
    app.expect(|state| !state.is_command_terminal_open && state.shows(&app.session_a1));
    for session in [&app.session_a1, &app.session_a2, &app.session_command_a] {
        app.expect_no_tab(session);
    }
}

fn held_keys() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.focus_terminal(&app.session_a1);
    app.forget_written();

    for key in ["Control", "Shift", "Tab"] {
        app.page.key_down(key);
    }
    app.expect(|state| state.shows(&app.session_a2));
    // Only when the second terminal has the keyboard could a repeat get into it.
    app.expect_answer(
        "() => document.activeElement?.closest('[data-session-id]')?.getAttribute('data-session-id')",
        &json!(app.session_a2),
    );
    // Down once more without up is a repeat.
    app.page.key_down("Tab");
    app.page.key_down("Tab");
    settle_frames(&app.page, 4);
    for key in ["Tab", "Shift", "Control"] {
        app.page.key_up(key);
    }

    let state = app.state();
    assert!(state.shows(&app.session_a2), "{state:?}");
    assert!(!state.is_command_terminal_open, "{state:?}");
    app.expect_no_tab(&app.session_a2);
}

fn open_window() {
    let app = App::open();
    app.open_task(&app.task_a2);
    app.expect(|state| state.tasks.contains(&app.task_a2));
    // The second agent's terminal is in its window now, so the panel stays with the first.
    app.set_active(&app.session_a1);
    app.focus_terminal(&app.session_a1);

    app.page.press("Control+Tab");
    app.expect(|state| state.task.as_ref() == Some(&app.task_a2));
    app.expect_keyboard_in_front("window");
    // The user is in that window. The panel still shows the first agent, and a press that went on from there would come back to
    // the same window.
    app.page.press("Control+Tab");
    app.expect(|state| state.is_in_slot("slot-1"));
}

fn from_backlog() {
    let app = App::open();
    let is_collapsed = || {
        app.page.evaluate(
            "() => window.__zustandStores.config.getState().globalConfig.terminal.panelCollapsed ?? false",
        )
    };
    let before = is_collapsed();
    app.page
        .evaluate("() => { window.__zustandStores.board.getState().setActiveView('backlog'); }");
    app.expect(|state| state.view == "backlog");
    app.page.press("Control+Tab");
    app.expect(|state| state.view == "board");

    // Without a panel there are no tabs, so the agent's window opens.
    app.page.evaluate(
        "() => {
          const store = window.__zustandStores.config;
          store.setState({ config: { ...store.getState().config, terminalPanelVisible: false } });
        }",
    );
    app.click_corner();
    app.page.press("Control+Tab");
    app.expect(|state| state.tasks.len() == 1);
    assert_ne!(app.state().task, None);
    assert_eq!(is_collapsed(), before);
}

fn next_project() {
    let app = App::open();
    app.go_to_command_terminal_of_a();
    app.page.press("Control+Shift+Tab");
    app.expect(|state| {
        state.is_at(&app.project_b)
            && state.shows(&app.session_b1)
            && !state.is_command_terminal_open
    });
    app.page.press("Control+Shift+Tab");
    app.expect(|state| state.is_at(&app.project_c) && state.is_in_slot("slot-1"));
}

fn walks_projects() {
    let app = App::open();
    app.click_corner();
    for (keys, project) in [
        ("Control+Backquote", &app.project_b),
        ("Control+Backquote", &app.project_c),
        ("Control+Backquote", &app.project_a),
        ("Control+Shift+Backquote", &app.project_c),
    ] {
        app.page.press(keys);
        app.expect(|state| state.is_at(project));
    }
}

fn under_monitor() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.terminal(&app.session_a1).wait_attached(STEP);
    app.page
        .evaluate("() => { window.__zustandStores.monitor.getState().toggle(); }");
    app.expect_answer(
        "() => window.__zustandStores.monitor.getState().monitorOpen",
        &json!(true),
    );
    // As one of the Monitor's own terminals would have the keyboard.
    app.terminal(&app.session_a1).focus();
    app.expect_answer(
        "() => document.activeElement?.closest('.xterm') !== null",
        &json!(true),
    );
    app.forget_written();

    for keys in ["Control+Shift+Tab", "Control+Tab", "Control+Backquote"] {
        app.page.press(keys);
    }
    settle_frames(&app.page, 4);
    app.expect_nothing_changed();
    app.expect_no_tab(&app.session_a1);
}

fn with_dialog() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.page
        .evaluate("() => { window.__zustandStores.board.getState().requestNewTask(); }");
    let dialog = app.page.get_by_test_id("new-task-dialog");
    dialog.wait_visible(STEP);

    for keys in ["Control+Backquote", "Control+Tab", "Control+Shift+Tab"] {
        app.page.press(keys);
    }
    settle_frames(&app.page, 4);
    app.expect_nothing_changed();
    expect(&dialog).to_be_visible();
}

impl App {
    /// The user is still in project A, with its first agent in the panel.
    #[track_caller]
    fn expect_nothing_changed(&self) {
        let state = self.state();
        assert!(state.is_at(&self.project_a), "{state:?}");
        assert!(state.shows(&self.session_a1), "{state:?}");
        assert!(!state.is_command_terminal_open, "{state:?}");
    }
}

fn second_press() {
    set_timeout(SEVERAL_STEPS);
    let app = App::open();
    app.go_to_command_terminal_of_a();
    app.hold_opens();
    app.page.press("Control+Shift+Tab");
    app.expect_held(&[&app.project_b]);
    // The user is on the way to B, so the next one is in C. Counted from A it would be B again.
    app.page.press("Control+Shift+Tab");
    app.expect_held(&[&app.project_b, &app.project_c]);
    app.release_opens();
    app.expect(|state| state.is_at(&app.project_c) && state.is_in_slot("slot-1"));
}

fn stays_inside() {
    set_timeout(SEVERAL_STEPS);
    let app = App::open();
    app.go_to_command_terminal_of_a();
    app.hold_opens();
    app.page.press("Control+Shift+Tab");
    app.expect_held(&[&app.project_b]);
    // The Command Terminal closed at the press, so the panel has the tab from before.
    app.expect(|state| !state.is_command_terminal_open);
    assert!(app.state().shows(&app.session_a2));

    // This project is B by now, which has one agent. Taken for A it would go to A's first agent at once, behind a switch that is
    // about to replace the board.
    app.page.press("Control+Tab");
    app.expect_held(&[&app.project_b, &app.project_b]);
    assert!(app.state().shows(&app.session_a2));
    app.release_opens();
    app.expect(|state| state.is_at(&app.project_b) && state.shows(&app.session_b1));
}

fn twice() {
    set_timeout(SEVERAL_STEPS);
    let app = App::open();
    app.click_corner();
    app.hold_opens();
    app.page.press("Control+Backquote");
    app.expect_held(&[&app.project_b]);
    app.page.press("Control+Backquote");
    app.expect_held(&[&app.project_b, &app.project_c]);
    app.release_opens();
    app.expect(|state| state.is_at(&app.project_c));
}

fn failed_switch() {
    set_timeout(SEVERAL_STEPS);
    let app = App::open();
    let failed = "() => window.__failedProjectOpens ?? []";
    app.go_to_command_terminal_of_a();
    app.fail_opens();
    app.page.press("Control+Shift+Tab");
    app.expect_answer(failed, &json!([app.project_b]));
    // By the time the toast is drawn, the landing has been given up.
    let toast = app
        .page
        .get_by_test_id("toast")
        .having_text("Couldn't open project");
    expect(&toast).timeout(STEP).to_be_visible();
    app.expect(|state| !state.is_command_terminal_open);

    // The user never left A. A landing that was still open would go on from B and ask for it again.
    app.page.press("Control+Tab");
    app.expect(|state| state.is_at(&app.project_a) && state.is_in_slot("slot-1"));
    assert_eq!(app.page.evaluate(failed), json!([app.project_b]));
}

fn behind_expanded() {
    set_timeout(SEVERAL_STEPS);
    // So wide that both terminals have room, and only the test expands one.
    let app = App::open_with((2600, 1300), true);
    app.expect(|state| state.shows(&app.session_a1));
    app.set_active(&app.session_a2);
    app.focus_terminal(&app.session_a2);

    app.page.press("Control+Tab");
    let slots = || {
        let windows = app.command_windows().windows;
        let mut slots: Vec<String> = windows.into_iter().map(|one| one.slot).collect();
        slots.sort();
        slots
    };
    poll(slots).timeout(STEP).to_be(vec!["slot-1", "slot-2"]);
    app.expect(|state| state.command_slot.as_deref() == Some("slot-1"));
    settle_frames(&app.page, 6);
    let opened = app.command_windows();
    assert_eq!(opened.expanded, None);
    let id_of = |slot: &str| {
        let found = opened.windows.iter().find(|one| one.slot == slot);
        present(found, "window of the slot").id.clone()
    };
    let (one, two) = (id_of("slot-1"), id_of("slot-2"));

    // The second terminal stays behind the first.
    app.page.evaluate_with(
        "(id) => { window.__zustandStores.commandWindow.getState().setExpandedWindow(id); }",
        &one,
    );
    poll(|| app.command_windows().expanded)
        .timeout(STEP)
        .to_be(Some(one.clone()));
    let frame = app.page.get_by_test_id(&format!("window-frame-{one}"));
    frame.locator(".xterm-helper-textarea").focus();

    // To give the second one the keyboard would change nothing on screen, so it gets expanded.
    app.page.press("Control+Tab");
    poll(|| app.command_windows().expanded)
        .timeout(STEP)
        .to_be(Some(two.clone()));
    app.expect(|state| state.command_slot.as_deref() == Some("slot-2"));
    app.expect(|state| state.frame == Some(format!("window-frame-{two}")));
}

fn collapsed_panel() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.set_active(&app.session_a2);
    let collapse = app
        .page
        .get_by_role(&Role::exactly("button", "Collapse terminal panel"));
    let expand = app
        .page
        .get_by_role(&Role::exactly("button", "Expand terminal panel"));
    collapse.click();
    expect(&expand).timeout(STEP).to_be_visible();
    app.click_corner();

    // In a collapsed panel the user is at no terminal, so the press goes to the first one. The panel showed the second before,
    // which proves that the press did it.
    app.page.press("Control+Tab");
    expect(&collapse).timeout(STEP).to_be_visible();
    app.expect(|state| state.shows(&app.session_a1));
}

fn phone_session() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.focus_terminal(&app.session_a1);
    app.page.evaluate_with(
        "(ids) => { window.__mockFireMobileTerminalStreamsChanged(ids); }",
        [&app.session_a2],
    );
    app.expect_answer(
        "() => window.__zustandStores.session.getState().mobileTerminalStreamedSessionIds",
        &json!([app.session_a2]),
    );
    // The phone has the second agent's tab, so only a window can show its terminal.
    app.page.press("Control+Tab");
    app.expect(|state| state.task.as_ref() == Some(&app.task_a2));
}

fn revived() {
    set_timeout(SEVERAL_STEPS);
    let app = App::open();
    app.open_task(&app.task_a2);
    let opened = poll(|| app.window_of(&app.task_a2))
        .timeout(STEP)
        .until(Option::is_some);
    let opened = present(opened, "window of the task");

    // A closed window is only parked while its Browser pane lives. The store is told that there is such a pane.
    app.page.evaluate_with(
        "({ window: id, task }) => {
          const stores = window.__zustandStores;
          stores.session.getState().setBrowserOpen(task, true);
          stores.session.getState().setBrowserGuest(task, 5151);
          stores.window.getState().parkWindow(id);
        }",
        json!({ "window": opened.id, "task": app.task_a2 }),
    );
    let is_parked = || app.window_of(&app.task_a2).map(|window| window.is_parked);
    poll(is_parked).timeout(STEP).to_be(Some(true));
    app.expect_answer(
        "() => window.__zustandStores.session.getState().detailTaskId",
        &Value::Null,
    );
    // The second agent has its tab again.
    app.set_active(&app.session_a1);
    app.focus_terminal(&app.session_a1);

    // A parked window can take no keyboard, and its tab cannot show the terminal that the window still has.
    app.page.press("Control+Tab");
    poll(is_parked).timeout(STEP).to_be(Some(false));
    app.expect(|state| state.task.as_ref() == Some(&app.task_a2));
}

fn own_window() {
    let app = App::open();
    app.expect(|state| state.shows(&app.session_a1));
    app.set_active(&app.session_a2);
    app.focus_terminal(&app.session_a2);
    app.page.evaluate_with(
        "(key) => { window.__zustandStores.popOut.getState().setOpen([key]); }",
        format!("command-terminal:{}", app.project_a),
    );
    // The Command Terminal is in the other window, so the second agent is the last terminal here.
    app.page.press("Control+Tab");
    app.expect(|state| state.shows(&app.session_a1));
    assert!(!app.state().is_command_terminal_open);
}
