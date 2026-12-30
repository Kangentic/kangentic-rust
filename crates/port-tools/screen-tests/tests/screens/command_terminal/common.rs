//! What the parts share: the app with its projects and terminals, what a user does with the panel, and what the page knows of it.
//!
//! A helper that claims something says so, because each claim counts.
use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{load_app, mock_page};
use crate::expect::expect;
use crate::locator::{Area, Find, Locator};
use crate::page::{Open, Page};
use crate::terminal::open_command_terminal;

/// Wide enough for two terminals side by side in the panel's usual place, with room to drag the line between them.
pub const WIDE: (u32, u32) = (2560, 1440);
/// The project of `Setup::numbered`.
pub const MULTI: &str = "proj-multi-term";
/// The project of `Setup::restored`.
pub const RESTORE: &str = "proj-restart-restore";
/// The project, and the terminal in the background, of `Setup::with_agent`. The task there has the session `sess-task-1`.
pub const WITH_AGENT: &str = "proj-cmd-term";
pub const IN_BACKGROUND: &str = "sess-transient-1";
pub const TOGGLE: &str = "Control+Shift+P";

/// What the app finds as it opens.
pub struct Setup {
    /// The id and the name of each. The first one is open. All of them see the same columns, `lane-0` and so on.
    pub projects: Vec<(&'static str, &'static str)>,
    /// The Command Terminals that run already, as `terminal` and `restored_terminal` make them. A field that is given goes over the
    /// usual one, and one that is not given is missing there too. `activity` is what the agent does, such as `idle`.
    pub terminals: Vec<Value>,
    /// The task Regular Task with an agent that waits.
    pub has_agent: bool,
    /// What the app saved before.
    pub config: Value,
    /// The core goes on bringing terminals back until `App::release_restore`.
    pub is_restore_held: bool,
    /// The sessions that start are `multi-transient-1`, `multi-transient-2` and so on.
    pub is_numbered: bool,
    /// More scripts, which run after the seed in this order. What one of them declares belongs in a function of its own.
    pub after: Vec<String>,
    pub size: (u32, u32),
    /// The page gets a clock that the test moves. It goes on by itself until then.
    pub has_clock: bool,
}

impl Setup {
    pub fn of(id: &'static str, name: &'static str) -> Self {
        Self {
            projects: vec![(id, name)],
            terminals: Vec::new(),
            has_agent: false,
            config: Value::Null,
            is_restore_held: false,
            is_numbered: false,
            after: Vec::new(),
            size: WIDE,
            has_clock: false,
        }
    }

    /// One project without a terminal. Each one that starts has the next number.
    pub fn numbered() -> Self {
        Self {
            is_numbered: true,
            ..Self::of(MULTI, "Multi Terminal Project")
        }
    }

    /// One project, with the terminals that the core brought back after a restart.
    pub fn restored(terminals: Vec<Value>) -> Self {
        Self {
            terminals,
            ..Self::of(RESTORE, "Restart Restore Project")
        }
    }

    /// One project with a task whose agent waits, and a Command Terminal in the background that has no slot yet.
    pub fn with_agent() -> Self {
        Self {
            has_agent: true,
            terminals: vec![
                json!({ "id": IN_BACKGROUND, "taskId": "ephemeral-uuid", "activity": "idle" }),
            ],
            ..Self::of(WITH_AGENT, "Test Project")
        }
    }

    /// Opens the app and waits for the board.
    #[track_caller]
    pub fn launch(self) -> App {
        let app = self.launch_only();
        app.page
            .locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
        app
    }

    /// Opens the app and waits for its name alone, for a board that has two columns named To Do.
    #[track_caller]
    pub fn launch_only(self) -> App {
        let app = self.load();
        app.page.wait_for_selector("text=Kangentic", 15_000);
        app
    }

    /// Opens the page and waits for nothing, for a window that is not the app's main one.
    #[track_caller]
    pub fn load(self) -> App {
        let function = include_str!("../seeds/command_terminal.js").trim_end();
        let setup = json!({
            "projects": self.projects,
            "terminals": self.terminals,
            "hasAgent": self.has_agent,
            "config": self.config,
            "isRestoreHeld": self.is_restore_held,
            "isNumbered": self.is_numbered,
        });
        let seed = format!("({function})({setup});");
        let mut scripts = vec![seed.as_str()];
        scripts.extend(self.after.iter().map(String::as_str));
        let how = Open {
            size: Some(self.size),
            ..Open::default()
        };
        let page = mock_page(&how, &[], &scripts);
        if self.has_clock {
            page.install_clock(None);
        }
        load_app(&page);
        App { page }
    }
}

