//! What stands in for the main process and for the page around the stores: it writes down what it is asked, by the
//! names of `window.electronAPI`, and says what the walk makes it say.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::pending;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use js_sys::Promise;
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{GitBranchChoice, GitResolveRefResult, ProjectPathProbe, Session};
use kangentic_ui_board::browser_page::{BrowserElement, BrowserPage};
use kangentic_ui_command_bar::command_terminal_page::CommandTerminalPage;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefWindow;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::link::Answer as RawAnswer;
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::dictation::dictation_target::{
    FocusedWindow, TerminalView, TerminalWindowLayer, TerminalWindowLayers, WindowContent,
};
use kangentic_ui_utils_board::git_branches::BranchSource;
use kangentic_ui_utils_board::open::TransientSessionEntry;
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::{ArrivalFocus, ArrivalFocusSite};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::projects::project_probe::ProjectPaths;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlElement;

use crate::shared::{Outside, plain};

/// `NOW` of `../original/main.tsx`: noon in UTC on the second of January 2026.
pub const NOW: i64 = 1_767_355_200_000;

#[derive(Debug, Clone, Deserialize)]
pub struct Given {
    /// Comes this many milliseconds after it was asked for.
    after: Option<i32>,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

/// By the name of the method.
pub type Answers = HashMap<String, Given>;

/// Its number, its channel and what hears it.
type Listener = (usize, &'static str, Rc<dyn Fn(Value)>);

pub struct MainProcess {
    screens: Screens,
    pub answers: RefCell<Answers>,
    pub heard: RefCell<Vec<Value>>,
    listeners: Rc<RefCell<Vec<Listener>>>,
    next: Cell<usize>,
    /// Set once the page is made, which needs this first.
    pub page: RefCell<Option<CommandTerminalPage>>,
}

struct StillClock;

impl Clock for StillClock {
    fn now(&self) -> i64 {
        NOW
    }
}

/// The original keeps it as long as the page, so it lives longer than one walk here too.
static ARRIVALS: GlobalSignal<Rc<ArrivalFocus>> = Signal::global(|| {
    let clock: Rc<dyn Clock> = Rc::new(StillClock);
    let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&clock)));
    Rc::new(ArrivalFocus::new(clock, trace))
});

/// By the page's own timer, which `scripts/port-walk.ts` runs.
async fn wait(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            // Fails only for a handler that is no function.
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

fn entry_of(
    pair: &kangentic_ui_stores_board::sessions::TransientSessionEntry,
) -> TransientSessionEntry {
    TransientSessionEntry {
        project_id: pair.project_id.clone(),
        slot: pair.slot.clone(),
        session_id: pair.session_id.clone(),
        branch: pair.branch.clone(),
    }
}

/// No task has a window here.
fn no_task<'a>(_: &'a [Session], _: &str) -> Option<&'a Session> {
    None
}

impl MainProcess {
    pub fn new(answers: Answers) -> Self {
        Self {
            screens: Screens::here(),
            answers: RefCell::new(answers),
            heard: RefCell::default(),
            listeners: Rc::default(),
            next: Cell::default(),
            page: RefCell::default(),
        }
    }

    pub fn hear(&self, line: Value) {
        self.heard.borrow_mut().push(plain(line));
    }

    /// Says something by itself.
    pub fn push(&self, channel: &str, message: &Value) {
        let listeners = self.listeners.borrow().clone();
        for (_, _, listener) in listeners.iter().filter(|(_, hears, _)| *hears == channel) {
            listener(message.clone());
        }
    }

