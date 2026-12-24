//! An app with a project and some tasks, for the windows of an example page. What other crates draw in a window is a
//! plain text here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::{
    OnOpenHere, RequestOpen, SyncOwned,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Project, SerializedWorkspace, Task, TaskDetailDestination, TaskDetailOwner};
use kangentic_ui_common::page;
use kangentic_ui_common::portal::Draw;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_helpers_board::overlay_gate::OverlayGate;
use kangentic_ui_helpers_board::page::Clock;
use kangentic_ui_helpers_board::terminal_grid_registry::TerminalTrace;
use kangentic_ui_helpers_text::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::use_cross_project_page::AppPages;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::pop_out::app::Pushes;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_stores_board::{BoardState, SessionState, Shared, Store, Subscription};
use kangentic_ui_windows::components::WindowTitleBar;
use kangentic_ui_windows::terminal::browser::BrowserWindow;
use kangentic_ui_windows::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_windows::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_windows::{
    BoardTaskDetail, ConversationBodyLook, ConversationInput, ConversationView, ManagedWindow, WindowViews,
    WindowsApp, WindowsHost, WindowsParts, use_windows_app, use_windows_app_provider, window_managers,
};
use serde_json::{Value, json};

pub const PROJECT: &str = "example";

/// Kept through a live update, as every state of the app has to be.
static STORES: GlobalSignal<Stores> = Signal::global(Stores::new);

#[derive(Clone)]
struct Stores {
    board: Store<BoardState>,
    sessions: Store<SessionState>,
    configs: Store<ConfigState>,
    projects: Store<ProjectsState>,
    pop_outs: Store<PopOutState>,
}

fn task(id: &str, title: &str) -> Option<Shared<Task>> {
    let mut whole: Value = serde_json::from_str(include_str!("task.json")).ok()?;
    whole["id"] = json!(id);
    whole["title"] = json!(title);
    serde_json::from_value(whole).ok().map(Shared::new)
}

fn project() -> Option<Shared<Project>> {
    let whole = json!({
        "id": PROJECT, "name": "Example", "path": "/example", "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0, "last_opened": "",
        "created_at": "",
    });
    serde_json::from_value(whole).ok().map(Shared::new)
}

impl Stores {
    fn new() -> Self {
        let stores = Self {
            board: Store::default(),
            sessions: Store::default(),
            configs: Store::default(),
            projects: Store::default(),
            pop_outs: Store::default(),
        };
        let tasks = [
            ("middleware", "Extract auth middleware"),
            ("client", "Generate API client types"),
            ("login", "Add user auth flow"),
        ];
        let tasks = tasks.into_iter().filter_map(|(id, title)| task(id, title));
        stores.board.set(|state| {
            state.tasks = Shared::new(tasks.collect());
            state.archived_fully_loaded = true;
        });
        stores.projects.set(|state| state.current_project = project());
        stores
    }
}

#[derive(Clone)]
struct Host {
    stores: Stores,
    screens: Screens,
}

impl WindowsHost for Host {
    #[expect(clippy::cast_possible_truncation, reason = "whole milliseconds")]
    fn now(&self) -> i64 {
        js_sys::Date::now() as i64
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn add_toast(&self, toast: NewToast) {
        tracing::info!(title = ?toast.title, "a toast");
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        tracing::error!(area, operation, error = error.message, "a failure");
    }

    fn open_project(&self, _: &str) {}

    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        std::future::ready(()).boxed_local()
    }

    fn set_detail_task_id(&self, task_id: Option<&str>) {
        let task_id = task_id.map(str::to_owned);
        self.stores.sessions.set(|state| state.detail_task_id = task_id);
    }

    fn clear_conversation(&self) {
        self.stores
            .sessions
            .set(|state| state.conversation_session_id = None);
    }

    fn resume_on_open(&self, _: &str, _: &str) {}

    fn set_browser_open(&self, _: &str, _: bool, _: &BrowserOpenOptions) {}

    fn save_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.stores.configs.set(|state| {
            let mut config = (*state.config).clone();
            config
                .workspace_by_project
                .insert(project_id.to_owned(), workspace);
            state.config = Shared::new(config);
        });
    }

    fn flush_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.save_workspace_for_project(project_id, workspace);
    }
}

