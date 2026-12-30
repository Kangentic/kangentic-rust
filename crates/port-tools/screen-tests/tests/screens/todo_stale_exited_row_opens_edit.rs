//! A task in To Do has no agent, whatever the page still knows of one. Without these a click on its card could open a dead terminal in
//! place of the form, or a window could show for ever that an agent starts.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::board::open_also;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::one_agent::usage;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "A To Do task is sessionless in the renderer > clicking a To Do card with a stale exited row opens the edit form, not a terminal",
        stale_session,
    ),
    (
        "A To Do task is sessionless in the renderer > moving a live agent back to To Do leaves no session row and no usage entry",
        move_of_a_live_agent,
    ),
    (
        "A To Do task is sessionless in the renderer > a To Do window that drops from its form to its body keeps the Artifacts view away until the button asks",
        artifacts_wait_for_the_button,
    ),
    (
        "A To Do task is sessionless in the renderer > a To Do task with a lingering spawn-progress label shows no launch overlay",
        label_left_over,
    ),
]);

/// The project of the seed.
const PROJECT: &str = "project-one";

struct App {
    page: Page,
    todo: String,
    /// The window of a task. Each case opens one.
    dialog: Locator,
}

impl App {
    #[track_caller]
    fn open() -> Self {
        let page = launch_seeded(include_str!("seeds/todo_stale_exited_row_opens_edit.js"));
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
        let todo: String = page.read(
            "async () => (await window.electronAPI.swimlanes.list()).find((lane) => lane.role === 'todo')?.id ?? ''",
            (),
        );
        assert_ne!(todo, "");
        let dialog = page.get_by_test_id("task-detail-dialog");
        Self { page, todo, dialog }
    }

    fn card(&self, lane: &str, task: &str) -> Locator {
        self.page
            .locator(&format!("[data-swimlane-name=\"{lane}\"]"))
            .locator(&format!("[data-task-id=\"{task}\"]"))
    }

    /// Sends the page something from the core, by the name of the mock's function for it. That is there once the page listens.
    #[track_caller]
    fn push(&self, push: &str, arguments: &Value) {
        self.page
            .wait_for_function("(push) => typeof window[push] === 'function'", push, 10_000);
        self.page.evaluate_with(
            "([push, given]) => { window[push](...given); }",
            json!([push, arguments]),
        );
    }

    /// Has the agent say what it has used, which fills the bar below a terminal.
    #[track_caller]
    fn push_usage(&self, session: &str) {
        let usage = usage(&json!({ "id": "claude-opus-5", "displayName": "Opus 5" }));
        self.push("__mockFireUsage", &json!([session, usage, PROJECT]));
        poll(|| self.has_usage(session)).timeout(3_000).to_be(true);
    }

    #[track_caller]
    fn has_usage(&self, session: &str) -> Value {
        self.page.evaluate_with(
            "(id) => id in window.__zustandStores.session.getState().sessionUsage",
            session,
        )
    }

    #[track_caller]
    fn session_count(&self, task: &str) -> Value {
        self.page.evaluate_with(
            "(task) => window.__zustandStores.session.getState().sessions.filter((one) => one.taskId === task).length",
            task,
        )
    }

    /// Moves a task to To Do. A drop of its card gives `true`, because the card is there already.
    #[track_caller]
    fn move_to_todo(&self, task: &str, is_drop: Option<bool>) {
        self.page.evaluate_with(
            "async ([taskId, targetSwimlaneId, isDrop]) => {
              const { moveTask } = window.__zustandStores.board.getState();
              await moveTask({ taskId, targetSwimlaneId, targetPosition: 0 }, isDrop ?? undefined);
            }",
            json!([task, self.todo, is_drop]),
        );
    }

    /// Opens the window of a task without a click, and gives its id. Outside of To Do it opens on what it shows, and not on its form.
    #[track_caller]
    fn open_window(&self, task: &str) -> String {
        open_also(&self.page, task);
        let window = || -> Option<String> {
            self.page.read(
                "(task) => Object.values(window.__zustandStores.window.getState().windows)
                  .find((one) => one.anchor === task)?.id ?? null",
                task,
            )
        };
        poll(window)
            .until(Option::is_some)
            .expect("the poll waited for it")
    }

    fn form(&self) -> Locator {
        self.dialog.get_by_test_id("task-detail-edit-scroll")
    }

    fn terminal(&self) -> Locator {
        self.dialog.get_by_test_id("terminal-tab-container")
    }
}

