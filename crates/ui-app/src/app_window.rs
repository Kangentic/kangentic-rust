//! The window all stores of the app work in: the main process, the page, toasts, and each other.
//!
//! [`AppStores::start`] makes the stores of a window with it. Nothing here decides anything, so what a test finds
//! in the root is what the app does.

mod board;
mod page;
mod settings;
mod stores;
mod work;

use std::cell::OnceCell;
use std::marker::PhantomData;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use jiff::tz::TimeZone;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_ui_helpers_board::dictation_target::{TerminalWindowLayer, TerminalWindowLayers};
use kangentic_ui_helpers_board::page::{Clock, Spawn};
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_helpers_board::terminal_arrival_focus::ArrivalFocus;
use kangentic_ui_helpers_text::icon_registry::IconRegistry;
use kangentic_ui_helpers_text::page::Timers;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::pop_out::app::Pushes;
use kangentic_ui_stores_board::pop_out::page::PopOutPage;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Subscription, screen};
use kangentic_ui_windows::store::window_store::{WindowManager, WindowManagers};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::frame::hear;
pub use page::BrowserStorePage;
pub use stores::AppStores;

/// The page around the stores.
pub trait StorePage {
    /// Takes the focus from a field inside the settings panel, if one has it, so that it saves what was typed.
    fn leave_settings_field(&self);
    /// Keeps the theme in `localStorage` under `kng-resolved-theme`. A failure costs nothing.
    fn remember_theme(&self, theme: &str);
    /// Takes every `theme-*` class off the document, and puts `theme-<name>` on it for any theme but `dark`.
    fn paint_theme(&self, theme: &str);
    /// Takes the class `no-motion` off the document, or puts it there.
    fn turn_motion(&self, on: bool);
    /// Calls `listener` each time `(prefers-color-scheme: dark)` has another answer, until what comes back is
    /// dropped.
    fn on_dark_change(&self, listener: Box<dyn Fn(bool)>) -> Subscription;
    /// Leaves a failure to the page, as a promise does that nobody waits for: `unhandledrejection` tells of it.
    fn leave_unhandled(&self, error: &CaughtError);
    /// `crypto.randomUUID()`
    fn new_id(&self) -> String;
    /// Where the user is, for the times in a text.
    fn time_zone(&self) -> TimeZone {
        TimeZone::system()
    }
}

/// `readNotesDraft` in `src/renderer/components/artifacts/view/artifact-notes-model.ts`.
pub type ReadNotesDraft = Rc<dyn Fn(&Value) -> ArtifactNotesDraft>;

/// `currentWorkflowOrigin` in `src/renderer/components/workflows/workflow-origin.ts`: where a workflow is opened
/// from, read before anything closes.
pub type CurrentWorkflowOrigin = Rc<dyn Fn(&AppStores) -> Option<WorkflowOrigin>>;

/// What an [`AppWindow`] is made of.
pub struct AppWindowParts {
    pub spawn: Rc<dyn Spawn>,
    pub clock: Rc<dyn Clock>,
    pub core: Core,
    pub pushes: Rc<dyn Pushes>,
    pub timers: Rc<dyn Timers>,
    pub page: Rc<dyn StorePage>,
    /// Which window this is.
    pub pop_out: Rc<dyn PopOutPage>,
    pub failures: Rc<RendererFailures>,
    pub icons: Rc<IconRegistry>,
    pub arrival: Rc<ArrivalFocus>,
    pub windows: WindowManagers,
    pub read_notes_draft: ReadNotesDraft,
    pub current_workflow_origin: CurrentWorkflowOrigin,
}

/// The window of the stores.
pub struct AppWindow {
    pub parts: AppWindowParts,
    /// The stores need the window to be made, and the window works with them. So they come in after it.
    stores: OnceCell<AppStores>,
}

/// A question whose answer is not what the list of messages says it is. The main process answers some with
/// `null` where the type in the original has no place for it.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Answered<Message, As> {
    message: Message,
    #[serde(skip)]
    answer: PhantomData<fn() -> As>,
}

impl<Message, As> Request for Answered<Message, As>
where
    Message: Request,
    As: Serialize + DeserializeOwned + Send + 'static,
{
    const NAME: &'static str = Message::NAME;
    type Answer = As;
}

