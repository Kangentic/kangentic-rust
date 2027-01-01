//! A made-up session manager and terminal. `terminal` in `fixtures/record/messages.ts` is the same for the
//! original.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_agent_common::agent::prompt::agent_reply::{AgentReply, TurnUserMessages};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_retrieval_index::worker::calls::{CallError, WorkerFailure};
use kangentic_shared_types::{ActivityState, Session, SessionEvent, SessionStatus, StringEnum};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::bench::Bench;
use super::runs::{Parts, ReaderGone, Replies, whole};
use crate::app::{Failure, InjectionOutcome, InjectionReport};
use crate::runner::abort::{AbortController, AbortSignal};
use crate::runner::started::timer_delay;
use crate::turn_end::TurnSessions;
use crate::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, OnReport, PasteOptions, TerminalPaste,
    TurnCompletion, TurnQuery, TurnTranscripts, TurnWait, TurnWaits,
};

/// What it knows of a session.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GivenSession {
    task: Option<String>,
    status: Option<String>,
    transient: bool,
    design: bool,
    anchor: Option<Value>,
    writable: Option<bool>,
    starting: bool,
    queues: bool,
    bracketed: Option<bool>,
    agent: Option<String>,
    folder: Option<String>,
    activity: Option<String>,
    background: bool,
    /// Counts its turns.
    serial: Option<f64>,
    left_plan_at: Option<f64>,
}

impl GivenSession {
    fn is_idle(&self) -> bool {
        self.activity
            .as_deref()
            .is_none_or(|activity| activity == "idle")
    }
}

/// Members of a session, of which a change names only some.
pub(super) type SessionMembers = Map<String, Value>;

/// One wait for the end of a turn: `waitForTurnCompletion`, which another task ports.
struct Waiter {
    session_id: String,
    wait: TurnWait,
    timers: Rc<Timers>,
    is_idle: Cell<bool>,
    last_output_at: Cell<f64>,
    complete_since: Cell<Option<f64>>,
    next_check: Cell<Option<TimerId>>,
    over: RefCell<Option<oneshot::Sender<TurnCompletion>>>,
}

impl Waiter {
    fn finish(&self, completion: TurnCompletion) {
        if let Some(over) = self.over.take() {
            _ = over.send(completion);
        }
    }

    fn evaluate(self: &Rc<Self>, terminal: &Rc<Terminal>) {
        if self.over.borrow().is_none() {
            return;
        }
        if let Some(timer) = self.next_check.take() {
            self.timers.clear(timer);
        }
        let is_held = || {
            terminal
                .given(&self.session_id)
                .is_some_and(|session| session.background)
        };
        if !(self.is_idle.get() || (self.wait.accept_held && is_held())) {
            self.complete_since.set(None);
            return;
        }
        let now = self.timers.now_ms();
        let complete_since = self.complete_since.get().unwrap_or(now);
        self.complete_since.set(Some(complete_since));
        let quiet_left = self.wait.quiet_ms.unwrap_or(1_500.0) - (now - self.last_output_at.get());
        let give_up_left = self
            .wait
            .idle_without_quiet_ms
            .map(|give_up| give_up - (now - complete_since));
        let left = give_up_left.map_or(quiet_left, |left| left.min(quiet_left));
        if left <= 0.0 {
            return self.finish(TurnCompletion::Completed);
        }
        let (waiter, terminal) = (self.clone(), terminal.clone());
        let timer = self
            .timers
            .after(timer_delay(left), move || waiter.evaluate(&terminal));
        self.next_check.set(Some(timer));
    }
}

pub(super) struct Terminal {
    pub(super) bench: Rc<Bench>,
    pub(super) parts: Parts,
    sessions: RefCell<BTreeMap<String, SessionMembers>>,
    pending_keys: RefCell<HashSet<String>>,
    outcomes: RefCell<Vec<Option<OnReport>>>,
    waiters: RefCell<Vec<Rc<Waiter>>>,
    /// Whether each typed message came with a verifier.
    pub(super) verified: RefCell<Vec<bool>>,
    /// The session moves its own task.
    pub(super) is_in_own_call: Cell<bool>,
    /// Stopped when somebody next asks for a task's pending keys: a move that lands between two steps.
    pub(super) stop_at_next_look: RefCell<Option<AbortController>>,
    itself: std::rc::Weak<Self>,
}