/// A Command Terminal that runs on the branch `main`.
pub fn terminal(id: &str, slot: &str) -> Value {
    json!({ "id": id, "commandTerminalSlot": slot, "commandTerminalBranch": "main" })
}

/// The same after a restart. Its session is a new one there, so the id that its task has is another.
pub fn restored_terminal(id: &str, slot: &str) -> Value {
    let mut terminal = terminal(id, slot);
    terminal["taskId"] = json!(format!("tag-{id}"));
    terminal
}

/// The message as the page gets it when the core refuses to start a terminal. The page has to take the front part off.
pub fn refusal(error: &str, sentence: &str) -> String {
    format!("Error invoking remote method 'session:spawnTransient': {error}: {sentence}")
}

/// Which terminal a project has in a slot, by what the page knows.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub slot: String,
    pub session_id: String,
    pub branch: Option<String>,
}

/// How the terminals share the panel: the slots of the outer split in their order, and the part of the room that each one has. One that is
/// split again is called `split`.
#[derive(Debug, Deserialize)]
pub struct Tiles {
    pub slots: Vec<String>,
    pub sizes: Vec<f64>,
}

pub struct App {
    pub page: Page,
}

// What a user does.
impl App {
    /// All windows of the panel. Each one is a terminal.
    pub fn windows(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-window")
    }

    /// The window in a slot, such as `slot-1`.
    pub fn window_in(&self, slot: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="command-terminal-window"][data-command-slot="{slot}"]"#
        ))
    }

    /// The frame around the window in a slot, with its header and its menu.
    pub fn frame_in(&self, slot: &str) -> Locator {
        let content = self
            .page
            .locator(&format!(r#"[data-command-slot="{slot}"]"#));
        self.page
            .locator(r#"[data-testid^="window-frame-"]"#)
            .having(&content)
    }

    pub fn panel(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-panel")
    }

    #[track_caller]
    pub fn panel_area(&self) -> Area {
        self.panel().bounding_box()
    }

    /// One claim.
    #[track_caller]
    pub fn expect_windows(&self, count: usize) {
        expect(&self.windows()).to_have_count(count);
    }

    /// Opens the panel by its keys, with a terminal in it. Two claims.
    #[track_caller]
    pub fn open(&self) {
        open_command_terminal(&self.page);
    }

    /// The same, and then the panel has as many windows. Three claims.
    #[track_caller]
    pub fn open_with(&self, count: usize) {
        self.open();
        self.expect_windows(count);
    }

    /// Starts one more terminal, which makes this many. One claim.
    #[track_caller]
    pub fn add_terminal(&self, count: usize) {
        self.page.get_by_test_id("command-terminal-new").click();
        self.expect_windows(count);
    }

    /// Opens the panel and starts terminals until there are this many. Two claims, and one for each terminal.
    #[track_caller]
    pub fn open_terminals(&self, count: usize) {
        self.open_with(1);
        for count in 2..=count {
            self.add_terminal(count);
        }
    }

    /// The keys of the panel alone. They open it or hide it, and start nothing.
    #[track_caller]
    pub fn toggle(&self) {
        self.page.press(TOGGLE);
    }

    /// Hides the panel by its keys. One claim.
    #[track_caller]
    pub fn hide(&self) {
        self.toggle();
        self.expect_windows(0);
    }

    /// Presses on the empty middle of the panel's header and moves the panel by so much.
    #[track_caller]
    pub fn drag_panel(&self, right: f64, down: f64) {
        let header = self.page.get_by_test_id("command-terminal-panel-header");
        let (x, y) = header.bounding_box().middle();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_move_in(x + right, y + down, 6);
        self.page.mouse_up();
    }
}

// What the core says to the page.
impl App {
    /// The core has a terminal that the page has not heard of, such as one a phone started. The page then asks for its sessions.
    #[track_caller]
    pub fn run_unseen(&self, project: &str, id: &str, slot: &str) {
        self.page.evaluate_with(
            "async ([projectId, id, slot]) => {
              window.__mockPreConfigure((state) => {
                state.sessions.push({
                  id, taskId: id, projectId, pid: 4242, status: 'running', shell: 'bash', cwd: '/mock/project',
                  startedAt: new Date().toISOString(), exitCode: null, resuming: false, transient: true,
                  commandTerminalSlot: slot, commandTerminalBranch: 'main',
                });
              });
              await window.__zustandStores.session.getState().syncSessions();
            }",
            [project, id, slot],
        );
    }

    /// The core has ended a terminal and says so. `more` is what the row has besides, such as its `commandTerminalSlot`.
    #[track_caller]
    pub fn fire_removed(&self, project: &str, id: &str, more: &Value) {
        self.page.evaluate_with(
            "([projectId, id, more]) => {
              window.__mockFireRemoved(id, { id, projectId, transient: true, ...more }, projectId);
            }",
            json!([project, id, more]),
        );
    }

    /// The same for the terminal in a slot, which is how the core says it most of the time.
    #[track_caller]
    pub fn end_from_outside(&self, project: &str, id: &str, slot: &str) {
        self.fire_removed(project, id, &json!({ "commandTerminalSlot": slot }));
    }

    /// These windows are open now besides the app's own. The one with the panel of a project is `command-terminal:<project>`.
    #[track_caller]
    pub fn fire_other_windows(&self, windows: &[&str]) {
        self.page.evaluate_with(
            "(windows) => { window.__mockFirePopOutChanged(windows); }",
            windows,
        );
    }

    /// The core has brought all terminals back. For `Setup::is_restore_held`.
    #[track_caller]
    pub fn release_restore(&self) {
        self.page.evaluate("() => { window.__releaseRestore(); }");
    }
}

