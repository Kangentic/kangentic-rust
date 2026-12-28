//! What the Command Terminal needs of the rest of the app.
//!
//! Whoever draws the panel, a window of it or its control hands one [`CommandTerminalPage`] to it with
//! [`use_command_terminal_page_provider`].

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_artifact_viewer::bridge::messages::browser::NavigatePopOut;
use kangentic_artifact_viewer::bridge::messages::own::ReadyTransient;
use kangentic_artifact_viewer::bridge::messages::pop_out::Focus;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_shared_types::{
    PopOutDescriptor, Session, SpawnTransientSessionInput, SpawnTransientSessionResult,
};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_hooks::use_cross_project_page::AppPages;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_stores::toasts::{
    Callback as ToastCallback, NewToast, ToastAction, ToastStay, Toasts,
};
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Running, Sessions, Shared, Subscription, start};
use kangentic_ui_utils_board::board_prompt_start::{OpenProject, PromptHost};
use kangentic_ui_utils_board::open::{
    PersistentToastInput, TimedToastInput, ToastVariant as HelperVariant,
};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::pop_out_link_browser::PopOutBrowsers;
use kangentic_ui_utils_text::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_window_manager::WindowsApp;

use crate::elsewhere::CommandTerminalOthers;

/// What the Command Terminal remembers for as long as the page is there. A clone is the same memory.
#[derive(Clone, Default)]
pub struct CommandTerminalMemory(Rc<Remembered>);

#[derive(Default)]
pub struct Remembered {
    /// The panel that opens after a restart shows at once.
    pub(crate) is_panel_enter_skipped: Cell<bool>,
    /// The terminals whose saved Browser pane was read.
    pub(crate) hydrated_owners: RefCell<HashSet<String>>,
}

impl Deref for CommandTerminalMemory {
    type Target = Remembered;

    fn deref(&self) -> &Remembered {
        &self.0
    }
}

/// A live update leaves only a global signal as it was.
static MEMORY: GlobalSignal<CommandTerminalMemory> = Signal::global(CommandTerminalMemory::default);

/// The memory of this page. Call it where the screens run.
#[must_use]
pub fn command_terminal_memory() -> CommandTerminalMemory {
    MEMORY.peek().clone()
}

/// The parts of a [`CommandTerminalPage`].
pub struct CommandTerminalParts {
    /// The windows, the pushes of the main process and what holds the terminals still.
    pub windows: WindowsApp,
    pub window: Rc<dyn SessionWindow>,
    /// The same store as that of `session_replica` and of `windows`.
    pub sessions: Sessions,
    pub session_replica: SessionReplica,
    pub configs: Configs,
    pub projects: Projects,
    pub toasts: Toasts,
    pub pages: AppPages,
    /// What reports a failure. The app has one, so that it reports each kind once.
    pub failures: Rc<RendererFailures>,
    /// The search bars of the terminals, by session. The app has one registry for all its terminals.
    pub find_bars: TerminalFindRegistry,
    /// What other crates draw and do.
    pub others: Rc<dyn CommandTerminalOthers>,
    /// [`command_terminal_memory`], so that a live update keeps it.
    pub memory: CommandTerminalMemory,
}

/// The app, as the Command Terminal sees it. A clone is the same one.
#[derive(Clone)]
pub struct CommandTerminalPage(Rc<CommandTerminalParts>);

impl PartialEq for CommandTerminalPage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for CommandTerminalPage {
    type Target = CommandTerminalParts;

    fn deref(&self) -> &CommandTerminalParts {
        &self.0
    }
}

/// `String(error)`, which a toast shows for an error with no text of its own.
pub(crate) fn error_text(error: &CaughtError) -> String {
    match error.name.as_deref() {
        None => error.message.clone(),
        Some(name) if error.message.is_empty() => name.to_owned(),
        Some(name) => format!("{name}: {}", error.message),
    }
}

/// The toast of a call that failed. An error with no text of its own shows as `String(error)`.
pub(crate) fn failure_toast(title: String, error: &CaughtError) -> NewToast {
    let fields = ipc_failure_toast_fields_or(error, Some(&error_text(error)), None);
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    }
}

/// Gives the page to every component below.
pub fn use_command_terminal_page_provider(
    page: impl FnOnce() -> CommandTerminalPage,
) -> CommandTerminalPage {
    use_context_provider(page)
}

