//! The app around a part of the Workflows page: that of the board's example, with stores for the workflows, the page,
//! the monitor and the updates that a walk fills and answers.

use std::cell::{Cell, RefCell};
use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::{Failure, Request};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, SearchHit, SerializedWorkspace};
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::outside::{use_outside, use_outside_provider};
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_kit::link::{
    Answer, Core, CoreLink, FakeCore, Following, RawUpdate, use_core_provider,
};
use kangentic_ui_pop_out::app::{Pushes, use_pop_out_app_provider};
use kangentic_ui_stores::knowledge_graph::KnowledgeGraph;
use kangentic_ui_stores::monitor::Monitor;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::updater::{Updater, UpdaterState};
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_stores::workflows::{Workflows, WorkflowsState};
use kangentic_ui_stores::workflows_page::{WorkflowsPage, WorkflowsPageState, WorkflowsPageView};
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_stores_board::{Store, Subscription};
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::minute_clock::MinuteClock;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    BoardTaskDetail, ConversationInput, ConversationView, ManagedWindow, TaskWorkflowPanelInput,
    WindowViews, WindowsApp, WindowsHost, WindowsParts, use_windows_app_provider, window_managers,
};
use kangentic_ui_workflows::app::{WorkflowsApp, WorkflowsParts, use_workflows_app_provider};
use kangentic_ui_workflows::progress::task_workflow_panel::TaskWorkflowPanel;
use kangentic_window_api::messages::pop_out::Focus;
use kangentic_window_api::messages::search::Everything;
use kangentic_window_api::messages::sessions::{GetActivityStats, SetFocused};
use kangentic_window_api::messages::{monitor, task_detail_ownership, tasks};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::app::main_process::MainProcess;
use super::app::read;
use super::dialogs::WalkDialogs;
use super::others::Others;
use super::outside::WalkOutside;
use super::quiet_app::quiet_app;
use super::shared_outside::Example;
use super::window::WalkWindow;

/// Puts the fields a walk names over those of a state.
macro_rules! lay_over {
    ($state:expr, $data:expr; $($field:ident $name:literal),* $(,)?) => {
        for (name, value) in $data.as_object().into_iter().flatten() {
            match name.as_str() {
                $($name => $state.$field = read(value),)*
                _ => tracing::error!(name, "nothing fills this"),
            }
        }
    };
}

pub fn fill_workflows(state: &mut WorkflowsState, data: &Value) {
    lay_over!(state, data;
        project_id "projectId", summaries "summaries", entries "entries", entries_loaded "entriesLoaded",
        entries_load_failed "entriesLoadFailed", superseded_by "supersededBy", view_project_id "viewProjectId",
        selected_workflow_id "selectedWorkflowId", detail "detail", selected_task_key "selectedTaskKey",
        home_summaries "homeSummaries", agent_unavailable "agentUnavailable",
        agent_setup_needed "agentSetupNeeded", agent_starts_on_request "agentStartsOnRequest",
        agent_pane_session_id "agentPaneSessionId", agent_pane_collapsed "agentPaneCollapsed");
}

pub fn fill_workflows_page(state: &mut WorkflowsPageState, data: &Value) {
    let mut data = data.clone();
    if let Some(view) = data.as_object_mut().and_then(|data| data.remove("view")) {
        state.view = if view["kind"] == json!("workflow") {
            WorkflowsPageView::Workflow {
                home_project_id: read(&view["homeProjectId"]),
                workflow_id: read(&view["workflowId"]),
            }
        } else {
            WorkflowsPageView::List
        };
    }
    lay_over!(state, data; page_open "pageOpen", origin "origin");
}

pub fn fill_updater(state: &mut UpdaterState, data: &Value) {
    lay_over!(state, data;
        status "status", page_open "pageOpen", history "history", expanded_versions "expandedVersions",
        checking "checking", landing "landing", previous_version "previousVersion");
}

/// The time of the walks, which stands still.
struct Still(i64);