impl Terminal {
    pub(super) fn new(
        bench: &Rc<Bench>,
        replies: Replies,
        sessions: BTreeMap<String, SessionMembers>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|itself| Self {
            bench: bench.clone(),
            parts: Parts::new(bench, replies),
            sessions: RefCell::new(sessions),
            pending_keys: RefCell::default(),
            outcomes: RefCell::default(),
            waiters: RefCell::default(),
            verified: RefCell::default(),
            is_in_own_call: Cell::new(false),
            stop_at_next_look: RefCell::default(),
            itself: itself.clone(),
        })
    }

    fn given(&self, session_id: &str) -> Option<GivenSession> {
        let members = self.sessions.borrow().get(session_id).cloned()?;
        Some(serde_json::from_value(members.into()).unwrap())
    }

    pub(super) fn task_of(&self, session_id: &str) -> String {
        let task = self.given(session_id).and_then(|session| session.task);
        task.unwrap_or_else(|| "task".to_owned())
    }

    pub(super) fn change(&self, session_id: &str, members: SessionMembers) {
        let mut sessions = self.sessions.borrow_mut();
        sessions
            .entry(session_id.to_owned())
            .or_default()
            .extend(members);
    }

    pub(super) fn set(&self, session_id: &str, name: &str, value: &str) {
        self.change(
            session_id,
            SessionMembers::from_iter([(name.to_owned(), json!(value))]),
        );
    }

    fn waiters_of(&self, session_id: &str) -> Vec<Rc<Waiter>> {
        let mut waiters = self.waiters.borrow_mut();
        waiters.retain(|waiter| waiter.over.borrow().is_some());
        let of_session = waiters
            .iter()
            .filter(|waiter| waiter.session_id == session_id);
        of_session.cloned().collect()
    }

    /// `activity`
    pub(super) fn activity(self: &Rc<Self>, session_id: &str, state: &str) {
        self.set(session_id, "activity", state);
        for waiter in self.waiters_of(session_id) {
            waiter.is_idle.set(state == "idle");
            waiter.evaluate(self);
        }
    }

    /// `output-seen`
    pub(super) fn output(self: &Rc<Self>, session_id: &str) {
        for waiter in self.waiters_of(session_id) {
            waiter.last_output_at.set(self.bench.timers.now_ms());
            waiter.evaluate(self);
        }
    }

    /// `exit`
    pub(super) fn exited(&self, session_id: &str) {
        for waiter in self.waiters_of(session_id) {
            waiter.finish(TurnCompletion::Exited);
        }
    }

    pub(super) fn set_keys_pending(&self, task_id: &str, is_pending: bool) {
        let mut pending = self.pending_keys.borrow_mut();
        if is_pending {
            pending.insert(task_id.to_owned());
        } else {
            pending.remove(task_id);
        }
    }

    pub(super) fn keys_done(&self, index: usize, report: &InjectionReport) {
        let heard = self.outcomes.borrow_mut()[index].take().unwrap();
        heard(report);
    }

    /// A wait that ends with yes, unless the world says something else or the signal stops it.
    fn wait(
        &self,
        part: &str,
        values: Vec<Value>,
        signal: Option<&AbortSignal>,
    ) -> LocalBoxFuture<'static, bool> {
        let answer = self.parts.ask(part, values, signal.cloned());
        Box::pin(async move { answer.await.is_ok_and(|answer| answer != json!(false)) })
    }

    fn read_turn(
        &self,
        part: &str,
        query: TurnQuery,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Result<Value, CallError>> {
        let facts = json!({
            "sessionType": query.session_type, "agentSessionId": query.agent_session_id, "cwd": query.cwd,
            "cliTarget": query.cli_target, "transcriptPath": query.transcript_path,
        });
        let values = [
            facts,
            json!(query.since.as_ref().map(anchor_json)),
            whole(timeout_ms),
        ];
        let answer = self.parts.ask(part, values, None);
        Box::pin(async move {
            answer.await.map_err(|error| {
                if error.is::<ReaderGone>() {
                    CallError::Unavailable(error.to_string())
                } else {
                    CallError::Failed(WorkerFailure {
                        message: error.to_string(),
                        name: None,
                        code: None,
                    })
                }
            })
        })
    }
}

impl AgentSessions for Terminal {
    fn get(&self, session_id: &str) -> Option<Session> {
        let given = self.given(session_id)?;
        let status = given.status.as_deref().unwrap_or("running");
        if status == "gone" {
            return None;
        }
        let session = json!({
            "id": session_id, "taskId": given.task.as_deref().unwrap_or("task"), "projectId": "project",
            "pid": null, "status": status, "shell": "", "cwd": "", "startedAt": "t", "exitCode": null,
            "resuming": false, "transient": given.transient, "agentSessionId": null,
            "designAgentFor": given.design.then(|| given.task.as_deref().unwrap_or("task")),
        });
        Some(serde_json::from_value(session).unwrap())
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        let ids: Vec<String> = self.sessions.borrow().keys().cloned().collect();
        let mut sessions = ids.iter().filter_map(|id| self.get(id));
        sessions.find(|session| {
            session.task_id == task_id
                && matches!(
                    session.status,
                    SessionStatus::Running | SessionStatus::Queued
                )
        })
    }