    fn ask<T: DeserializeOwned + 'static>(
        &self,
        method: &'static str,
        arguments: Vec<Value>,
    ) -> LocalBoxFuture<'static, Result<T, CaughtError>> {
        let answer = self.call(method, arguments);
        async move {
            match answer.await {
                Ok(value) => serde_json::from_value(value).map_err(|error| CaughtError {
                    message: error.to_string(),
                    ..CaughtError::default()
                }),
                Err(failure) => Err(CaughtError {
                    name: Some(failure.name),
                    message: failure.message,
                    ..CaughtError::default()
                }),
            }
        }
        .boxed_local()
    }

    fn page(&self) -> Option<CommandTerminalPage> {
        self.page.borrow().clone()
    }

    /// Whether a terminal that arrives may take the keyboard: `mayTakeArrivalFocus`.
    pub fn may_focus(&self, session_id: &str, element: Option<&HtmlElement>) -> bool {
        let element = element.map(|element| BrowserElement(element.clone().into()));
        let allowed = self.with_view(|view| {
            let arrivals = ARRIVALS.peek().clone();
            arrivals.may_take_arrival_focus(
                &BrowserPage,
                view,
                Some(session_id),
                ArrivalFocusSite::DeferredInit,
                element.as_ref(),
            )
        });
        allowed.unwrap_or(true)
    }

    fn with_view<T>(&self, uses: impl FnOnce(&TerminalView<'_>) -> T) -> Option<T> {
        let page = self.page()?;
        let state = page.sessions.get();
        let sessions = state.sessions.iter().map(|session| Session::clone(session));
        let sessions: Vec<Session> = sessions.collect();
        let pairs = state.transient_sessions.iter();
        let pairs: IndexMap<String, TransientSessionEntry> = pairs
            .map(|(key, pair)| (key.clone(), entry_of(pair)))
            .collect();
        let layers = &page.windows.layers;
        let command = layers.command.get();
        let focused = command.focused_window_id.as_deref();
        let window = focused.and_then(|id| command.windows.get(id));
        let project_id = page.project_id();
        Some(uses(&TerminalView {
            layers: TerminalWindowLayers {
                command: TerminalWindowLayer {
                    is_mounted: layers.mounts.is_mounted(&layers.command),
                    focused_window_id: focused,
                    focused_window: window.map(|window| FocusedWindow {
                        content: WindowContent::CommandTerminal {
                            slot: &window.anchor,
                        },
                        is_dormant: window.is_dormant(),
                    }),
                },
                ..TerminalWindowLayers::default()
            },
            sessions: &sessions,
            session_activity: &state.session_activity,
            active_session_id: state.active_session_id.as_deref(),
            command_bar_visible: state.command_bar_visible,
            transient_sessions: &pairs,
            current_project_id: project_id.as_deref(),
            other_board_task_ids: None,
            find_session_for_task: no_task,
        }))
    }
}

impl Outside for MainProcess {
    /// A question the walk has no answer for waits for good.
    fn call(&self, method: &'static str, arguments: Vec<Value>) -> RawAnswer {
        // The original gives these two one by one, and the port in one value.
        let given = match arguments.first() {
            Some(window) if method == "popOut.open" => {
                vec![window["kind"].clone(), window["params"].clone()]
            }
            _ => arguments,
        };
        self.hear(json!([method, given]));
        let given = self.answers.borrow().get(method).cloned();
        Box::pin(async move {
            let Some(given) = given else {
                return pending().await;
            };
            if let Some(after) = given.after {
                wait(after).await;
            } else {
                // Never at once: the page shows what it changed before it hears an answer, as with a real one.
                let _ = JsFuture::from(Promise::resolve(&wasm_bindgen::JsValue::NULL)).await;
            }
            match given.says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(Failure::new("Error", error)),
            }
        })
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn report(&self, area: &'static str, operation: &'static str) {
        self.hear(json!(["report", [area, operation]]));
    }

    fn note(&self, line: Value) {
        self.hear(line);
    }

    fn claim_focus(&self, session_id: &str) {
        self.with_view(|view| {
            let arrivals = ARRIVALS.peek().clone();
            arrivals.claim_arrival_focus(Some(session_id), &view.layers);
        });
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

impl Clock for MainProcess {
    fn now(&self) -> i64 {
        NOW
    }
}

impl Spawn for MainProcess {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }
}

impl HooksWindow for MainProcess {
    fn current_project_id(&self) -> Option<String> {
        self.page()?.project_id()
    }

    fn add_toast(&self, toast: NewToast) {
        if let Some(page) = self.page() {
            page.toasts.add_toast(toast);
        }
    }

    fn open_task(&self, _: &str, _: &str) {}
}

impl BranchSource for MainProcess {
    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(self)
    }

    fn list_branches(
        &self,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<Vec<GitBranchChoice>, CaughtError>> {
        self.ask("git.listBranches", vec![json!(project_id)])
    }
}

impl BaseRefWindow for MainProcess {
    fn resolve_ref(
        &self,
        reference: &str,
        project_id: Option<&str>,
        fetch_tag: bool,
    ) -> LocalBoxFuture<'static, Result<GitResolveRefResult, CaughtError>> {
        let asked = vec![json!(reference), json!(project_id), json!(fetch_tag)];
        self.ask("git.resolveRef", asked)
    }
}

impl ProjectPaths for MainProcess {
    fn probe_path(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        self.ask("projects.probePath", vec![json!(project_path)])
    }
}
