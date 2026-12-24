//! What the screens here read and ask for. The window makes one [`ArtifactsApp`] and hands it over once.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{ActivityReason, ActivityState};
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_helpers_board::dictation_target::LastFocusedTerminal;
use kangentic_ui_helpers_text::terminal_typing::TerminalTyping;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_kit::Core;
use kangentic_ui_stores::accounts::AccountsState;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::local_artifacts::LocalArtifacts;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Store, start};
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_stores_board::pop_out::page::PopOutPage;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::sessions::SessionWindow;

use crate::artifacts::artifacts_first_save::{PendingOpens, TypingPage};
use crate::artifacts::publish_toasts::ShownPublishButtons;

/// The page's `localStorage`. One that cannot be read or written answers nothing.
pub trait Storage {
    fn read(&self, key: &str) -> Option<String>;
    fn write(&self, key: &str, value: &str);
}

/// What other crates own. `open` in `Cargo.toml` names the original behind each.
pub trait Elsewhere {
    /// The reader's own clock.
    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }

    /// Whether the agent waits for a person: `agentWaitKind(activity, reason) !== null`.
    fn agent_waits(&self, activity: Option<ActivityState>, reason: Option<&ActivityReason>) -> bool;

    /// `focus_is_in_typing_surface` of `ui-helpers-board`, on the window's one page.
    fn focus_is_in_typing_surface(&self) -> bool;

    /// The mark of what an agent does: `agentActivityMark`.
    fn agent_mark(
        &self,
        activity: Option<ActivityState>,
        reason: Option<&ActivityReason>,
    ) -> ActivityMarkName;

    /// Where a menu of this size goes for a press at `pointer`: `placeContextMenu`.
    fn place_context_menu(&self, pointer: (f64, f64), menu: (f64, f64), window: (f64, f64)) -> MenuPlacement;

    /// Makes a text area as high as its text: `fitTextarea`.
    fn fit_textarea(&self, area: &web_sys::HtmlTextAreaElement);
}

/// The top left corner of a menu, in pixels of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuPlacement {
    pub left: f64,
    pub top: f64,
}

/// The parts of an [`ArtifactsApp`].
pub struct ArtifactsParts {
    pub core: Core,
    pub configs: Configs,
    pub projects: Projects,
    pub sessions: Sessions,
    /// The same sessions, for what opens a task's window.
    pub replica: SessionReplica,
    pub session_window: Rc<dyn SessionWindow>,
    pub local_artifacts: LocalArtifacts,
    pub accounts: Store<AccountsState>,
    pub toasts: Toasts,
    /// Ids, the clock, and where work goes on.
    pub ids: Rc<dyn IdWindow>,
    pub storage: Rc<dyn Storage>,
    /// Which window this is.
    pub pop_out: Rc<dyn PopOutPage>,
    pub typing_page: Rc<dyn TypingPage>,
    pub terminal_typing: Rc<TerminalTyping>,
    pub last_terminal: Rc<LastFocusedTerminal>,
    pub elsewhere: Rc<dyn Elsewhere>,
}

struct Inner {
    parts: ArtifactsParts,
    pending_opens: PendingOpens,
    publish_buttons: ShownPublishButtons,
}

/// The app, as the screens here see it. A clone is the same one.
#[derive(Clone)]
pub struct ArtifactsApp(Rc<Inner>);

impl PartialEq for ArtifactsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for ArtifactsApp {
    type Target = ArtifactsParts;

    fn deref(&self) -> &ArtifactsParts {
        &self.0.parts
    }
}

impl ArtifactsApp {
    #[must_use]
    pub fn new(parts: ArtifactsParts) -> Self {
        Self(Rc::new(Inner {
            parts,
            pending_opens: PendingOpens::default(),
            publish_buttons: ShownPublishButtons::default(),
        }))
    }

    pub(crate) fn pending_opens(&self) -> &PendingOpens {
        &self.0.pending_opens
    }

    pub(crate) fn publish_buttons(&self) -> &ShownPublishButtons {
        &self.0.publish_buttons
    }

    /// Runs work up to its first wait at once, and the rest whether or not anybody waits for it. It goes on when
    /// the screen that started it is gone.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.ids.spawn(rest), work)
    }

    /// Asks the core at once.
    pub fn ask<Message: Request>(&self, message: Message) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.ids.spawn(rest), message)
    }

    /// The toast for a call that failed: `{ title, ...ipcFailureToastFields(error), variant }`.
    pub fn toast_failure(&self, variant: ToastVariant, title: String, error: &CaughtError) {
        let fields = ipc_failure_toast_fields(error);
        self.toasts.add_toast(NewToast {
            reported: fields.reported,
            ..NewToast::timed(variant, title, fields.message)
        });
    }
}

/// Hands the app over to every component below.
pub fn use_artifacts_app_provider(app: impl FnOnce() -> ArtifactsApp) -> ArtifactsApp {
    use_context_provider(app)
}

/// The app of the window.
#[must_use]
pub fn use_artifacts_app() -> ArtifactsApp {
    use_context()
}
