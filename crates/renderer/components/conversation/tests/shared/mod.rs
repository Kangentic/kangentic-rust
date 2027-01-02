//! An app with real stores around the layout, and no main process behind it. The tests and the example pages both
//! use it. It stands on that of the dialogs.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

#[path = "../../../dialogs/forms/tests/shared/mod.rs"]
pub mod dialogs;
pub mod elsewhere;
mod pop_outs;
mod state;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_ui_conversation::app::{
    DevBuild, LayoutApp, LayoutParts, RestartRequests, use_layout_app_provider,
};
use kangentic_ui_hooks::input::InputPage;
use kangentic_ui_hooks::input::use_command_bar::CommandBarPage;
use kangentic_ui_hooks::input::use_cycle_shortcuts::CyclePage;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::projects::use_cross_project_page::{AppPages, CrossProjectPage};
use kangentic_ui_hooks::terminal::use_focused_sessions_sync::FocusedSessionsPage;
use kangentic_ui_hooks::terminal::use_mobile_terminal_streams_sync::MobileStreamsPage;
use kangentic_ui_hooks::terminal::use_terminal_resize::TerminalPanelPage;
use kangentic_ui_pop_out::app::{PopOutApp, use_pop_out_app_provider};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::announcements::Announcements;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraph;
use kangentic_ui_stores::monitor::Monitor;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica};
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::{Frames, Timers};
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use serde_json::json;

use dialogs::{FakeApp, FakeWindow, StillPage};
use elsewhere::FakeElsewhere;
use window::CommandWindow;

/// The time and the keys of a page. The tests have ones of their own, and the example pages the browser's.
#[derive(Clone)]
pub struct Page {
    pub timers: Rc<dyn Timers>,
    pub frames: Rc<dyn Frames>,
    pub clock: Rc<dyn Clock>,
    pub input: Rc<dyn InputPage>,
}

/// What a development build restarts with.
struct Restart {
    window: Rc<FakeWindow>,
    requester: Requester,
}

/// What a toast calls to restart a development build.
pub type Requester = Rc<RefCell<Option<Box<dyn Fn()>>>>;

impl RestartRequests for Restart {
    fn set_requester(&self, requester: Box<dyn Fn()>) -> Registration {
        self.requester.replace(Some(requester));
        let window = self.window.clone();
        window.asked.borrow_mut().push(("setRequester", json!([])));
        Registration::new(move || window.asked.borrow_mut().push(("dropRequester", json!([]))))
    }

    fn perform(&self) -> LocalBoxFuture<'static, ()> {
        let window = self.window.clone();
        async move { window.asked.borrow_mut().push(("app.restart", json!([]))) }.boxed_local()
    }
}

/// What makes an app another one than 0.74.0 on Windows.
#[derive(Debug, Clone, Default)]
pub struct Build {
    pub is_mac: bool,
    pub is_dev: bool,
    pub preview_task_title: Option<String>,
}

#[derive(Clone)]
pub struct FakeLayout {
    pub dialogs: FakeApp,
    pub elsewhere: Rc<FakeElsewhere>,
    pub app: LayoutApp,
    pub pop_outs: PopOuts,
    pub restart: Requester,
    pages: AppPages,
    command_bar: CommandBarPage,
    terminal_panel: TerminalPanelPage,
    cycle: CyclePage,
    focused_sessions: FocusedSessionsPage,
    mobile_streams: MobileStreamsPage,
    shortcuts: Shortcuts,
    pop_out_app: PopOutApp,
}

