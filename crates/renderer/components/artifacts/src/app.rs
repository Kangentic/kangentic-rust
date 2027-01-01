//! What the screens here read and ask for. The window makes one [`ArtifactsApp`] and hands it over once.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Number, Swimlane};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_kit::Core;
use kangentic_ui_pop_out::page::PopOutPage;
use kangentic_ui_stores::accounts::AccountsState;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::local_artifacts::LocalArtifacts;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Shared, Store, Subscription, start};
use kangentic_ui_stores_board::screen::{Life, ask};
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::{BoardState, Sessions};
use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTargets;
use kangentic_ui_utils_board::dictation::dictation_target::LastFocusedTerminal;
use kangentic_ui_utils_text::terminal::terminal_typing::TerminalTyping;

use crate::artifacts::artifacts_first_save::{PendingOpens, TypingPage};
use crate::artifacts::publish_toasts::ShownPublishButtons;
use crate::guest::GuestPage;
use crate::onboarding::walkthrough_steps::OnboardingProgress;

/// The page's `localStorage`. One that cannot be read or written answers nothing.
pub trait Storage {
    fn read(&self, key: &str) -> Option<String>;
    fn write(&self, key: &str, value: &str);
}

/// What other crates own, or what a test answers for them. Where the original has a name of its own, it is here.
pub trait Elsewhere {
    /// The reader's own clock.
    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }

    /// Whether a dialog or a menu is open over the page: `isAnyOverlayOpen`.
    fn is_any_overlay_open(&self) -> bool;

    /// Where a dropped or pasted file is on this computer, or empty for one that is on no disk: `getPathForFile`. The
    /// original's answers at once.
    fn path_for_file(&self, file: &web_sys::File) -> LocalBoxFuture<'static, String>;

    /// Runs when Escape was pressed in the guest with the number it gets: `localArtifacts.onLiveLinkEscape`.
    fn on_live_link_escape(&self, run: Box<dyn Fn(Number)>) -> Subscription;

    /// Runs when a window of its own asks for Settings > Artifacts: `localArtifacts.onSettingsRequested`.
    fn on_settings_requested(&self, run: Box<dyn Fn()>) -> Subscription;

    /// Draws a page of another site.
    fn guest_page(&self, page: GuestPage) -> Element;

    /// A page of this profile is likely to be drawn soon, until the answer is dropped. The original makes no page before it
    /// is drawn. The port's browser takes longer to make one, so it does that while the person still chooses.
    fn expect_guest_page(&self, _partition: &'static str) -> Subscription {
        Subscription::new(|| {})
    }

    /// The terminal of the agent in the drawer. It fills the element it stands in, with `FileDropOverlay` before it and
    /// `TerminalFindBar` after it.
    fn agent_terminal(&self, terminal: AgentTerminal) -> Element;

    /// How long ago this was, counting up by itself: `ElapsedTime`.
    fn elapsed_time(&self, started_at: String) -> Element;

    /// `pill` of the context bar.
    fn pill_class(&self) -> &'static str;

    /// `resolveTerminalBackground` with the colors in the settings.
    fn terminal_background(&self) -> String;

    /// Whether the terminal of this session was asked to take the keyboard: `isArrivalClaimed`.
    fn is_arrival_claimed(&self, session_id: &str) -> bool;

    /// Makes a text area as high as its text: `fitTextarea`.
    fn fit_textarea(&self, area: &web_sys::HtmlTextAreaElement);

    /// Which first steps are done, kept up to date: `useOnboardingProgress`. It is a hook.
    fn use_onboarding_progress(&self) -> OnboardingProgress;

    /// The column a first task is dragged to: `resolveAutoSpawnLane`.
    fn auto_spawn_lane(&self, swimlanes: &[Shared<Swimlane>]) -> Option<Shared<Swimlane>>;

    /// How the board is set up, in one text: `buildSwimlaneSignature`.
    fn swimlane_signature(&self, swimlanes: &[Shared<Swimlane>]) -> String;
}

/// The terminal in the agent drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTerminal {
    pub session_id: String,
    pub shell: String,
    pub agent_name: Option<String>,
}

/// The parts of an [`ArtifactsApp`].
pub struct ArtifactsParts {
    pub core: Core,
    pub configs: Configs,
    pub projects: Projects,
    pub sessions: Sessions,
    pub board: Store<BoardState>,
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
    /// Whose Back and Forward the mouse and the keys press.
    pub navigation_targets: Rc<BrowserNavigationTargets>,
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
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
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

/// How long this component is there. Work that it started asks before it shows anything.
pub(crate) fn use_life() -> Life {
    let life = use_hook(Life::default);
    use_drop({
        let life = life.clone();
        move || drop(life.end_on_drop())
    });
    life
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
