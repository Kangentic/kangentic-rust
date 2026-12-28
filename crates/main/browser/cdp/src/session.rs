//! What the driver knows about one connection to a page, and what it does with each event.
//!
//! Every change happens under the session's own lock, together with the commands that belong to it. The
//! original did both in one turn of its thread, and several of its promises rest on that: a lift sends the
//! held requests on before it disables the interception, and a frame gets its throttles and its release in
//! one go. The lock is never held across a wait.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio::time::sleep;

use crate::js;
use crate::page::{Machine, Page};
use crate::passkey::Authenticator;
use crate::throttle::{NetworkConditions, RequestHoldRule};

const CONSOLE_RING_SIZE: usize = 500;
/// Smaller, because a page opens far fewer dialogs than it logs lines, and one matters only for the call or
/// two after it.
const DIALOG_RING_SIZE: usize = 20;
/// The page's settled requests, and also how many unsettled ones are remembered.
const NETWORK_RING_SIZE: usize = 300;

/// A line the page logged.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEntry {
    #[serde(serialize_with = "js::serialize_moment")]
    pub ts: Timestamp,
    pub level: ConsoleLevel,
    pub text: String,
    pub url: Option<String>,
    #[serde(serialize_with = "js::serialize_option")]
    pub line_number: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleLevel {
    Log,
    Warn,
    Error,
    Info,
    Debug,
    Verbose,
}

impl ConsoleLevel {
    /// Chromium's own `warning` is not among the original's names, so it reads as `log`.
    fn read(level: Option<&str>) -> Self {
        match level {
            Some("warn") => Self::Warn,
            Some("error") => Self::Error,
            Some("info") => Self::Info,
            Some("debug") => Self::Debug,
            Some("verbose") => Self::Verbose,
            _ => Self::Log,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DialogType {
    Alert,
    Confirm,
    Prompt,
    Beforeunload,
}

/// A JavaScript dialog the page opened, and what it was answered with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogEntry {
    #[serde(serialize_with = "js::serialize_moment")]
    pub ts: Timestamp,
    #[serde(rename = "type")]
    pub kind: DialogType,
    pub message: String,
    /// The text a `prompt()` starts with, when the page gave one.
    pub default_prompt: Option<String>,
    pub url: Option<String>,
    /// OK when true, Cancel when false.
    pub accepted: bool,
    /// The text sent for a `prompt()`.
    pub prompt_text: Option<String>,
}

/// How a dialog is answered. The default is the safe side of all four kinds: cancel a `confirm`, decline a
/// `prompt`, and stay on the page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogResponse {
    pub accept: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_text: Option<String>,
    /// Used up by the next dialog. Otherwise it lasts until the session ends or it is armed again.
    pub once: bool,
}

/// A request the page made.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEntry {
    #[serde(serialize_with = "js::serialize_moment")]
    pub ts: Timestamp,
    pub method: String,
    pub url: String,
    /// Chromium's kind of resource (Document, XHR, Fetch, Script), when known.
    pub resource_type: Option<String>,
    /// `None` while it is under way, and when it failed before an answer.
    #[serde(serialize_with = "js::serialize_option")]
    pub status: Option<f64>,
    /// Set when it failed.
    pub error_text: Option<String>,
    /// From the request to its answer or failure. `None` while it is under way.
    #[serde(serialize_with = "js::serialize_option")]
    pub duration_ms: Option<f64>,
}

/// The viewport the page is laid out in instead of its pane. A scale factor of 0 keeps the display's own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceMetrics {
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub height: f64,
    #[serde(serialize_with = "js::serialize")]
    pub device_scale_factor: f64,
}

/// A request under way. Its start is kept beside the entry and not in it, because Chromium's timestamps
/// count from an arbitrary moment and only the difference of two means anything.
struct PendingRequest {
    entry: NetworkEntry,
    started_at: Option<f64>,
}

/// The timer that sends a held request on.
struct HoldTimer {
    cancelled: Arc<AtomicBool>,
    task: AbortHandle,
}

impl HoldTimer {
    /// The flag is read under the session's lock, so a timer that already woke up does nothing either.
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.task.abort();
    }
}

/// A paused request: the session it was paused on, and its id there.
type HoldKey = (String, String);