impl Clock for Still {
    fn now(&self) -> i64 {
        self.0
    }
}

struct Host {
    page: BoardPage,
}

impl WindowsHost for Host {
    fn now(&self) -> i64 {
        self.page.window.now()
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.page.window.spawn(work);
    }

    fn add_toast(&self, toast: NewToast) {
        self.page.toasts.add_toast(toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.page.window.report_failure(area, operation, error);
    }

    fn open_project(&self, _: &str) {}

    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        std::future::ready(()).boxed_local()
    }

    fn show_board_of_task(&self, _: &str) {}

    fn set_detail_task_id(&self, _: Option<&str>) {}

    fn clear_conversation(&self) {}

    fn resume_on_open(&self, _: &str, _: &str) {}

    fn set_browser_open(&self, _: &str, _: bool, _: &BrowserOpenOptions) {}

    fn close_browser_for_task(&self, _: &str, _: &str) {}

    fn save_workspace_for_project(&self, _: &str, _: SerializedWorkspace) {}

    fn flush_workspace_for_project(&self, _: &str, _: SerializedWorkspace) {}
}

/// Only the board's layer draws these, and no walk has it.
struct Views;

impl WindowViews for Views {
    fn use_conversation(&self, _: ConversationInput) -> ConversationView {
        unreachable!("no walk opens a conversation")
    }

    fn command_terminal(
        &self,
        _: kangentic_ui_stores_board::Shared<ManagedWindow>,
        _: bool,
    ) -> Element {
        VNode::empty()
    }

    fn task_detail(&self, _: BoardTaskDetail) -> Element {
        VNode::empty()
    }

    fn task_workflow_panel(&self, of: TaskWorkflowPanelInput) -> Element {
        rsx! {
            TaskWorkflowPanel { task: of.task, task_project_id: of.task_project_id, onclose: of.onclose }
        }
    }

    fn runnable_shortcuts(
        &self,
        _: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        unreachable!("no walk draws the window of a task")
    }
}

type Listeners = Rc<RefCell<Vec<(u32, &'static str, Rc<dyn Fn(Value)>)>>>;

/// What the main process says by itself, when a walk makes it.
#[derive(Default)]
pub struct WalkPushes {
    next_id: Cell<u32>,
    listeners: Listeners,
}

impl WalkPushes {
    pub fn push(&self, channel: &str, what: &Value) {
        let listeners = self.listeners.borrow().clone();
        for (_, _, hear) in listeners.iter().filter(|(_, heard, _)| *heard == channel) {
            hear(what.clone());
        }
    }
}

impl Pushes for WalkPushes {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        self.listeners
            .borrow_mut()
            .push((id, channel, Rc::from(listener)));
        let listeners = self.listeners.clone();
        Subscription::new(move || listeners.borrow_mut().retain(|(kept, ..)| *kept != id))
    }
}

fn silent() -> Failure {
    Failure::new("NoAnswer", "Nothing answers here")
}

/// The core of a walk. It answers these as late as the walk says, and the rest at once.
struct WalkCore {
    at_once: FakeCore,
    main: Rc<MainProcess>,
}

impl WalkCore {
    fn late<T: DeserializeOwned + Serialize + 'static>(
        &self,
        name: &'static str,
        asked: Value,
    ) -> Answer {
        let Some(answer) = self.main.answer::<T>(name, asked) else {
            return ready(Err(silent())).boxed_local();
        };
        let answer = answer.map(|answer| match answer {
            Ok(answer) => Ok(json!(answer)),
            Err(error) => Err(Failure::new("Error", error.message)),
        });
        answer.boxed_local()
    }
}

impl CoreLink for WalkCore {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        if name == Everything::NAME {
            self.late::<Vec<SearchHit>>("search.everything", json!([params["input"]]))
        } else if name == OpenExternal::NAME {
            self.late::<()>("shell.openExternal", json!([params["url"]]))
        } else if name == Focus::NAME {
            let window = &params["descriptor"];
            self.late::<bool>("popOut.focus", json!([window["kind"], window["params"]]))
        } else {
            self.at_once.request(name, params)
        }
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        self.at_once.follow(topic, hear)
    }
}