/// Its number, its channel and what hears it.
type Listener = (usize, &'static str, Rc<dyn Fn(Value)>);

/// The main process: every task that is asked for opens on the board.
#[derive(Clone, Default)]
struct MainProcess {
    listeners: Rc<RefCell<Vec<Listener>>>,
    next: Rc<Cell<usize>>,
}

impl MainProcess {
    fn push<Message: Push>(&self, message: &Message) {
        let Ok(message) = serde_json::to_value(message) else {
            return;
        };
        let listeners = self.listeners.borrow().clone();
        for (_, channel, listener) in listeners {
            if channel == Message::CHANNEL {
                listener(message.clone());
            }
        }
    }

    fn core(&self) -> FakeCore {
        let (core, main) = (FakeCore::default(), self.clone());
        core.answer(move |asked: RequestOpen| {
            main.push(&OnOpenHere {
                project_id: asked.project_id,
                task_id: asked.task_id,
                host: asked.host,
            });
            let owner = TaskDetailOwner {
                web_contents_id: 1.into(),
                host: asked.host,
            };
            Ok(TaskDetailDestination::OpenHere {
                owner,
                closed_elsewhere: None,
            })
        });
        core.answer(|_: SyncOwned| Ok(()));
        core
    }
}

impl Pushes for MainProcess {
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

struct Views;

impl WindowViews for Views {
    fn use_conversation(&self, of: ConversationInput) -> ConversationView {
        let mut copied = use_signal(|| false);
        let copy_markdown = use_callback(move |()| copied.set(true));
        let jump_to_start = use_callback(|()| tracing::info!("jump to the start"));
        ConversationView {
            has_response: true,
            task_id: Some("middleware".to_owned()),
            task_title: "Extract auth middleware".to_owned(),
            copied: copied(),
            copy_markdown,
            jump_to_start: Some(jump_to_start),
            body: Draw::from(move |look: ConversationBodyLook| {
                rsx! {
                    div { class: "flex-1 min-h-0 p-4 text-sm text-fg-muted", tabindex: "-1",
                        "The conversation of {of.anchor_session_id}. Follows new messages: {look.auto_follow_new_messages}"
                    }
                }
            }),
        }
    }

    fn command_terminal(&self, window: Shared<ManagedWindow>, _is_maximized: bool) -> Element {
        rsx! {
            div { class: "h-full p-4 text-sm text-fg-muted", tabindex: "-1", {window.anchor.clone()} }
        }
    }

    fn task_detail(&self, of: BoardTaskDetail) -> Element {
        rsx! {
            TaskWindow { of }
        }
    }
}

#[component]
fn TaskWindow(of: BoardTaskDetail) -> Element {
    let closers = use_windows_app().layers.closers.clone();
    let (window_id, request_close) = (of.window_id.clone(), of.request_close);
    use_hook({
        let (closers, window_id) = (closers.clone(), window_id.clone());
        move || closers.register(&window_id, move || request_close.call(()))
    });
    use_drop(move || closers.unregister(&window_id));
    rsx! {
        div { class: "flex h-full w-full flex-col overflow-hidden",
            WindowTitleBar {
                title: of.task.title.clone(),
                window_id: of.window_id,
                is_maximized: of.is_maximized,
                onpress: of.title_bar_pointer_down,
                onclose: of.request_close,
            }
            textarea {
                class: "flex-1 min-h-0 bg-surface p-4 text-sm text-fg",
                initial_value: "Text in here stays when another window comes to the front.",
            }
        }
    }
}

fn windows_app(stores: &Stores) -> WindowsApp {
    let timers = Rc::new(PageTimers::default());
    let window = Rc::new(BrowserWindow);
    let trace = Rc::new(TerminalTrace::new(false, Rc::new(NoClock)));
    let gate = ManagerResizeGate::new(
        Rc::clone(&window) as _,
        Rc::clone(&timers) as _,
        Rc::clone(&window) as _,
        Rc::clone(&trace),
    );
    let main = MainProcess::default();
    let is_hidden = || page::document().is_some_and(|document| document.hidden());
    WindowsApp::new(WindowsParts {
        layers: window_managers(),
        host: Rc::new(Host {
            stores: stores.clone(),
            screens: Screens::here(),
        }),
        views: Rc::new(Views),
        core: Core::new(main.core()),
        pushes: Rc::new(main),
        resizes: WindowTerminalResizes::new(gate, Rc::clone(&window) as _, Rc::clone(&window) as _),
        layouts: TerminalLayouts::new(Rc::clone(&timers) as _, window, trace, Box::new(is_hidden)),
        timers,
        closing: Rc::default(),
        overlays: OverlayGate::default(),
        board: stores.board.clone(),
        sessions: stores.sessions.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        pop_outs: stores.pop_outs.clone(),
    })
}

/// Gives the app to the page that calls it.
pub fn use_example_app() -> WindowsApp {
    let app = use_windows_app_provider(|| windows_app(&STORES.peek()));
    use_core_provider(|| app.core.clone());
    use_context_provider(|| Shortcuts {
        config: app.configs.clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_context_provider(|| AppPages {
        usage: Store::default(),
        monitor: Store::default(),
        knowledge_graph: Store::default(),
        workflows: Store::default(),
        announcements: Store::default(),
        updater: Store::default(),
        pop_outs: app.pop_outs.clone(),
        close: Rc::new(|_| {}),
    });
    app
}