/// One connection to the page.
pub(crate) struct Session {
    page: Arc<dyn Page>,
    machine: Arc<dyn Machine>,
    runtime: Handle,
    /// Turns true once the page said it hands its dialogs to us, or refused to.
    pub(crate) interception_ready: watch::Receiver<bool>,
    state: Mutex<SessionState>,
}

/// The insertion order of the maps is the order the original sends in.
pub(crate) struct SessionState {
    console: VecDeque<ConsoleEntry>,
    dialogs: VecDeque<DialogEntry>,
    pub(crate) dialog_response: DialogResponse,
    network: VecDeque<NetworkEntry>,
    network_pending: IndexMap<String, PendingRequest>,
    pub(crate) focus_emulated: bool,
    pub(crate) device_metrics: Option<DeviceMetrics>,
    pub(crate) authenticator: Option<Authenticator>,
    pub(crate) network_conditions: Option<NetworkConditions>,
    /// 1 when the processor is not slowed.
    pub(crate) cpu_throttling_rate: f64,
    pub(crate) request_hold_rules: Vec<RequestHoldRule>,
    pending_holds: IndexMap<HoldKey, HoldTimer>,
    /// Requests held since rules were first set.
    pub(crate) held_total: u64,
    /// The sessions of the page's frames, each with the session it was attached through: empty for the
    /// page's own, or the frame around it.
    ///
    /// A frame from another site runs in its own process, so a throttle on the page alone never reaches it.
    /// Chromium says nothing about a frame whose parent went away, so forgetting one forgets every frame
    /// that was attached through it.
    pub(crate) frame_sessions: IndexMap<String, String>,
    pub(crate) frame_auto_attach: bool,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            console: VecDeque::new(),
            dialogs: VecDeque::new(),
            dialog_response: DialogResponse::default(),
            network: VecDeque::new(),
            network_pending: IndexMap::new(),
            focus_emulated: false,
            device_metrics: None,
            authenticator: None,
            network_conditions: None,
            cpu_throttling_rate: 1.0,
            request_hold_rules: Vec::new(),
            pending_holds: IndexMap::new(),
            held_total: 0,
            frame_sessions: IndexMap::new(),
            frame_auto_attach: false,
        }
    }
}