/// What the screens ask the core themselves, answered by the walk.
fn core(main: &Rc<MainProcess>) -> Core {
    let core = FakeCore::default();
    core.answer(|_: GetActivityStats| Ok(None));
    let asked_main = main.clone();
    core.answer(move |asked: monitor::GetTaskDetail| {
        let answer = asked_main.answer_now(
            "monitor.getTaskDetail",
            json!([asked.project_id, asked.task_id]),
        );
        answer.unwrap_or(Ok(None))
    });
    let asked_main = main.clone();
    core.answer(move |asked: SetFocused| {
        asked_main.tell("sessions.setFocused", json!([asked.session_ids]));
        Ok(())
    });
    let asked_main = main.clone();
    core.answer(move |asked: tasks::Move| {
        let answer = asked_main.answer_now("tasks.move", json!([asked.input, asked.project_id]));
        answer.unwrap_or_else(|| Err(silent()))
    });
    let asked_main = main.clone();
    core.answer(move |asked: tasks::Delete| {
        let answer = asked_main.answer_now("tasks.delete", json!([asked.id, asked.project_id]));
        answer.unwrap_or_else(|| Err(silent()))
    });
    let asked_main = main.clone();
    core.answer(move |asked: task_detail_ownership::RequestOpen| {
        let asked = json!([asked.project_id, asked.task_id, asked.host]);
        let answer = asked_main.answer_now("taskDetailOwnership.requestOpen", asked);
        answer.unwrap_or_else(|| Err(silent()))
    });
    let asked_main = main.clone();
    core.answer(move |asked: task_detail_ownership::SyncOwned| {
        asked_main.tell(
            "taskDetailOwnership.syncOwned",
            json!([asked.host, asked.entries]),
        );
        Ok(())
    });
    Core::new(WalkCore {
        at_once: core,
        main: main.clone(),
    })
}

fn windows_app(page: &BoardPage, overlays: OverlayGate, pushes: Rc<WalkPushes>) -> WindowsApp {
    let timers = Rc::new(PageTimers::default());
    let window = Rc::new(BrowserWindow);
    let trace = Rc::new(TerminalTrace::new(false, Rc::new(Still(0))));
    let gate = ManagerResizeGate::new(
        Rc::clone(&window) as _,
        Rc::clone(&timers) as _,
        Rc::clone(&window) as _,
        Rc::clone(&trace),
    );
    let layers = window_managers();
    // The page keeps its windows, and a walk starts with none.
    layers
        .workflows
        .store()
        .set(|state| *state = Default::default());
    let is_hidden = || page::document().is_some_and(|document| document.hidden());
    WindowsApp::new(WindowsParts {
        layers,
        host: Rc::new(Host { page: page.clone() }),
        views: Rc::new(Views),
        core: page.core.clone(),
        pushes,
        resizes: WindowTerminalResizes::new(gate, Rc::clone(&window) as _, Rc::clone(&window) as _),
        layouts: TerminalLayouts::new(Rc::clone(&timers) as _, window, trace, Box::new(is_hidden)),
        timers,
        closing: Rc::default(),
        overlays,
        board: page.board.store().clone(),
        sessions: page.sessions.store().clone(),
        configs: page.configs.store().clone(),
        projects: page.projects.store().clone(),
        pop_outs: page.pop_outs.store().clone(),
    })
}

