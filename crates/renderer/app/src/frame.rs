//! What the hooks of this crate need of the rest of the app.

pub mod spinner_wait;

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use crate::frame::spinner_wait::SpinnerWaits;
use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ConfigPatch, ConfigSetResult, ProjectRelocateOptions, ProjectRelocateResult,
    UpdateInstallAnswer,
};
use kangentic_ui_hooks::input::panel_drag::PanelCursor;
use kangentic_ui_hooks::reactive::Live;
use kangentic_ui_kit::link::Core;
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::{NewToast, ToastsState};
use kangentic_ui_stores::updater::UpdaterState;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::{BoardState, Running, SessionState, Store, Subscription};
use kangentic_ui_utils_text::page::{Frames, Timers};
use kangentic_window_api::messages::Push;
use serde_json::Value;

use crate::hooks::use_pr_checks::PrChecksReads;

/// What the hooks do to the rest of the app. A function has the name of its action in the original.
pub trait FrameHost {
    /// Milliseconds since 1970, UTC.
    fn now(&self) -> i64;
    /// Runs work that nobody waits for. It must go on when the screen that started it goes away.
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
    /// Shows a toast, and gives back its id.
    fn add_toast(&self, toast: NewToast) -> String;
    /// `reportRendererFailure`
    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError);
    /// Leaves a failure to the page, as a promise does that nobody waits for.
    fn leave_unhandled(&self, error: &CaughtError);
    /// `useBoardStore().setActiveView`
    fn set_active_view(&self, view: BoardView);
    /// `useConfigStore().updateConfig`
    fn update_config(&self, patch: ConfigPatch) -> Running<Result<ConfigSetResult, CaughtError>>;
    /// `useConfigStore().leaveSettings`: whether the settings were open, and close now.
    fn leave_settings(&self) -> bool;
    /// `useSshStore().loadHosts`, whose failure the store keeps.
    fn load_ssh_hosts(&self);
    /// `useProjectStore().relocateProject`
    fn relocate_project(
        &self,
        id: &str,
        new_path: &str,
        options: ProjectRelocateOptions,
    ) -> Running<Result<ProjectRelocateResult, CaughtError>>;
    /// `useSessionStore().setDividerRatio`
    fn set_divider_ratio(&self, task_id: &str, ratio: f64);
    /// `focusTopBoardTerminal`
    fn focus_top_board_terminal(&self);
    /// `useUpdaterStore().restartToUpdate`, which reports its own failure and then has no answer.
    fn restart_to_update(&self) -> Running<Option<UpdateInstallAnswer>>;
}

/// The page around these hooks.
pub trait FramePage {
    /// Calls `run` each time the window has another size, until what comes back is dropped.
    fn on_resize(&self, run: Box<dyn Fn()>) -> Subscription;
    /// How the pointer looks everywhere. The end of a panel's drag takes it away.
    fn set_body_cursor(&self, cursor: PanelCursor);
    /// Sends `terminal-panel-resize` to the page: every terminal takes the size of its pane.
    fn resize_terminals(&self);
}

/// What the original kept in variables of its modules, for as long as the window lives.
#[derive(Default)]
pub struct FrameMemory {
    pub(crate) pr_checks: PrChecksReads,
    /// The version the last toast about an update named.
    pub(crate) told_pending_version: RefCell<Option<String>>,
    pub(crate) search_palette_is_open: Live<bool>,
    pub(crate) spinner_waits: SpinnerWaits,
}

/// The parts of a [`Frame`].
pub struct FrameParts {
    pub host: Rc<dyn FrameHost>,
    pub page: Rc<dyn FramePage>,
    pub core: Core,
    pub pushes: Rc<dyn Pushes>,
    pub timers: Rc<dyn Timers>,
    pub frames: Rc<dyn Frames>,
    pub board: Store<BoardState>,
    pub sessions: Store<SessionState>,
    pub configs: Store<ConfigState>,
    pub projects: Store<ProjectsState>,
    pub toasts: Store<ToastsState>,
    pub updater: Store<UpdaterState>,
    pub memory: FrameMemory,
}

