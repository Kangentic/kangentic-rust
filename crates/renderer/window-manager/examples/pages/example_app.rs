//! The app around the windows of a page: the stores that `ui-task-detail` tests its parts with, over the browser's own
//! page. The parts of other crates are the plain ones of those tests.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::{Failure, Request};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    SerializedWorkspace, Task, TaskDetailDestination, TaskDetailOwner, ipc,
};
use kangentic_ui_browser::close_browser::close_browser_for_task;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::git::use_git_work_state::GitWorkStates;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_pop_out::app::{Pushes, use_pop_out_app_provider};
use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, Screens, show_store};
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_task_detail::app::{BrowserPage, TaskDetailPage, use_task_detail_app_provider};
use kangentic_ui_utils_board::git_branches::GitBranches;
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::projects::project_probe::ProjectProbes;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::store::window_store::WindowManagers;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    WindowsApp, WindowsHost, WindowsParts, use_windows_app_provider, window_managers,
};
use kangentic_window_api::messages::Push;
use kangentic_window_api::messages::task_detail_ownership::{OnOpenHere, RequestOpen, SyncOwned};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::common::Example;
use crate::outside::PageOutside;
use crate::shared::{self, FakeApp};
use crate::stage::{Scene, SceneCore, SceneOutside, Stage, put_sessions, read};
use crate::views::{Views, links};

#[expect(
    clippy::duplicate_mod,
    reason = "the one in the stage is private to it"
)]
#[path = "../../../pop-out/examples/pages/quiet_app.rs"]
mod quiet_app;

/// The project that is open.
pub const PROJECT: &str = "p1";

/// What the main process says, by the name of the method in `window.electronAPI`.
#[derive(Debug, Clone, Deserialize)]
pub struct Given {
    /// Comes this many milliseconds after it was asked for.
    after: Option<f64>,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

pub type Answers = HashMap<String, Given>;

/// The app of one page. A clone is the same one.
#[derive(Clone)]
pub struct ExampleApp {
    pub stage: Stage,
    pub windows: WindowsApp,
    pub answers: Rc<RefCell<Answers>>,
    timers: Rc<PageTimers>,
    screens: Screens,
}

/// The browser's page. A page with no focus may not write to the clipboard, so this one only says that it has.
struct Page(Rc<PageTimers>);

impl Timers for Page {
    fn now(&self) -> f64 {
        self.0.now()
    }
    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        self.0.set_timeout(delay_ms, run)
    }
    fn clear_timeout(&self, timer: TimerId) {
        self.0.clear_timeout(timer);
    }
}

impl TaskDetailPage for Page {
    fn write_clipboard(&self, _: &str) {}
    fn copy_text(&self, _: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        std::future::ready(Ok(())).boxed_local()
    }
    fn refit_terminals(&self) {
        BrowserPage.refit_terminals();
    }
    fn next_frame(&self, run: Box<dyn FnOnce()>) -> Subscription {
        BrowserPage.next_frame(run)
    }
}

/// Where the stores run their work.
struct Work(Screens, Rc<PageTimers>);

impl shared::Host for Work {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.spawn(work);
    }
    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        let screens = self.0.clone();
        let ring = Box::new(move || {
            let _screens = screens.enter();
            ring();
        });
        self.1.set_timeout(f64::from(delay_ms), ring).into()
    }
    fn clear_timer(&self, timer: u64) {
        if let Ok(timer) = timer.try_into() {
            self.1.clear_timeout(timer);
        }
    }
}

impl Spawn for Work {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.spawn(work);
    }
}