/// The page of the board's example with stores that `window` answers for.
fn walk_page(under: &BoardPage, core: Core, window: &Rc<WalkWindow>, data: &Value) -> BoardPage {
    if data["settingsOpen"] == json!(true) {
        under.configs.set(|state| state.settings_open = true);
    }
    if let Some(version) = data.get("appVersion") {
        under.configs.set(|state| state.app_version = read(version));
    }
    let workflows = Workflows::new(
        Store::default(),
        window.clone(),
        under.session_replica.clone(),
    );
    workflows.set(|state| fill_workflows(state, &data["flows"]));
    let workflows_page = WorkflowsPage::new(
        Store::default(),
        window.clone(),
        (workflows.clone(), under.pop_outs.clone()),
    );
    workflows_page.set(|state| fill_workflows_page(state, &data["flowsPage"]));
    let project_store = under.projects.store().clone();
    let projects = Projects::new(project_store, window.clone(), under.configs.clone());
    BoardPage::new(BoardParts {
        core,
        window: under.window.clone(),
        board: under.board.clone(),
        sessions: under.sessions.clone(),
        session_replica: under.session_replica.clone(),
        configs: under.configs.clone(),
        projects,
        workflows,
        workflows_page,
        backlog: under.backlog.clone(),
        ssh: under.ssh.clone(),
        toasts: under.toasts.clone(),
        pop_outs: under.pop_outs.clone(),
        session_updates: under.session_updates.clone(),
        others: under.others.clone(),
    })
}

/// What a walk changes while it plays.
#[derive(Clone)]
pub struct WalkApp {
    pub app: WorkflowsApp,
    pub pushes: Rc<WalkPushes>,
    pub dialogs: WalkDialogs,
}

/// Gives a component below all that the workflows need. `under` is the page of the board's example.
pub fn use_walk_app(
    under: &BoardPage,
    data: &Value,
    answers: &Value,
    main: &Rc<MainProcess>,
) -> WalkApp {
    let core = use_core_provider(|| core(main));
    let window = use_hook(|| {
        Rc::new(WalkWindow {
            under: under.window.clone(),
            main: main.clone(),
            windows: window_managers().workflows,
            configs: RefCell::new(Some(under.configs.clone())),
            next_id: Cell::default(),
        })
    });
    let page = use_board_page_provider(|| walk_page(under, core, &window, data));
    let overlays = use_hook(OverlayGate::default);
    let under_outside = use_outside();
    use_outside_provider(|| {
        Rc::new(WalkOutside {
            under: under_outside,
            overlays: overlays.clone(),
            page: page.clone(),
            fields: Example::default(),
        })
    });
    let pushes = use_hook(|| Rc::new(WalkPushes::default()));
    let windows = use_windows_app_provider(|| windows_app(&page, overlays.clone(), pushes.clone()));
    use_context_provider(|| {
        TerminalInitQueue::new(
            Rc::new(PageTimers::default()),
            Rc::new(BrowserWindow),
            Rc::default(),
            Box::new(|| false),
        )
    });
    let dialogs = use_hook(|| WalkDialogs::new(&page, answers));
    dialogs.provide();
    use_pop_out_app_provider(quiet_app);
    let app = use_workflows_app_provider(|| {
        let finds = TerminalFindRegistry::default();
        let reasons = Rc::new(ReasonStarts::default());
        let monitor = Monitor::new(Store::default(), window.clone(), reasons.clone());
        monitor.set(|state| {
            state.monitor_open = data["monitor"]["monitorOpen"] == json!(true);
        });
        let updater = Updater::new(Store::default(), window.clone());
        updater.set(|state| fill_updater(state, &data["updater"]));
        let clock = Rc::new(Still(page.window.now()));
        WorkflowsApp::new(WorkflowsParts {
            board: page.clone(),
            monitor,
            updater,
            graph: KnowledgeGraph::new(Store::default(), window.clone()),
            usage: UsageDashboard::new(Store::default(), window.clone(), page.configs.clone()),
            windows: windows.layers.workflows.clone(),
            overlays,
            finds: finds.clone(),
            page_backs: Rc::default(),
            minutes: MinuteClock::new(clock, Rc::new(PageTimers::default())),
            reasons,
            others: Rc::new(Others {
                main: main.clone(),
                finds,
            }),
        })
    });
    WalkApp {
        app,
        pushes,
        dialogs,
    }
}