fn push_bounded<Entry>(ring: &mut VecDeque<Entry>, entry: Entry, size: usize) {
    ring.push_back(entry);
    while ring.len() > size {
        ring.pop_front();
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

/// An id an event names. An empty one is no id.
fn id<'event>(params: &'event Value, name: &str) -> Option<&'event str> {
    params
        .get(name)
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

impl SessionState {
    pub(crate) fn console(&self) -> Vec<ConsoleEntry> {
        self.console.iter().cloned().collect()
    }

    pub(crate) fn dialogs(&self) -> Vec<DialogEntry> {
        self.dialogs.iter().cloned().collect()
    }

    /// Settled requests, and then those still under way. A request that never settles is usually the
    /// answer an agent looks for, so it is not left out.
    pub(crate) fn network(&self) -> Vec<NetworkEntry> {
        let pending = self.network_pending.values().map(|pending| &pending.entry);
        self.network.iter().chain(pending).cloned().collect()
    }

    pub(crate) fn held_now(&self) -> usize {
        self.pending_holds.len()
    }

    #[expect(clippy::float_cmp, reason = "exactly 1 is what lifts it")]
    pub(crate) fn cpu_is_slowed(&self) -> bool {
        self.cpu_throttling_rate != 1.0
    }

    pub(crate) fn throttle_in_force(&self) -> bool {
        self.network_conditions.is_some()
            || self.cpu_is_slowed()
            || !self.request_hold_rules.is_empty()
    }

    /// The connection ended. Chromium sends every paused request on itself, so the timers have nothing left
    /// to do, and the frames went with the page.
    pub(crate) fn connection_ended(&mut self) {
        self.cancel_hold_timers(None);
        self.frame_sessions.clear();
    }

    /// Drops the timers of every hold, or of those paused on one session.
    pub(crate) fn cancel_hold_timers(&mut self, only_on: Option<&str>) {
        self.pending_holds.retain(|(paused_on, _), timer| {
            let kept = only_on.is_some_and(|session| session != paused_on);
            if !kept {
                timer.cancel();
            }
            kept
        });
    }

    /// Forgets a frame that went away, every frame attached through it, and their hold timers.
    pub(crate) fn forget_frame(&mut self, frame: &str) {
        let mut gone = vec![frame.to_owned()];
        while let Some(frame) = gone.pop() {
            if self.frame_sessions.shift_remove(&frame).is_none() {
                continue;
            }
            self.cancel_hold_timers(Some(&frame));
            let children = self
                .frame_sessions
                .iter()
                .filter(|(_, parent)| **parent == frame);
            gone.extend(children.map(|(child, _)| child.clone()));
        }
    }

    fn log_line(&mut self, now: Timestamp, params: &Value) {
        let message = params.get("message");
        let field = |name: &str| message.and_then(|message| message.get(name));
        let entry = ConsoleEntry {
            ts: now,
            level: ConsoleLevel::read(field("level").and_then(Value::as_str)),
            text: text(field("text")).unwrap_or_default(),
            url: text(field("url")),
            line_number: field("line").and_then(Value::as_f64),
        };
        push_bounded(&mut self.console, entry, CONSOLE_RING_SIZE);
    }

    fn request_sent(&mut self, now: Timestamp, params: &Value) {
        let Some(request_id) = id(params, "requestId") else {
            return;
        };
        let request = params.get("request");
        let field = |name: &str| text(request.and_then(|request| request.get(name)));
        let entry = NetworkEntry {
            ts: now,
            method: field("method").unwrap_or_else(|| "GET".to_owned()),
            url: field("url").unwrap_or_default(),
            resource_type: text(params.get("type")),
            status: None,
            error_text: None,
            duration_ms: None,
        };
        let started_at = params.get("timestamp").and_then(Value::as_f64);
        self.network_pending
            .insert(request_id.to_owned(), PendingRequest { entry, started_at });
        // A request that never settles would stay here for good, so the oldest goes.
        while self.network_pending.len() > NETWORK_RING_SIZE {
            self.network_pending.shift_remove_index(0);
        }
    }

    fn request_settled(&mut self, params: &Value) {
        let Some(PendingRequest {
            mut entry,
            started_at,
        }) = id(params, "requestId")
            .and_then(|request_id| self.network_pending.shift_remove(request_id))
        else {
            return;
        };
        entry.status = params
            .get("response")
            .and_then(|response| response.get("status"))
            .and_then(Value::as_f64);
        entry.error_text = text(params.get("errorText"));
        let ended_at = params.get("timestamp").and_then(Value::as_f64);
        entry.duration_ms = started_at
            .zip(ended_at)
            .map(|(started_at, ended_at)| js::round((ended_at - started_at) * 1000.0));
        push_bounded(&mut self.network, entry, NETWORK_RING_SIZE);
    }
}

impl Session {
    pub(crate) fn new(
        page: Arc<dyn Page>,
        machine: Arc<dyn Machine>,
        runtime: Handle,
        interception_ready: watch::Receiver<bool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            page,
            machine,
            runtime,
            interception_ready,
            state: Mutex::new(SessionState::default()),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn page_is_destroyed(&self) -> bool {
        self.page.is_destroyed()
    }

    /// One event, handled whole before the next.
    pub(crate) fn handle(self: &Arc<Self>, session: &str, method: &str, params: &Value) {
        let mut state = self.lock();
        match method {
            "Console.messageAdded" => state.log_line(self.machine.now(), params),
            "Page.javascriptDialogOpening" => self.answer_dialog(&mut state, params),
            "Network.requestWillBeSent" => state.request_sent(self.machine.now(), params),
            "Network.responseReceived" | "Network.loadingFailed" => state.request_settled(params),
            "Fetch.requestPaused" => self.request_paused(&mut state, session, params),
            "Target.attachedToTarget" => {
                if let Some(frame) = id(params, "sessionId") {
                    state
                        .frame_sessions
                        .insert(frame.to_owned(), session.to_owned());
                    self.configure_frame_soon(frame.to_owned());
                }
            }
            "Target.detachedFromTarget" => {
                if let Some(frame) = id(params, "sessionId") {
                    state.forget_frame(frame);
                }
            }
            _ => {}
        }
    }

    /// Answers every dialog, whatever it is. With `Page` enabled Chromium shows none of its own, so one
    /// left unanswered blocks the page with nothing on screen to dismiss, and every later command waits
    /// behind it for good.
    ///
    /// The answer is chosen ahead, because the tool call that would choose it later could not run.
    fn answer_dialog(&self, state: &mut SessionState, params: &Value) {
        let response = state.dialog_response.clone();
        if response.once {
            state.dialog_response = DialogResponse::default();
        }
        let prompt_text = response
            .accept
            .then(|| response.prompt_text.unwrap_or_default());
        let entry = DialogEntry {
            ts: self.machine.now(),
            kind: match params.get("type").and_then(Value::as_str) {
                Some("confirm") => DialogType::Confirm,
                Some("prompt") => DialogType::Prompt,
                Some("beforeunload") => DialogType::Beforeunload,
                _ => DialogType::Alert,
            },
            message: text(params.get("message")).unwrap_or_default(),
            default_prompt: text(params.get("defaultPrompt")),
            url: text(params.get("url")),
            accepted: response.accept,
            prompt_text: prompt_text.clone(),
        };
        push_bounded(&mut state.dialogs, entry, DIALOG_RING_SIZE);
        let mut answer = json!({ "accept": response.accept });
        if let Some(prompt_text) = prompt_text {
            answer["promptText"] = Value::from(prompt_text);
        }
        let answered = self
            .page
            .send("", "Page.handleJavaScriptDialog", Some(answer));
        self.runtime.spawn(async move {
            if answered.await.is_err() {
                // Nothing is left to try, and the dialog stays up.
                tracing::warn!(
                    "[browser-cdp] could not answer a JavaScript dialog; the pane may be blocked"
                );
            }
        });
    }

    /// Sends every paused request on, now or after its rule's delay. One never sent on hangs the page's
    /// load with nothing on screen to say why.
    fn request_paused(self: &Arc<Self>, state: &mut SessionState, session: &str, params: &Value) {
        let Some(request_id) = id(params, "requestId") else {
            return;
        };
        let url = params
            .get("request")
            .and_then(|request| request.get("url"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        // The rules can have changed while the request was on its way, so there may be none.
        let Some(delay) = state
            .request_hold_rules
            .iter()
            .find(|rule| url.contains(&rule.url_contains))
            .map(|rule| js::timeout(rule.delay_ms))
        else {
            self.continue_request(session, request_id);
            return;
        };
        state.held_total += 1;
        let key: HoldKey = (session.to_owned(), request_id.to_owned());
        let cancelled = Arc::new(AtomicBool::new(false));
        let timer = {
            let entered = self.runtime.enter();
            let waited = sleep(delay);
            drop(entered);
            // The timer keeps the session, as the original's does. One left running goes off after a detach too.
            let (this, key, cancelled) = (Arc::clone(self), key.clone(), Arc::clone(&cancelled));
            self.runtime.spawn(async move {
                waited.await;
                let mut state = this.lock();
                if !cancelled.load(Ordering::Relaxed) {
                    state.pending_holds.shift_remove(&key);
                    this.continue_request(&key.0, &key.1);
                }
            })
        };
        // As the original has it: a request paused twice under one id leaves its first timer running.
        state.pending_holds.insert(
            key,
            HoldTimer {
                cancelled,
                task: timer.abort_handle(),
            },
        );
    }

    /// Sends one paused request on, on the session it was paused on. A refusal means the interception is
    /// over, which sent the request on already.
    fn continue_request(&self, session: &str, request_id: &str) {
        if !self.page.is_destroyed() {
            self.send(
                session,
                "Fetch.continueRequest",
                Some(json!({ "requestId": request_id })),
            );
        }
    }

    /// Sends every held request on now.
    pub(crate) fn release_holds(&self, state: &mut SessionState) {
        for ((session, request_id), timer) in std::mem::take(&mut state.pending_holds) {
            timer.cancel();
            self.continue_request(&session, &request_id);
        }
    }

    /// Sends a command whose answer nobody needs.
    pub(crate) fn send(&self, session: &str, method: &str, params: Option<Value>) {
        // A reply is only an answer to read. The command is on its way without it.
        drop(self.page.send(session, method, params));
    }

    /// Sets a new frame up a moment later, never inside the event that announces it. In the original,
    /// commands sent to a frame from inside that event left it paused, and the page's load with it.
    fn configure_frame_soon(self: &Arc<Self>, frame: String) {
        let entered = self.runtime.enter();
        let waited = sleep(js::timeout(0.0));
        drop(entered);
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            waited.await;
            this.configure_frame(&frame);
        });
    }
}