/// A question whose fields hold what its type has no place for, such as a word an older version saved.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Loose<Message> {
    fields: Value,
    #[serde(skip)]
    message: PhantomData<fn() -> Message>,
}

impl<Message: Request> Request for Loose<Message> {
    const NAME: &'static str = Message::NAME;
    type Answer = Message::Answer;
}

impl AppWindow {
    fn new(parts: AppWindowParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            stores: OnceCell::new(),
        })
    }

    #[expect(
        clippy::expect_used,
        reason = "`AppStores::start` puts them in before it gives anything out"
    )]
    pub(crate) fn stores(&self) -> &AppStores {
        self.stores.get().expect("the stores of the window")
    }

    /// Asks the main process at once.
    pub(crate) fn ask<Message: Request>(&self, message: Message) -> Answer<Message::Answer> {
        Box::pin(screen::ask(
            &self.parts.core,
            |rest| self.parts.spawn.spawn(rest),
            message,
        ))
    }

    /// Asks, and reads the answer as another type than the list of messages has.
    fn ask_as<Message: Request, As>(&self, message: Message) -> Answer<As>
    where
        As: Serialize + DeserializeOwned + Send + 'static,
    {
        let answer = PhantomData;
        self.ask(Answered { message, answer })
    }

    /// Asks with fields as they are.
    pub(crate) fn ask_json<Message: Request>(&self, fields: Value) -> Answer<Message::Answer> {
        let message = PhantomData::<fn() -> Message>;
        self.ask(Loose { fields, message })
    }

    /// Asks, and only says whether it worked.
    fn ask_only<Message: Request>(&self, message: Message) -> Answer<()> {
        self.ask(message).map(|answer| answer.map(drop)).boxed_local()
    }

    /// Tells the main process something it does not answer.
    pub(crate) fn tell<Message: Request>(&self, message: Message) {
        drop(self.ask(message));
    }

    /// Runs work that nobody waits for, and leaves its failure to the page.
    pub(crate) fn run_unhandled<T: 'static>(
        &self,
        work: impl Future<Output = Result<T, CaughtError>> + 'static,
    ) {
        let page = Rc::clone(&self.parts.page);
        self.parts.spawn.spawn(Box::pin(async move {
            if let Err(error) = work.await {
                page.leave_unhandled(&error);
            }
        }));
    }

    /// Hears what the main process tells this window, until what comes back is dropped.
    pub(crate) fn hear<Message: Push>(&self, listener: impl Fn(Message) + 'static) -> Subscription {
        hear(&*self.parts.pushes, listener)
    }

    /// `claimArrivalFocus`
    pub(crate) fn claim_focus(&self, session_id: Option<&str>) {
        let windows = &self.parts.windows;
        let focused = |manager: &WindowManager| manager.get().focused_window_id.clone();
        let ids = [
            &windows.board,
            &windows.command,
            &windows.monitor,
            &windows.knowledge_graph,
            &windows.workflows,
        ]
        .map(focused);
        // A claim only looks at which window of each layer has the focus.
        let [board, command, monitor, knowledge_graph, workflows] =
            ids.each_ref().map(|id| TerminalWindowLayer {
                focused_window_id: id.as_deref(),
                ..TerminalWindowLayer::default()
            });
        let layers = TerminalWindowLayers {
            board,
            command,
            monitor,
            knowledge_graph,
            workflows,
        };
        self.parts.arrival.claim_arrival_focus(session_id, &layers);
    }
}

impl Window for AppWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.parts.spawn.spawn(work);
    }

    fn now(&self) -> i64 {
        self.parts.clock.now()
    }

    fn current_project(&self) -> Option<OpenProject> {
        let state = self.stores().projects.get();
        let project = state.current_project.as_ref()?;
        Some(OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        let stores = self.stores();
        let on_open = toast
            .opens
            .map(|task| stores.opens_task(task.project_id, task.task_id));
        stores.toasts.add_toast(NewToast {
            on_open,
            reported: toast.reported == Some(true),
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        });
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.report_failure_with(area, operation, error, HandledErrorContexts::new());
    }

    fn report_failure_with(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
        contexts: HandledErrorContexts,
    ) {
        self.parts
            .failures
            .report_renderer_failure(area, operation, error, contexts);
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}
