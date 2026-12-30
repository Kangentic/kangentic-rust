//! A terminal host that answers every request at once and writes down what it was asked.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use kangentic_pty_host::client::transport::{HearEvent, HostTransport, RequestOptions, TakeAnswer};
use kangentic_pty_host::protocol::{HostCommand, HostRequest};
use serde_json::{Value, json};

#[derive(Default)]
struct State {
    asked: Vec<Value>,
    /// The terminal that each session had last.
    terminals: HashMap<String, u64>,
    /// What a test has a request answer instead.
    answers: HashMap<String, Value>,
}

/// The host of [`crate::QuietSessions`].
#[derive(Default)]
pub struct QuietHost {
    state: Mutex<State>,
    listener: Mutex<Option<HearEvent>>,
}

fn default_answer(method: &str, params: &Value) -> Option<Value> {
    Some(match method {
        "spawn" => json!({ "ok": true, "pid": 4000 + params["ptyId"].as_u64().unwrap_or(0) }),
        "listProcesses" | "getOutputPeek" => json!([]),
        "drainWrites" => json!(true),
        "getPromptDraft" | "closeProject" | "remote" => Value::Null,
        "getScrollback" | "getRawScrollback" | "getSerializedFrame" => json!(""),
        "getSeedFrame" => {
            json!({ "frame": "", "barrierOffset": 0, "settleMs": 0, "serializeMs": 0 })
        }
        "getScrollbackForRenderer" => json!({ "sentToPort": true }),
        "awaitAgentExit" => json!({ "found": [], "stillRunning": [], "waitedMs": 0 }),
        "getDiagnostics" => json!({ "pipeline": [], "dimensions": [] }),
        "openHistoryView" => json!("opened"),
        _ => return None,
    })
}

impl QuietHost {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn listener(&self) -> Option<HearEvent> {
        let listener = self.listener.lock();
        listener.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// From now on the request of this method answers this.
    pub fn answer(&self, method: &str, value: Value) {
        self.state().answers.insert(method.to_owned(), value);
    }

    /// The host tells this on its own, such as `{"type": "exit", ...}`. Gives whether it is an event.
    pub fn tell(&self, event: Value) -> bool {
        let Some(listener) = self.listener() else {
            return false;
        };
        serde_json::from_value(event)
            .map(|event| listener(event))
            .is_ok()
    }

    /// The terminal that the session had last ends.
    pub fn end_terminal(&self, session_id: &str, exit_code: i64) -> bool {
        let Some(pty_id) = self.terminal_of(session_id) else {
            return false;
        };
        self.tell(json!({
            "type": "exit", "sessionId": session_id, "ptyId": pty_id, "exitCode": exit_code,
            "signal": null,
        }))
    }

    #[must_use]
    pub fn terminal_of(&self, session_id: &str) -> Option<u64> {
        self.state().terminals.get(session_id).copied()
    }

    #[must_use]
    pub fn take_asked(&self) -> Vec<Value> {
        std::mem::take(&mut self.state().asked)
    }
}

impl HostTransport for QuietHost {
    fn post(&self, command: HostCommand) {
        let command = serde_json::to_value(command).unwrap_or_default();
        self.state().asked.push(command);
    }

    fn request(&self, request: HostRequest, _options: RequestOptions, take: TakeAnswer) {
        let method = request.method().as_str();
        let mut params = request.params();
        if let Some(params) = params.as_object_mut() {
            params.shift_remove("sentAtMs");
        }
        let answer = {
            let mut state = self.state();
            state
                .asked
                .push(json!({ "ask": method, "params": params.clone() }));
            if method == "spawn"
                && let Some(session_id) = params["sessionId"].as_str()
                && let Some(pty_id) = params["ptyId"].as_u64()
            {
                state.terminals.insert(session_id.to_owned(), pty_id);
            }
            let given = state.answers.get(method).cloned();
            given.or_else(|| default_answer(method, &params))
        };
        // An answer never comes within the call.
        tokio::task::spawn_local(async move { take(Ok(answer)) });
    }

    fn set_event_listener(&self, listener: HearEvent) {
        let mut heard = self.listener.lock().unwrap_or_else(PoisonError::into_inner);
        *heard = Some(listener);
    }

    fn host_pid(&self) -> Option<u32> {
        None
    }

    fn shut_down(&self, _exit_wait: Option<Duration>) {}
}

impl std::fmt::Debug for QuietHost {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("QuietHost").finish_non_exhaustive()
    }
}