/// Its number, its channel and what hears it.
type Listener = (usize, &'static str, Rc<dyn Fn(Value)>);

/// The main process. It writes down what it is asked, says what it was told to say, and opens every task that is asked
/// for on the board.
#[derive(Clone)]
struct Main {
    scene: Rc<Scene>,
    answers: Rc<RefCell<Answers>>,
    timers: Rc<PageTimers>,
    listeners: Rc<RefCell<Vec<Listener>>>,
    next: Rc<Cell<usize>>,
}

impl Main {
    fn push<Message: Push>(&self, message: &Message) {
        let message = serde_json::to_value(message).unwrap();
        let listeners = self.listeners.borrow().clone();
        for (_, channel, listener) in listeners {
            if channel == Message::CHANNEL {
                listener(message.clone());
            }
        }
    }

    /// A push of the real one never comes while the question is still being asked.
    fn open(&self, asked: RequestOpen) -> TaskDetailDestination {
        let host = asked.host;
        let push = OnOpenHere {
            project_id: asked.project_id,
            task_id: asked.task_id,
            host,
        };
        let main = self.clone();
        self.timers
            .set_timeout(0.0, Box::new(move || main.push(&push)));
        TaskDetailDestination::OpenHere {
            owner: TaskDetailOwner {
                web_contents_id: 1.into(),
                host,
            },
            closed_elsewhere: None,
        }
    }
}

/// The method of a call that the stage of the tests has no name for.
fn method(name: &'static str) -> &'static str {
    match name {
        SyncOwned::NAME => "taskDetailOwnership.syncOwned",
        ipc::BROWSER_POP_OUT_NAVIGATE => "browser.navigatePopOut",
        ipc::CONFIG_SET_SYNC => "config.setSync",
        ipc::SESSION_RESUME_ON_OPEN => "sessions.resumeOnOpen",
        ipc::TASK_LIST => "tasks.list",
        other => other,
    }
}

impl CoreLink for Main {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        if name == RequestOpen::NAME {
            let destination = self.open(read(&params));
            return std::future::ready(Ok(json!(destination))).boxed_local();
        }
        let answer = SceneCore(Rc::clone(&self.scene)).request(method(name), params);
        let asked = self.scene.lines.lock().unwrap().last().unwrap()[1].clone();
        let given = self.answers.borrow().get(asked.as_str().unwrap()).cloned();
        if let Some(Given { after, says }) = given {
            let scene = Rc::clone(&self.scene);
            let settle = move || {
                let outcome = match says {
                    Says::Ok { ok } => Ok(ok),
                    Says::Error { error } => Err(Failure::new("Error", &error)),
                };
                scene.settle_call(&asked, outcome);
            };
            if let Some(after) = after {
                self.timers.set_timeout(after, Box::new(settle));
            } else {
                settle();
            }
        }
        answer
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

impl Pushes for Main {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let (id, listeners) = (self.next.get(), Rc::clone(&self.listeners));
        self.next.set(id + 1);
        listeners.borrow_mut().push((id, channel, listener.into()));
        Subscription::new(move || listeners.borrow_mut().retain(|(known, ..)| *known != id))
    }
}

struct NoClock;

impl Clock for NoClock {
    fn now(&self) -> i64 {
        0
    }
}

/// What the windows do to the stores. It is `AppHost` with nothing behind the list of the projects.
struct Host(Rc<FakeApp>, Rc<Scene>, Screens);

impl WindowsHost for Host {
    fn now(&self) -> i64 {
        self.0.window.now.get()
    }
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.2.spawn(work);
    }
    fn add_toast(&self, toast: NewToast) {
        self.0.toasts.add_toast(toast);
    }
    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.1.note(json!(["reported", area, operation]));
    }
    fn open_project(&self, project_id: &str) {
        self.1.note(json!(["opened project", project_id]));
    }
    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        self.0
            .app
            .board
            .load_archived_tasks()
            .map(drop)
            .boxed_local()
    }
    fn show_board_of_task(&self, task_id: &str) {
        self.0.app.board.show_board_of_task(task_id);
    }
    fn set_detail_task_id(&self, task_id: Option<&str>) {
        let replica = &self.0.app.replica;
        replica.set_detail_task_id(task_id, DetailOptions::default());
    }
    fn clear_conversation(&self) {
        self.0.app.replica.set_conversation_session_id(None, None);
    }
    fn resume_on_open(&self, task_id: &str, project_id: &str) {
        self.0.app.replica.resume_on_open(task_id, Some(project_id));
    }
    fn set_browser_open(&self, owner_key: &str, open: bool, options: &BrowserOpenOptions) {
        self.0
            .app
            .sessions
            .set_browser_open(owner_key, open, options);
    }
    fn close_browser_for_task(&self, task_id: &str, project_id: &str) {
        let (task_id, project_id) = (task_id.to_owned(), Some(project_id.to_owned()));
        let app = &self.0.app;
        let window = Rc::clone(&self.0.window) as _;
        drop(close_browser_for_task(
            &app.core,
            &window,
            &app.sessions,
            task_id,
            project_id,
        ));
    }
    fn save_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.0
            .configs
            .save_workspace_for_project(project_id, workspace);
    }
    fn flush_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.0
            .configs
            .flush_workspace_for_project(project_id, workspace);
    }
}

