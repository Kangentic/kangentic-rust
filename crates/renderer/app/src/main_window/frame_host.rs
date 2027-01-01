//! The main window, as the hooks around its pages see it.

use std::rc::Rc;

use crate::main_window::focus_top_board_terminal::{BoardCover, BoardWindow};
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::{
    ConfigPatch, ConfigSetResult, Number, ProjectRelocateOptions, ProjectRelocateResult,
    UpdateInstallAnswer,
};
use kangentic_ui_hooks::projects::use_cross_project_page::{AppPages, CrossProjectPage};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_utils_board::page::Spawn as _;
use kangentic_ui_utils_text::page::Frames;

use super::MainWindow;
use crate::frame::{Frame, FrameHost, FrameMemory, FramePage, FrameParts};

struct Host {
    app: MainWindow,
    frames: Rc<dyn Frames>,
}

impl MainWindow {
    /// The stores of the pages that cover the board.
    #[must_use]
    pub fn pages(&self) -> AppPages {
        let stores = self.stores.clone();
        AppPages {
            usage: stores.usage_dashboard.store().clone(),
            monitor: stores.monitor.store().clone(),
            knowledge_graph: stores.knowledge_graph.store().clone(),
            workflows: stores.workflows_page.store().clone(),
            announcements: stores.announcements.store().clone(),
            updater: stores.updater.store().clone(),
            pop_outs: stores.pop_outs.store().clone(),
            close: Rc::new(move |page| match page {
                CrossProjectPage::Usage => stores.usage_dashboard.close(),
                CrossProjectPage::Monitor => stores.monitor.close(),
                CrossProjectPage::KnowledgeGraph => stores.knowledge_graph.close(),
                CrossProjectPage::Workflows => stores.workflows_page.close(),
            }),
        }
    }

    /// The [`Frame`] of this window. It has a memory of its own, so a window makes one.
    #[must_use]
    pub fn frame(&self, page: Rc<dyn FramePage>, frames: Rc<dyn Frames>) -> Frame {
        let stores = &self.stores;
        let window = &stores.window.parts;
        Frame::new(FrameParts {
            host: Rc::new(Host {
                app: self.clone(),
                frames: Rc::clone(&frames),
            }),
            page,
            core: window.core.clone(),
            pushes: Rc::clone(&window.pushes),
            timers: Rc::clone(&window.timers),
            frames,
            board: stores.board.store().clone(),
            sessions: stores.replica.store().clone(),
            configs: stores.configs.store().clone(),
            projects: stores.projects.store().clone(),
            toasts: stores.toasts.store().clone(),
            updater: stores.updater.store().clone(),
            memory: FrameMemory::default(),
        })
    }

    /// Puts the keyboard in the terminal the board shows, if nothing covers it.
    fn focus_shown_terminal(&self) {
        let board = self.windows.layers.board.get();
        let windows: Vec<BoardWindow<'_>> = board
            .windows
            .values()
            .map(|window| BoardWindow {
                id: &window.id,
                z_index: window.z_index.into(),
                is_dormant: window.is_dormant(),
            })
            .collect();
        self.page.focus_board_terminal(&BoardCover {
            windows: &windows,
            focused_window_id: board.focused_window_id.as_deref(),
            is_overlay_open: self.windows.overlays.is_any_overlay_open(),
            is_app_page_showing: self.pages().is_app_page_showing(),
            command_bar_visible: self.stores.replica.get().command_bar_visible,
        });
    }
}

impl FrameHost for Host {
    fn now(&self) -> i64 {
        self.app.stores.window.now()
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.app.stores.spawn(work);
    }

    fn add_toast(&self, toast: NewToast) -> String {
        self.app.toast(toast)
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        let failures = &self.app.stores.window.parts.failures;
        failures.report_renderer_failure(area, operation, error, HandledErrorContexts::new());
    }

    fn leave_unhandled(&self, error: &CaughtError) {
        self.app.stores.window.parts.page.leave_unhandled(error);
    }

    fn set_active_view(&self, view: BoardView) {
        self.app.stores.board.set_active_view(view);
    }

    fn update_config(&self, patch: ConfigPatch) -> Running<Result<ConfigSetResult, CaughtError>> {
        self.app.stores.configs.update_config(patch)
    }

    fn leave_settings(&self) -> bool {
        self.app.stores.configs.leave_settings()
    }

    fn load_ssh_hosts(&self) {
        drop(self.app.stores.ssh_hosts.load_hosts());
    }

    fn relocate_project(
        &self,
        id: &str,
        new_path: &str,
        options: ProjectRelocateOptions,
    ) -> Running<Result<ProjectRelocateResult, CaughtError>> {
        let projects = &self.app.stores.projects;
        projects.relocate_project(id, new_path, Some(options))
    }

    fn set_divider_ratio(&self, task_id: &str, ratio: f64) {
        let sessions = &self.app.stores.sessions;
        sessions.set_divider_ratio(task_id, Number::new(ratio));
    }

    /// On the next frame, so that the page that closed is gone.
    fn focus_top_board_terminal(&self) {
        let app = self.app.clone();
        self.frames
            .request_frame(Box::new(move |_| app.focus_shown_terminal()));
    }

    fn restart_to_update(&self) -> Running<Option<UpdateInstallAnswer>> {
        self.app.stores.updater.restart_to_update()
    }
}