fn stale_session() {
    let app = App::open();
    assert_eq!(app.session_count("task-stale"), 1);
    app.push_usage("session-stale");

    let card = app.card("To Do", "task-stale");
    expect(&card).to_be_visible();
    card.click();
    app.dialog.wait_visible(5_000);
    expect(&app.form()).to_be_visible();
    expect(&app.dialog.locator(r#"input[placeholder="Task title"]"#)).to_be_visible();
    expect(&app.terminal()).to_have_count(0);
    expect(&app.dialog.locator(r#"[data-testid^="context-bar-"]"#)).to_have_count(0);

    // Without the form there is nothing to show, so the window closes.
    app.dialog
        .get_by_role(&Role::exactly("button", "Cancel"))
        .click();
    expect(&app.dialog).to_be_hidden();
}

fn move_of_a_live_agent() {
    let app = App::open();
    app.push_usage("session-live");
    let card = app.card("Planning", "task-live");
    expect(&card).to_be_visible();
    expect(&card.locator("[data-mark]")).to_have_count(1);

    // The page forgets the session at once, and the mock says afterwards that it is gone, as the core does.
    app.move_to_todo("task-live", Some(true));
    poll(|| app.session_count("task-live"))
        .timeout(3_000)
        .to_be(0);
    poll(|| app.has_usage("session-live"))
        .timeout(3_000)
        .to_be(false);
    let card = app.card("To Do", "task-live");
    expect(&card).to_be_visible();
    expect(&card.locator("[data-mark]")).to_have_count(0);

    card.click();
    app.dialog.wait_visible(5_000);
    expect(&app.form()).to_be_visible();
    expect(&app.terminal()).to_have_count(0);
}

fn artifacts_wait_for_the_button() {
    let app = App::open();
    let page = &app.page;
    let view = page.get_by_test_id("artifacts-view");
    let toggle = page.get_by_test_id("artifacts-view-toggle");

    // The user had the view open in this window before. The form has no place for it.
    page.evaluate(
        "() => { window.__zustandStores.session.getState().toggleArtifactsOpen('task-stale'); }",
    );
    app.open_window("task-stale");
    expect(&app.form()).to_be_visible();
    expect(&view).to_have_count(0);

    // A session that runs takes the form away.
    page.evaluate_with(
        "(projectId) => {
          const live = {
            id: 'session-arrived', taskId: 'task-stale', projectId, pid: 4343, status: 'running', shell: 'bash',
            cwd: '/mock/todo-stale-row-test', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
            agentSessionId: 'agent-session-arrived',
          };
          window.__zustandStores.session.setState((state) => ({
            sessions: [...state.sessions.filter((one) => one.taskId !== live.taskId), live],
          }));
        }",
        PROJECT,
    );
    expect(&app.form()).to_have_count(0);
    expect(&view).to_have_count(0);
    expect(&toggle).to_have_accessible_description(pattern("^Show artifacts", ""));

    toggle.click();
    expect(&view).to_be_visible();
}

fn label_left_over() {
    let app = App::open();
    let label = "Creating worktree...";
    let push_label = || {
        app.push("__mockFireSpawnProgress", &json!(["task-preparing", label]));
    };
    // A window opened in To Do would show its form. So this one opens in Planning, where the label is right.
    push_label();
    let id = app.open_window("task-preparing");
    let dialog = app
        .page
        .get_by_test_id(&format!("window-frame-{id}"))
        .get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    let overlay = dialog.get_by_test_id("launch-overlay");
    expect(&overlay).to_have_count(1);

    app.move_to_todo("task-preparing", None);
    // The move may take the label away. One that comes after it stays.
    push_label();
    let kept = || {
        app.page.evaluate(
            "() => window.__zustandStores.session.getState().spawnProgress['task-preparing'] ?? null",
        )
    };
    poll(kept).timeout(3_000).to_be(label);
    expect(&overlay).to_have_count(0);
    expect(&dialog.get_by_text(label)).to_have_count(0);
    expect(&dialog.get_by_text("Waiting in queue")).to_have_count(0);
    // Only a window that shows nothing of an agent says this.
    let nothing = "No active session. Drag this task into a column that starts an agent.";
    expect(&dialog.get_by_text(nothing)).to_be_visible();
}