// What the page knows. Nothing here claims anything.
impl App {
    /// The terminals that the page has for a project.
    #[track_caller]
    pub fn terminals_of(&self, project: &str) -> Vec<Entry> {
        self.page.read(
            "(project) => Object.values(window.__zustandStores.session.getState().transientSessions)
              .filter((entry) => entry.projectId === project)
              .map(({ slot, sessionId, branch }) => ({ slot, sessionId, branch: branch ?? null }))",
            project,
        )
    }

    /// The session in each slot, as `{ "slot-1": "session" }`.
    #[track_caller]
    pub fn sessions_by_slot(&self, project: &str) -> Value {
        let entries = self.terminals_of(project).into_iter();
        entries
            .map(|entry| (entry.slot, Value::from(entry.session_id)))
            .collect()
    }

    /// How often the page asked for a new terminal in a project. Not for `Setup::is_numbered`, and not for what a script of `after`
    /// answers itself.
    #[track_caller]
    pub fn starts_in(&self, project: &str) -> usize {
        self.page.read(
            "(project) => (window.__mockSpawnTransientCalls ?? []).filter((call) => call.projectId === project).length",
            project,
        )
    }

    /// The slot of each window, sorted. Two windows of one slot are there twice.
    #[track_caller]
    pub fn window_slots(&self) -> Vec<String> {
        self.page.read(
            "() => Object.values(window.__zustandStores.commandWindow.getState().windows).map((one) => one.anchor).sort()",
            (),
        )
    }

    /// The id of the window in each slot. Its frame is `window-frame-<id>`.
    #[track_caller]
    pub fn window_ids(&self) -> BTreeMap<String, String> {
        self.page.read(
            "() => Object.fromEntries(Object.entries(window.__zustandStores.commandWindow.getState().windows)
              .map(([id, one]) => [one.anchor, id]))",
            (),
        )
    }

    /// `None` with fewer than two terminals.
    #[track_caller]
    pub fn tiles(&self) -> Option<Tiles> {
        self.page.read(
            "() => {
              const { windows, tileTree } = window.__zustandStores.commandWindow.getState();
              if (tileTree?.kind !== 'split') return null;
              const slots = tileTree.children.map((child) => (
                child.windowId ? windows[child.windowId]?.anchor ?? '?' : 'split'
              ));
              return { slots, sizes: tileTree.sizes ?? [] };
            }",
            (),
        )
    }

    /// Those of the sessions that run.
    #[track_caller]
    pub fn running_among(&self, sessions: &[&str]) -> Vec<String> {
        self.page.read(
            "(ids) => window.__zustandStores.session.getState().sessions
              .filter((one) => ids.includes(one.id) && one.status === 'running').map((one) => one.id)",
            sessions,
        )
    }

    /// The project that is open.
    #[track_caller]
    pub fn open_project(&self) -> Option<String> {
        self.page.read(
            "() => window.__zustandStores.project.getState().currentProject?.id ?? null",
            (),
        )
    }

    /// Opens a project without the mouse, which the panel would catch.
    #[track_caller]
    pub fn switch_behind_panel(&self, project: &str) {
        self.page.evaluate_with(
            "async (id) => { await window.__zustandStores.project.getState().openProject(id); }",
            project,
        );
    }

    /// Whose changes are shown, such as `command-terminal::<project>::slot-1`.
    #[track_caller]
    pub fn shown_changes(&self) -> Vec<String> {
        self.page.read(
            "() => [...window.__zustandStores.session.getState().changesOpenTasks]",
            (),
        )
    }

    /// Whether the panel is meant to be shown.
    #[track_caller]
    pub fn is_panel_wanted(&self) -> bool {
        self.page.read(
            "() => window.__zustandStores.session.getState().commandBarVisible",
            (),
        )
    }
}