impl FakeLayout {
    pub fn new(dialogs: FakeApp, page: &Page, build: Build) -> Self {
        let window = dialogs.window.clone();
        let stores = &dialogs.app;
        let configs = stores.configs.clone();
        let sessions = Sessions::new(stores.sessions.clone(), window.clone());
        let announcements = Announcements::new(Store::default(), window.clone());
        let updater = Updater::new(Store::default(), window.clone());
        let usage = UsageDashboard::new(Store::default(), window.clone(), configs.clone());
        let monitor = Monitor::new(Store::default(), window.clone(), Rc::default());
        let knowledge_graph = KnowledgeGraph::new(Store::default(), window.clone());
        let pop_outs = PopOuts::new(Store::default(), window.clone());
        let neighbors = SessionNeighbors {
            configs: configs.clone(),
            updater: updater.clone(),
            reasons: Rc::default(),
        };
        let replica = SessionReplica::new(stores.sessions.clone(), window.clone(), neighbors);
        let workflows = Workflows::new(stores.workflows.clone(), window.clone(), replica);
        let workflows_page = WorkflowsPage::new(
            Store::default(),
            window.clone(),
            (workflows, pop_outs.clone()),
        );
        let elsewhere = Rc::new(FakeElsewhere::default());
        let restart = Requester::default();
        let dev = build.is_dev.then(|| DevBuild {
            restart: Rc::new(Restart {
                window: window.clone(),
                requester: restart.clone(),
            }),
            preview_task_title: build.preview_task_title,
        });
        let app = LayoutApp::new(LayoutParts {
            toasts: dialogs.toasts.clone(),
            configs: configs.clone(),
            projects: stores.projects.clone(),
            board: stores.board.clone(),
            sessions: sessions.clone(),
            workflows: stores.workflows.clone(),
            announcements,
            updater,
            usage,
            monitor,
            knowledge_graph,
            workflows_page,
            clock: page.clock.clone(),
            is_mac: build.is_mac,
            dev,
            elsewhere: elsewhere.clone(),
        });
        elsewhere.app.replace(Some(app.clone()));

        let pages = AppPages {
            usage: app.usage.store().clone(),
            monitor: app.monitor.store().clone(),
            knowledge_graph: app.knowledge_graph.store().clone(),
            workflows: app.workflows_page.store().clone(),
            announcements: app.announcements.store().clone(),
            updater: app.updater.store().clone(),
            pop_outs: pop_outs.store().clone(),
            close: {
                let app = app.clone();
                Rc::new(move |page| match page {
                    CrossProjectPage::Usage => app.usage.close(),
                    CrossProjectPage::Monitor => app.monitor.close(),
                    CrossProjectPage::KnowledgeGraph => app.knowledge_graph.close(),
                    CrossProjectPage::Workflows => app.workflows_page.close(),
                })
            },
        };
        let trace = Rc::new(TerminalTrace::new(false, page.clock.clone()));
        let failures = Rc::new(RendererFailures::new(String::new));
        let webgl = WebglAttachments::new(Rc::new(StillPage), trace.clone(), failures);
        let focused = Rc::new(FocusedTerminals::new(trace.clone()));
        let (session_state, project_state) =
            (stores.sessions.clone(), stores.projects.store().clone());
        Self {
            command_bar: CommandBarPage {
                window: Rc::new(CommandWindow {
                    window: window.clone(),
                    configs: configs.clone(),
                    sessions: sessions.clone(),
                }),
                timers: page.timers.clone(),
                sessions: session_state.clone(),
                projects: project_state.clone(),
                pages: pages.clone(),
            },
            terminal_panel: TerminalPanelPage {
                window: window.clone(),
                board: stores.board.store().clone(),
                sessions: session_state.clone(),
                config: configs.store().clone(),
                timers: page.timers.clone(),
                frames: page.frames.clone(),
            },
            cycle: CyclePage {
                host: window.clone(),
                focus: window.clone(),
                timers: page.timers.clone(),
                frames: page.frames.clone(),
                sessions: session_state.clone(),
                projects: project_state.clone(),
                pop_outs: pop_outs.store().clone(),
                board: stores.board.store().clone(),
                overlays: Rc::new(OverlayGate::default()),
            },
            focused_sessions: FocusedSessionsPage {
                window: window.clone(),
                board: stores.board.store().clone(),
                config: configs.store().clone(),
                projects: project_state,
                sessions: session_state.clone(),
                workflows: stores.workflows.clone(),
                workflows_page: app.workflows_page.store().clone(),
                webgl: webgl.clone(),
                parked: Rc::new(ParkedTerminals::new(trace)),
                focused: focused.clone(),
            },
            mobile_streams: MobileStreamsPage {
                window: window.clone(),
                sessions: session_state,
            },
            shortcuts: Shortcuts {
                config: configs.store().clone(),
                rebind: Rc::default(),
                page: page.input.clone(),
                is_mac: build.is_mac,
            },
            pop_out_app: pop_outs::app(&window, sessions, stores.board.clone(), focused, webgl),
            pages,
            pop_outs,
            restart,
            app,
            elsewhere,
            dialogs,
        }
    }

    /// Gives a page all it asks for, except what is around `ui-common` and the core.
    pub fn provide(&self) {
        self.dialogs.provide();
        use_layout_app_provider(|| self.app.clone());
        use_context_provider(|| self.pages.clone());
        use_context_provider(|| self.command_bar.clone());
        use_context_provider(|| self.terminal_panel.clone());
        use_context_provider(|| self.cycle.clone());
        use_context_provider(|| self.focused_sessions.clone());
        use_context_provider(|| self.mobile_streams.clone());
        use_context_provider(|| self.shortcuts.clone());
        use_pop_out_app_provider(|| self.pop_out_app.clone());
        pop_outs::use_open_windows(&self.pop_outs);
    }
}
