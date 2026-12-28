//! The panels of a task window, over the session store of the app.

use std::cell::{Cell, RefCell};
use std::future::pending;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::{SessionWindow, TaskRequest, upsert_session};
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{SessionState, Sessions, Shared, Store};
use kangentic_ui_window_manager::components::task_panels::{TaskPanel, TaskPanels, WindowNow};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases;
use crate::gate::FakeWindow;
use crate::gestures::{FakePage, Lines, note};
use crate::samples;
use crate::scene::{Step, read};

/// What the session store needs. It asks for a shell, and no answer comes.
struct Asked(Lines);

/// Functions that do nothing, and ones that never answer.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> $answer { Box::pin(pending()) }
    };
}

impl Window for Asked {
    fn now(&self) -> i64 {
        0
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    fn failure_text(&self, error: &CaughtError, _: Option<&str>) -> FailureText {
        FailureText {
            message: error.message.clone(),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }

    quiet! {
        fn spawn(LocalBoxFuture<'static, ()>);
        fn add_toast(Toast);
        fn report_failure(&'static str, &'static str, &CaughtError);
    }
}

impl SessionWindow for Asked {
    fn start_shell(&self, project_id: &str, owner: &ShellPaneOwner) -> Answer<Session> {
        note(
            &self.0,
            json!(["call", "sessions.startShell", project_id, owner]),
        );
        Box::pin(pending())
    }

    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        false
    }

    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        ArtifactNotesDraft {
            notes: Vec::new(),
            pending: None,
        }
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    quiet! {
        fn spawn_transient(SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult>;
        fn kill_transient(&str, bool) -> Answer<()>;
        fn set_transient_branch(&str, &str) -> Answer<()>;
        fn inject_settings(SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult>;
        fn worktree_head(&str) -> Answer<GitWorktreeHeadResult>;
        fn save_detail_view_state(&str, &TaskDetailViewState, Option<&str>) -> Answer<()>;
        fn crashed_surfaces() -> Answer<IndexMap<String, BrowserCrashKind>>;
        fn offscreen_surfaces() -> Answer<Vec<BrowserOffscreenSurface>>;
        fn upsert_session(&Shared<Session>);
        fn claim_arrival_focus(&str);
        fn clear_timer(u64);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct World {
    open: Vec<String>,
    shell: bool,
    drawer: bool,
    asked: bool,
    role: Option<String>,
    initial_edit: bool,
    is_focused: bool,
    project_id: Option<String>,
}

impl Default for World {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            shell: false,
            drawer: false,
            asked: false,
            role: None,
            initial_edit: false,
            is_focused: true,
            project_id: Some("p".to_owned()),
        }
    }
}

impl World {
    fn sessions(&self) -> SessionState {
        let mut state = SessionState::default();
        upsert_session(
            &mut state,
            &Shared::new(samples::session(&json!({ "id": "s" }))),
        );
        if self.shell {
            let shell = json!({ "id": "sh", "taskId": "sh", "shellFor": { "kind": "task", "taskId": "t" } });
            upsert_session(&mut state, &Shared::new(samples::session(&shell)));
        }
        let tasks = |name: &str| {
            let is_open = self.open.iter().any(|open| open == name);
            Shared::new(
                is_open
                    .then(|| "t".to_owned())
                    .into_iter()
                    .collect::<IndexSet<_>>(),
            )
        };
        state.browser_open_tasks = tasks("browser");
        state.changes_open_tasks = tasks("changes");
        state.shell_open_entities = tasks("shell");
        state.artifacts_open_tasks = tasks("artifacts");
        if self.asked {
            state.artifacts_view_request = Some(Shared::new(TaskRequest {
                task_id: "t".to_owned(),
            }));
        }
        state
    }
}

fn open_panels(state: &SessionState) -> [bool; 4] {
    [
        state.browser_open_tasks.contains("t"),
        state.changes_open_tasks.contains("t"),
        state.shell_open_entities.contains("t"),
        state.artifacts_open_tasks.contains("t"),
    ]
}

fn panel(name: &str) -> TaskPanel {
    match name {
        "browser" => TaskPanel::Browser,
        "changes" => TaskPanel::Changes,
        "description" => TaskPanel::Description,
        "shell" => TaskPanel::Shell,
        "artifacts" => TaskPanel::Artifacts,
        "workflow" => TaskPanel::Workflow,
        other => panic!("no panel {other}"),
    }
}

/// The task window, as far as its panels need it.
struct TaskWindow {
    panels: TaskPanels,
    sessions: Sessions,
    now: RefCell<WindowNow>,
    clock: Rc<FakeWindow>,
    lines: Lines,
}

impl TaskWindow {
    fn act(&self, name: &str, values: &[Value]) {
        let now = self.now.borrow().clone();
        match name {
            "toggle" => self.panels.toggle(panel(&read::<String>(values, 0)), &now),
            "ended" => self.panels.finish_artifacts_motion(&now),
            "closeWorkflow" => self.panels.close_workflow(),
            "saved" => self.sessions.open_artifacts("t", "artifact", "p"),
            "edit" => {
                self.now.borrow_mut().is_editing = true;
                self.panels.show_form_over_artifacts();
            }
            "cancel" => self.now.borrow_mut().is_editing = false,
            "asks" => self.panels.show_artifacts_over_form(),
            "look" => self.look(&now),
            "wait" => self.clock.wait(read(values, 0)),
            other => panic!("no step {other}"),
        }
        // The body, and with it the terminal, is there while the form is not.
        let now = self.now.borrow();
        self.panels.watch_artifacts_motion(&now);
        if self.panels.take_terminal_focus(&now) && !now.is_editing {
            note(&self.lines, json!(["focus"]));
        }
    }

    fn look(&self, now: &WindowNow) {
        let own = self.panels.own().get();
        let shows_artifacts = self.panels.shows_artifacts(now);
        let motion = own
            .artifacts_motion
            .map(|motion| format!("{motion:?}").to_lowercase());
        let look = json!({
            "description": (!now.is_editing).then_some(own.description_open),
            "workflow": own.workflow_open,
            "artifacts": shows_artifacts.then(|| json!({ "motion": motion })),
        });
        note(&self.lines, json!(["look", look]));
    }
}

#[test]
fn one_panel_of_a_task_window_at_a_time() {
    for case in cases("task-panels") {
        let world: World = case.argument(0);
        let page = Rc::new(FakePage::default());
        let lines = Rc::clone(&page.lines);
        let sessions = Sessions::new(
            Store::new(world.sessions()),
            Rc::new(Asked(Rc::clone(&lines))),
        );
        let is_in_todo = world.role.as_deref() == Some("todo");
        let now = WindowNow {
            project_id: world.project_id.clone(),
            is_editing: world.initial_edit,
            is_in_todo,
            is_focused: world.is_focused,
            drawer_may_hold_session: world.drawer,
        };
        let clock = Rc::new(FakeWindow::default());
        let timers = Rc::clone(&clock) as _;
        let panels = TaskPanels::new(
            "t",
            "w-window-1",
            is_in_todo,
            sessions.clone(),
            page,
            timers,
        );
        let last = Cell::new(open_panels(&sessions.get()));
        let (written, store) = (Rc::clone(&lines), sessions.store().clone());
        let _hears = store.subscribe(move |state, _| {
            let open = open_panels(state);
            if last.replace(open) != open {
                note(&written, json!(["open", open]));
            }
        });
        let window = TaskWindow {
            panels,
            sessions,
            now: RefCell::new(now),
            clock,
            lines,
        };
        let play = |step: &Step| {
            let (name, values) = step.split_first().expect("a step starts with its name");
            window.act(name.as_str().expect("a name"), values);
            window.lines.take()
        };
        let left: Vec<Vec<Value>> = case.argument::<Vec<Step>>(1).iter().map(play).collect();
        case.assert_returns(&left);
    }
}