    fn is_writable(&self, session_id: &str) -> bool {
        let is_running = self
            .get(session_id)
            .is_some_and(|session| session.status == SessionStatus::Running);
        is_running
            && self
                .given(session_id)
                .is_some_and(|session| session.writable != Some(false))
    }

    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.given(session_id)
            .is_some_and(|session| session.starting)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.given(session_id)?.agent
    }

    fn command_folder(&self, session_id: &str) -> Option<String> {
        self.given(session_id)?.folder
    }

    fn queues_paste_mid_turn(&self, session_id: &str) -> bool {
        self.given(session_id).is_some_and(|session| session.queues)
    }

    fn is_in_bracketed_paste_mode(&self, session_id: &str) -> bool {
        self.given(session_id)
            .is_some_and(|session| session.bracketed == Some(true))
    }

    fn agent_launched(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        self.wait(
            "launched",
            vec![json!(session_id), whole(timeout_ms)],
            Some(signal),
        )
    }

    fn agent_ready(&self, session_id: &str) -> LocalBoxFuture<'static, bool> {
        self.wait("ready", vec![json!(session_id)], None)
    }

    fn input_ready(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        self.wait(
            "input",
            vec![json!(session_id), whole(timeout_ms)],
            Some(signal),
        )
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        let answer = self.parts.ask("draft", [json!(session_id)], None);
        Box::pin(async move { Ok(answer.await?.as_str().map(str::to_owned)) })
    }

    fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor> {
        anchor_of(&self.given(session_id)?.anchor?)
    }
}

impl SessionTurns for Terminal {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        let activity = self.given(session_id)?.activity;
        activity.map_or(Some(ActivityState::Idle), |activity| {
            ActivityState::from_text(&activity)
        })
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.given(session_id)
            .is_some_and(|session| session.background)
    }
}

impl TurnSessions for Terminal {
    fn current_work_serial(&self, session_id: &str) -> Option<f64> {
        self.get(session_id)?;
        Some(self.given(session_id)?.serial.unwrap_or(1.0))
    }

    #[expect(clippy::float_cmp, reason = "a count")]
    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool {
        let serial = self.given(session_id).and_then(|session| session.serial);
        serial.unwrap_or(1.0) == work_serial
    }

    fn is_internal_event(&self, _: &str, event: &SessionEvent) -> bool {
        event.detail.as_deref() == Some("internal")
    }

    fn had_left_plan_mode_by(&self, session_id: &str, at_ms: f64) -> bool {
        let left = self
            .given(session_id)
            .and_then(|session| session.left_plan_at);
        left.is_some_and(|left| left <= at_ms)
    }

    fn is_in_own_call(&self, _: &str) -> bool {
        self.is_in_own_call.get()
    }
}

/// An anchor as the original writes it. `null` is none.
pub(super) fn anchor_of(value: &Value) -> Option<TranscriptAnchor> {
    Some(TranscriptAnchor {
        agent_session_id: value["agentSessionId"].as_str()?.to_owned(),
        byte_offset: value["byteOffset"].as_u64().unwrap(),
        opens_conversation: value["opensConversation"] == json!(true),
    })
}

fn anchor_json(anchor: &TranscriptAnchor) -> Value {
    let mut value =
        json!({ "agentSessionId": anchor.agent_session_id, "byteOffset": anchor.byte_offset });
    if anchor.opens_conversation {
        value["opensConversation"] = json!(true);
    }
    value
}

