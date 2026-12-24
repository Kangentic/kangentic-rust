//! What the Command Terminal needs of the rest of the app.
//!
//! Whoever draws the panel, a window of it or its control hands one [`CommandTerminalPage`] to it with
//! [`use_command_terminal_page_provider`].

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_hooks::use_cross_project_page::AppPages;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores_board::window::Window;
use kangentic_ui_stores_board::{Running, Sessions, Subscription, start};
use kangentic_ui_windows::WindowsApp;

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
    pub window: Rc<dyn Window>,
    /// The same store as that of `session_replica` and of `windows`.
    pub sessions: Sessions,
    pub session_replica: SessionReplica,
    pub configs: Configs,
    pub projects: Projects,
    pub toasts: Toasts,
    pub pages: AppPages,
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

/// Gives the page to every component below.
pub fn use_command_terminal_page_provider(page: impl FnOnce() -> CommandTerminalPage) -> CommandTerminalPage {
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
    pub fn ask<Message: Request>(&self, message: Message) -> Running<Result<Message::Answer, CaughtError>> {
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
}