impl ExampleApp {
    /// Only inside the page. The project is open and has nothing on its board.
    pub fn new(screens: Screens, layers: WindowManagers, answers: Answers) -> Self {
        let (scene, timers) = (Rc::<Scene>::default(), Rc::<PageTimers>::default());
        let answers = Rc::new(RefCell::new(answers));
        let main = Main {
            scene: Rc::clone(&scene),
            answers: Rc::clone(&answers),
            timers: Rc::clone(&timers),
            listeners: Rc::default(),
            next: Rc::default(),
        };
        let core = Core::new(main.clone());
        let work = Rc::new(Work(screens.clone(), Rc::clone(&timers)));
        let page = Rc::new(Page(Rc::clone(&timers)));
        let fake = Rc::new(FakeApp::around(work, core.clone(), page));
        let project = json!({
            "id": PROJECT, "name": "p1", "path": "/mock/project", "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": null, "position": 0,
            "last_opened": "2026-04-30T00:00:00Z", "created_at": "2026-04-30T00:00:00Z",
        });
        let projects = &fake.app.projects;
        projects.set(|state| state.current_project = Some(Shared::new(read(&project))));
        let board = fake.app.board.store();
        board.set(|state| state.archived_fully_loaded = true);
        let window = Rc::new(BrowserWindow);
        let trace = Rc::new(TerminalTrace::new(false, Rc::new(NoClock)));
        let gate = ManagerResizeGate::new(
            Rc::clone(&window) as _,
            Rc::clone(&timers) as _,
            Rc::clone(&window) as _,
            Rc::clone(&trace),
        );
        let is_hidden = || page::document().is_some_and(|document| document.hidden());
        let stage = Stage { scene, fake };
        let fake = &stage.fake;
        let host = Host(Rc::clone(fake), Rc::clone(&stage.scene), screens.clone());
        let windows = WindowsApp::new(WindowsParts {
            layers,
            host: Rc::new(host),
            views: Rc::<Views>::default(),
            core,
            pushes: Rc::new(main),
            resizes: WindowTerminalResizes::new(
                gate,
                Rc::clone(&window) as _,
                Rc::clone(&window) as _,
            ),
            layouts: TerminalLayouts::new(
                Rc::clone(&timers) as _,
                window,
                trace,
                Box::new(is_hidden),
            ),
            timers: Rc::clone(&timers) as _,
            closing: Rc::default(),
            overlays: outside(&stage).overlay_gate(),
            board: fake.app.board.store().clone(),
            sessions: fake.app.replica.store().clone(),
            configs: fake.configs.store().clone(),
            projects: fake.app.projects.clone(),
            pop_outs: fake.app.pages.pop_outs.clone(),
        });
        Self {
            stage,
            windows,
            answers,
            timers,
            screens,
        }
    }
}

fn outside(stage: &Stage) -> PageOutside {
    PageOutside {
        scene: SceneOutside(stage.fake.toasts.clone(), Rc::clone(&stage.scene)),
        page: Example::default(),
    }
}

/// Gives the app to the page that calls it.
pub fn use_app(app: &ExampleApp) {
    let (stage, windows) = (&app.stage, &app.windows);
    let fake = &stage.fake;
    use_windows_app_provider(|| windows.clone());
    use_task_detail_app_provider(|| fake.app.clone());
    use_outside_provider(|| Rc::new(outside(stage)));
    use_core_provider(|| windows.core.clone());
    use_context_provider(|| GitWorkStates::new(fake.window.clone(), app.timers.clone()));
    let base_refs = use_context_provider(|| BaseRefs::new(fake.window.clone()));
    use_context_provider(|| {
        let window = &fake.window;
        BranchSettingsPage {
            window: window.clone(),
            branches: Rc::new(GitBranches::new(
                window.clone(),
                window.clone(),
                window.clone(),
            )),
            probes: ProjectProbes::new(window.clone(), window.clone(), window.clone()),
            base_refs,
        }
    });
    use_pop_out_app_provider(quiet_app::quiet_app);
    use_context_provider(|| Rc::clone(&stage.scene));
    use_context_provider(|| fake.veil.clone());
    use_context_provider(|| fake.elsewhere.panes());
    use_context_provider(|| fake.app.pages.clone());
    use_context_provider(|| {
        let work = Work(app.screens.clone(), Rc::clone(&app.timers));
        links(windows, &fake.app.replica, &stage.scene, Rc::new(work))
    });
    use_context_provider(|| Shortcuts {
        config: windows.configs.clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_hook(|| {
        let sessions = show_store(fake.app.replica.store(), &SESSIONS);
        Rc::new((sessions, show_store(fake.app.board.store(), &BOARD)))
    });
}

/// Gives a page an app with three tasks, one of which has an agent.
pub fn use_example_app() -> WindowsApp {
    let app = use_hook(|| {
        let app = ExampleApp::new(Screens::here(), window_managers(), Answers::new());
        let tasks = [
            ("middleware", "Extract auth middleware"),
            ("client", "Generate API client types"),
            ("login", "Add user auth flow"),
        ];
        let tasks = tasks.map(|(id, title)| {
            let mut whole: Value = serde_json::from_str(include_str!("task.json")).unwrap();
            whole["id"] = json!(id);
            whole["title"] = json!(title);
            Shared::new(read::<Task>(&whole))
        });
        let board = &app.windows.board;
        board.set(|state| state.tasks = Shared::new(tasks.to_vec()));
        let session = json!({
            "id": "session", "taskId": "middleware", "projectId": PROJECT, "pid": null, "status": "running",
            "shell": "bash", "cwd": "/mock/project", "startedAt": "2026-10-20T17:00:00.000Z", "exitCode": null,
            "resuming": false, "agentSessionId": null,
        });
        put_sessions(&app.stage, &[json!([session])]);
        app
    });
    use_app(&app);
    app.windows
}