/// The app, as the hooks see it. A clone is the same one.
#[derive(Clone)]
pub struct Frame(Rc<FrameParts>);

impl PartialEq for Frame {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for Frame {
    type Target = FrameParts;

    fn deref(&self) -> &FrameParts {
        &self.0
    }
}

/// Gives a component's context what `make` makes. `make` runs once for the window: a live update of the code
/// makes the context anew, and takes what `kept` holds.
pub(crate) fn use_kept_provider<Kept: Clone + 'static>(
    kept: &'static GlobalSignal<Option<Kept>>,
    make: impl FnOnce() -> Kept,
) -> Kept {
    use_context_provider(|| {
        let known = kept.peek().clone();
        known.unwrap_or_else(|| {
            let made = make();
            *kept.write() = Some(made.clone());
            made
        })
    })
}

static FRAME: GlobalSignal<Option<Frame>> = Signal::global(|| None);

/// Gives the app to every component below. `make` runs once for the window.
pub fn use_frame_provider(make: impl FnOnce() -> Frame) -> Frame {
    use_kept_provider(&FRAME, make)
}

#[must_use]
pub fn use_frame() -> Frame {
    use_context::<Frame>()
}

impl Frame {
    #[must_use]
    pub fn new(parts: FrameParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.host.spawn(rest), message)
    }

    /// Asks for no answer, and leaves a failure to the page.
    pub(crate) fn ask_unhandled<Message: Request>(&self, message: Message) {
        let (answer, host) = (self.ask(message), Rc::clone(&self.host));
        self.host.spawn(Box::pin(async move {
            if let Err(error) = answer.await {
                host.leave_unhandled(&error);
            }
        }));
    }

    /// Hears what the main process tells this window, until what comes back is dropped.
    pub fn hear<Message: Push>(&self, listener: impl Fn(Message) + 'static) -> Subscription {
        hear(&*self.pushes, listener)
    }

    /// Runs `run` later, unless what comes back is dropped first.
    pub fn later(&self, delay_ms: f64, run: impl FnOnce() + 'static) -> Subscription {
        let timer = self.timers.set_timeout(delay_ms, Box::new(run));
        let timers = Rc::clone(&self.timers);
        Subscription::new(move || timers.clear_timeout(timer))
    }

    /// Runs `run` on the next frame, unless what comes back is dropped first.
    pub fn next_frame(&self, run: impl FnOnce() + 'static) -> Subscription {
        let (is_over, ends) = until_dropped();
        self.frames.request_frame(Box::new(move |_| {
            if !is_over.get() {
                run();
            }
        }));
        ends
    }

    /// Fits every terminal to its pane once the page has drawn what changed.
    pub(crate) fn resize_terminals_on_next_frame(&self) {
        let page = Rc::clone(&self.page);
        self.frames
            .request_frame(Box::new(move |_| page.resize_terminals()));
    }
}

/// Hears one of the main process's messages, until what comes back is dropped.
pub(crate) fn hear<Message: Push>(
    pushes: &dyn Pushes,
    listener: impl Fn(Message) + 'static,
) -> Subscription {
    let hear = move |push: Value| match serde_json::from_value(push) {
        Ok(push) => listener(push),
        Err(error) => tracing::error!(method = Message::METHOD, %error, "a push could not be read"),
    };
    pushes.hear(Message::CHANNEL, Box::new(hear))
}

/// Says that something is over once the second one is dropped.
pub(crate) fn until_dropped() -> (Rc<Cell<bool>>, Subscription) {
    let is_over = Rc::new(Cell::new(false));
    let ends = Rc::clone(&is_over);
    (is_over, Subscription::new(move || ends.set(true)))
}