#[must_use]
pub fn use_command_terminal_page() -> CommandTerminalPage {
    use_context::<CommandTerminalPage>()
}

impl CommandTerminalPage {
    #[must_use]
    pub fn new(parts: CommandTerminalParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Runs work up to its first wait at once, and the rest without anybody waiting for it. It goes on when the
    /// component that started it is gone.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window.spawn(rest), work)
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        self.windows.ask(message)
    }

    /// Hears what the main process tells this window, until what comes back is dropped.
    pub fn hear<Message: Push>(&self, listener: impl Fn(Message) + 'static) -> Subscription {
        self.windows.hear(listener)
    }

    /// `useProjectStore.getState().currentProject?.id`
    #[must_use]
    pub fn project_id(&self) -> Option<String> {
        self.windows.current_project_id()
    }

    /// Tells the core that the user may ask for a terminal next, so that its shell can be ready by then.
    pub(crate) fn ready_next_terminal(&self) {
        if let Some(project_id) = self.project_id() {
            drop(self.ask(ReadyTransient { project_id }));
        }
    }

    /// `reportRendererFailure('command_terminal', op, error)`
    pub(crate) fn report_failure(&self, op: &'static str, error: &CaughtError) {
        self.failures.report_renderer_failure(
            "command_terminal",
            op,
            error,
            HandledErrorContexts::default(),
        );
    }
}

fn variant_of(variant: HelperVariant) -> ToastVariant {
    match variant {
        HelperVariant::Info => ToastVariant::Info,
        HelperVariant::Warning => ToastVariant::Warning,
        HelperVariant::Error => ToastVariant::Error,
    }
}

impl kangentic_ui_utils_board::open::Toasts for CommandTerminalPage {
    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        self.toasts.add_toast(NewToast {
            reported: toast.reported.unwrap_or(false),
            ..NewToast::timed(variant_of(toast.variant), toast.title, message)
        });
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let callback = |run: Rc<dyn Fn()>| ToastCallback::new(move || run());
        let action = toast.action.map(|action| ToastAction {
            label: action.label,
            icon: action.icon,
            on_click: callback(action.on_click),
        });
        self.toasts.add_toast(NewToast {
            stay: ToastStay::Persistent {
                action,
                on_dismiss: toast.on_dismiss.map(callback),
            },
            ..NewToast::timed(variant_of(toast.variant), toast.title, toast.message)
        })
    }

    fn dismiss_toast(&self, id: &str) {
        self.toasts.set(|state| state.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.toasts.get().is_shown(id)
    }
}

impl PromptHost for CommandTerminalPage {
    fn current_project(&self) -> Option<OpenProject> {
        let projects = self.projects.get();
        let project = projects.current_project.as_ref()?;
        Some(OpenProject {
            id: project.id.clone(),
            name: project.name.clone(),
        })
    }

    fn is_cross_project_page_showing(&self) -> bool {
        self.pages.is_cross_project_page_showing()
    }

    fn is_pop_out_open(&self, instance_key: &str) -> bool {
        self.windows
            .pop_outs
            .get()
            .open_instance_keys
            .contains(instance_key)
    }

    fn spawn_transient(
        &self,
        project_id: &str,
        prompt_id: &str,
    ) -> LocalBoxFuture<'static, Result<SpawnTransientSessionResult, CaughtError>> {
        self.window.spawn_transient(SpawnTransientSessionInput {
            project_id: project_id.to_owned(),
            board_prompt_id: Some(prompt_id.to_owned()),
            slot: None,
            branch: None,
            cols: None,
            rows: None,
            resume_agent_session_id: None,
        })
    }

    fn focus_pop_out(
        &self,
        window: PopOutDescriptor,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>> {
        Box::pin(self.ask(Focus { descriptor: window }))
    }

    fn is_command_bar_visible(&self) -> bool {
        self.sessions.get().command_bar_visible
    }

    fn request_command_terminal_reveal(&self, session: &Session) {
        self.sessions
            .request_command_terminal_reveal(&Shared::new(session.clone()));
    }
}

impl PopOutBrowsers for CommandTerminalPage {
    fn navigate_pop_out(
        &self,
        project_id: &str,
        owner_key: &str,
        url: &str,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>> {
        Box::pin(self.ask(NavigatePopOut {
            project_id: project_id.to_owned(),
            owner_key: owner_key.to_owned(),
            url: url.to_owned(),
        }))
    }
}

impl Spawn for CommandTerminalPage {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}
