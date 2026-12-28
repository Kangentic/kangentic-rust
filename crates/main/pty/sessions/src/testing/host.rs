//! `PlayedHost` of `recordings/manager.ts`: a terminal host that answers what the story says.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_activity_tracking::Timers;
use kangentic_pty_host::client::transport::{
    HearEvent, HostAnswer, HostLifecycle, HostTransport, LateEnd, OnLate, RequestOptions,
    TakeAnswer,
};
use kangentic_pty_host::protocol::{HostCommand, HostRequest};
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_lifecycle::spawn::pty_spawn::KEEP_AGENT_LINES_OUT_OF_HISTORY;
use kangentic_remote_link::error::RemoteError;
use serde::Deserialize;
use serde_json::{Value, json};

use super::StoryLog;

/// `Answer` of the recordings: a value, or a failure, after some time.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PlayedAnswer {
    value: Option<Value>,
    fails: Option<String>,
    after: u64,
}

pub type PlayedAnswers = HashMap<String, VecDeque<PlayedAnswer>>;

thread_local! {
    /// The transport may be on any thread, and the timers of a story are on this one.
    static TIMERS: RefCell<Option<Rc<Timers>>> = const { RefCell::new(None) };
}

pub struct PlayedHost {
    log: StoryLog,
    answers: Mutex<PlayedAnswers>,
    host_pid: Option<u32>,
    listener: Mutex<Option<HearEvent>>,
    lifecycle: Mutex<Option<Arc<dyn HostLifecycle>>>,
    on_late: Mutex<Option<OnLate>>,
    losses: AtomicU64,
    /// The terminal that each session had last.
    terminals: Mutex<HashMap<String, u64>>,
}

/// What a host answers when the story says nothing.
fn default_answer(method: &str, params: &Value) -> Option<Value> {
    Some(match method {
        "spawn" => json!({ "ok": true, "pid": 4000 + params["ptyId"].as_u64().unwrap() }),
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

impl PlayedHost {
    pub fn new(
        log: StoryLog,
        timers: Rc<Timers>,
        answers: PlayedAnswers,
        host_pid: Option<u32>,
    ) -> Arc<Self> {
        TIMERS.set(Some(timers));
        Arc::new(Self {
            log,
            answers: Mutex::new(answers),
            host_pid,
            listener: Mutex::default(),
            lifecycle: Mutex::default(),
            on_late: Mutex::default(),
            losses: AtomicU64::default(),
            terminals: Mutex::default(),
        })
    }

    /// The host tells this on its own.
    pub fn tell(&self, event: Value) {
        let listener = self.listener.lock().unwrap().clone().unwrap();
        listener(
            serde_json::from_value(event.clone())
                .unwrap_or_else(|error| panic!("{error}: {event}")),
        );
    }

    /// The terminal that the session had last ends.
    pub fn end_terminal(&self, session_id: &str, exit_code: Value, signal: Value) {
        let pty_id = self.terminals.lock().unwrap().get(session_id).copied();
        if let Some(pty_id) = pty_id {
            self.tell(json!({
                "type": "exit", "sessionId": session_id, "ptyId": pty_id, "exitCode": exit_code, "signal": signal,
            }));
        }
    }

    pub fn go_down(&self) {
        let losses = self.losses.fetch_add(1, Ordering::Relaxed) + 1;
        let lifecycle = self.lifecycle.lock().unwrap().clone().unwrap();
        lifecycle.host_down(losses);
    }

    pub fn come_up(&self, is_restart: bool) {
        let lifecycle = self.lifecycle.lock().unwrap().clone().unwrap();
        lifecycle.host_up(is_restart);
    }

    /// The request that timed out last is answered after all.
    pub fn answer_late(&self, value: Value) {
        let on_late = self.on_late.lock().unwrap().take().unwrap();
        on_late(LateEnd::Answered(Some(value)));
    }

    pub fn set_answers(&self, method: &str, answers: VecDeque<PlayedAnswer>) {
        self.answers
            .lock()
            .unwrap()
            .insert(method.to_owned(), answers);
    }

    fn next_answer(&self, method: &str, params: &Value) -> PlayedAnswer {
        let mut answers = self.answers.lock().unwrap();
        match answers.get_mut(method) {
            Some(answers) if answers.len() > 1 => answers.pop_front().unwrap(),
            Some(answers) => answers[0].clone(),
            None => PlayedAnswer {
                value: default_answer(method, params),
                ..PlayedAnswer::default()
            },
        }
    }
}

impl HostTransport for PlayedHost {
    fn post(&self, command: HostCommand) {
        self.log.note(json!(["post", command]));
    }

    fn post_start(&self, command: HostCommand) -> u64 {
        self.post(command);
        self.losses.load(Ordering::Relaxed)
    }

    fn request(&self, request: HostRequest, options: RequestOptions, take: TakeAnswer) {
        let method = request.method().as_str();
        let mut params = request.params();
        if let Some(params) = params.as_object_mut() {
            params.shift_remove("sentAtMs");
            // What the original does not pass, because its agents' lines stay in PowerShell's history.
            let ours = KEEP_AGENT_LINES_OUT_OF_HISTORY.map(Value::from);
            if let Some(args) = params.get_mut("args").and_then(Value::as_array_mut)
                && args.ends_with(&ours)
            {
                args.truncate(args.len() - ours.len());
            }
        }
        let timeout = options.timeout.map(|timeout| timeout.as_millis());
        self.log.note(json!(["ask", method, params, timeout]));
        if options.on_late.is_some() {
            *self.on_late.lock().unwrap() = options.on_late;
        }
        if method == "spawn" {
            let session_id = params["sessionId"].as_str().unwrap().to_owned();
            let pty_id = params["ptyId"].as_u64().unwrap();
            self.terminals.lock().unwrap().insert(session_id, pty_id);
        }
        let played = self.next_answer(method, &params);
        let answer: HostAnswer = match played.fails.as_deref() {
            None => Ok(played.value),
            Some("timeout") => Err(HostRequestError::timeout(method)),
            Some("exited") => Err(HostRequestError::exited()),
            Some(message) => Err(RemoteError::new(message).into()),
        };
        // An answer never comes within the call.
        let give = move || {
            tokio::task::spawn_local(async move { take(answer) });
        };
        if played.after == 0 {
            give();
        } else {
            let timers = TIMERS.with_borrow(Clone::clone).unwrap();
            timers.after(Duration::from_millis(played.after), give);
        }
    }

    fn set_event_listener(&self, listener: HearEvent) {
        *self.listener.lock().unwrap() = Some(listener);
    }

    fn set_lifecycle_listener(&self, listener: Arc<dyn HostLifecycle>) {
        *self.lifecycle.lock().unwrap() = Some(listener);
    }

    fn host_pid(&self) -> Option<u32> {
        self.host_pid
    }

    fn stop_lost_pty_tree(&self, pid: u32) {
        self.log.note(json!(["stops tree", pid]));
    }

    fn shut_down(&self, exit_wait: Option<Duration>) {
        self.log
            .note(json!(["shutdown", exit_wait.map(|wait| wait.as_millis())]));
    }
}