/// The reader of conversations.
impl TurnTranscripts for Terminal {
    fn final_reply(
        &self,
        query: TurnQuery,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Result<Option<AgentReply>, CallError>> {
        let answer = self.read_turn("reply", query, timeout_ms);
        Box::pin(async move {
            let reply = answer.await?;
            Ok((!reply.is_null()).then(|| AgentReply {
                text: reply["text"].as_str().unwrap().to_owned(),
                uuid: reply["uuid"].as_str().unwrap().to_owned(),
                ts: serde_json::from_value(reply["ts"].clone()).unwrap(),
            }))
        })
    }

    fn user_messages(
        &self,
        query: TurnQuery,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Result<Option<TurnUserMessages>, CallError>> {
        let answer = self.read_turn("user", query, timeout_ms);
        Box::pin(async move {
            let said = answer.await?;
            Ok((!said.is_null()).then(|| TurnUserMessages {
                messages: serde_json::from_value(said["messages"].clone()).unwrap(),
                interrupted_after: serde_json::from_value(said["interruptedAfter"].clone())
                    .unwrap_or(None),
            }))
        })
    }

    fn reports_user_messages(&self, session_type: &str) -> Option<bool> {
        match session_type {
            "claude_agent" => Some(true),
            "run_script" => None,
            _ => Some(false),
        }
    }
}

impl TurnWaits for Terminal {
    fn completion(
        &self,
        session_id: &str,
        wait: TurnWait,
    ) -> LocalBoxFuture<'static, TurnCompletion> {
        let (over, mut ended) = oneshot::channel();
        let signal = wait.signal.clone();
        if signal.is_aborted() {
            return Box::pin(async { TurnCompletion::Aborted });
        }
        let timers = self.bench.timers.clone();
        let timeout_ms = wait.timeout_ms.unwrap_or_else(|| self.paint_give_up_ms());
        let waiter = Rc::new(Waiter {
            session_id: session_id.to_owned(),
            is_idle: Cell::new(
                self.given(session_id)
                    .is_some_and(|session| session.is_idle()),
            ),
            last_output_at: Cell::new(timers.now_ms()),
            complete_since: Cell::default(),
            next_check: Cell::default(),
            over: RefCell::new(Some(over)),
            wait,
            timers: timers.clone(),
        });
        self.waiters.borrow_mut().push(waiter.clone());
        let timed_out = waiter.clone();
        timers.after(timer_delay(timeout_ms), move || {
            timed_out.finish(TurnCompletion::Timeout);
        });
        waiter.evaluate(&self.itself.upgrade().unwrap());
        Box::pin(async move {
            match select(&mut ended, signal.aborted()).await {
                Either::Left((completion, _)) => completion.unwrap(),
                Either::Right(_) => {
                    waiter.finish(TurnCompletion::Aborted);
                    TurnCompletion::Aborted
                }
            }
        })
    }

    fn paint_give_up_ms(&self) -> f64 {
        120_000.0
    }
}

impl KeyScheduler for Terminal {
    fn schedule(&self, message: AgentMessage, on_outcome: OnReport) {
        let mut outcomes = self.outcomes.borrow_mut();
        self.verified.borrow_mut().push(message.verifier.is_some());
        self.bench.log(json!([
            "keys",
            outcomes.len(),
            message.task_id,
            message.session_id,
            message.message,
            message.mode,
            message.freshly_spawned
        ]));
        outcomes.push(Some(on_outcome));
    }

    /// `deliverExitMessage`, which another task ports.
    fn deliver(
        &self,
        message: AgentMessage,
        signal: &AbortSignal,
        abort_reason: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (sender, mut typed) = oneshot::channel();
        self.schedule(
            message,
            Box::new(move |report| _ = sender.send(report.clone())),
        );
        let (signal, abort_reason) = (signal.clone(), abort_reason.to_owned());
        Box::pin(async move {
            let Either::Left((report, _)) = select(&mut typed, signal.aborted()).await else {
                return Err(RefusalError::new(abort_reason).into());
            };
            let report = report.unwrap();
            match report.outcome {
                InjectionOutcome::Confirmed | InjectionOutcome::Unconfirmed => Ok(()),
                outcome => {
                    let outcome = json!(outcome);
                    let ended = format!("The message was {}.", outcome.as_str().unwrap());
                    Err(RefusalError::new(report.reason.unwrap_or(ended)).into())
                }
            }
        })
    }

    fn has_pending(&self, task_id: &str) -> bool {
        if let Some(stop) = self.stop_at_next_look.take() {
            stop.abort();
        }
        self.pending_keys.borrow().contains(task_id)
    }

    fn idle(
        &self,
        task_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, KeysIdle> {
        let values = [json!(task_id), whole(timeout_ms)];
        let answer = self.parts.ask("keys-idle", values, Some(signal.clone()));
        Box::pin(async move {
            match answer.await.as_ref().map(Value::as_str) {
                Err(_) | Ok(Some("aborted")) => KeysIdle::Aborted,
                Ok(Some("timeout")) => KeysIdle::Timeout,
                Ok(_) => KeysIdle::Idle,
            }
        })
    }
}

impl TerminalPaste for Terminal {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let said = json!({
            "source": options.source,
            "automated": options.automated,
            "person": options.is_from_person,
            "bracketed": options.bracketed,
            "clearance": options.clearance_timeout_ms.map(whole),
            "once": options.without_second_enter,
            "verified": options.verifier.is_some(),
        });
        let values = [json!(session_id), json!(content), said];
        let answer = self.parts.ask("paste", values, options.signal);
        Box::pin(async move {
            answer.await?;
            if let Some(entered) = options.on_entered {
                entered();
            }
            Ok(())
        })
    }
}
