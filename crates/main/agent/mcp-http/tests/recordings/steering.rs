//! The tools that steer another agent: a message to it, a resume, and the wait for its turn to end.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::caller_task::CallerSessions;
use kangentic_agent_mcp_http::tools::agent_sessions::{AgentSessions, SessionChange};
use kangentic_agent_mcp_http::tools::session_send::{
    DeliverWhen, MessagePaste, SendLimits, SendOutcome, SendRequest, SessionSends,
};
use kangentic_agent_mcp_http::tools::steering_tools::{
    self, DesignAgent, DesignPaste, HeldMessages, PasteDesign, ResumeEnd, ResumeOutcome,
    ResumeRefusal, ResumeRequest, SteeringTools, TaskResumes, held_message_reply,
    resume_task_reply,
};
use kangentic_agent_mcp_http::tools::turn_wait::{
    TurnTarget, TurnWaitOptions, TurnWaitOutcome, TurnWaitResult, clamp_turn_wait_timeout,
    wait_for_turn_end,
};
use kangentic_agent_mcp_http::tools::turn_wait_tools::{self, describe_turn_wait};
use kangentic_agent_mcp_http::{ToolError, Toolbox};

use kangentic_artifacts::artifacts::design_agent::send::DesignSend;
use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_automations::held_messages::{HoldOutcome, HoldTaskMessage};
use kangentic_db_repositories::HeldMessageCaller;
use kangentic_mcp_server::CancellationToken;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{ActivityState, ActivityStatsSnapshotRecentTransition, Number};
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, oneshot};
use tokio::time::Instant;

use crate::world::{Agent, Log, OWN, World, assert_no_database_is_held, lock, merge};

/// 2026-08-04T12:00:00.000Z
const NOW: i64 = 1_785_844_800_000;

/// The task of the agent that calls.
const TASK: &str = "11111111-0000-4000-8000-000000000001";

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn state_of(value: &Value) -> Option<ActivityState> {
    serde_json::from_value(value.clone()).unwrap()
}

/// The sessions of a recording, which its steps change.
struct Sessions {
    known: Mutex<Value>,
    live: Value,
    changes: broadcast::Sender<SessionChange>,
}

impl Sessions {
    fn new(known: &Value, live: &Value) -> Arc<Self> {
        Arc::new(Self {
            known: Mutex::new(if known.is_null() {
                json!({})
            } else {
                known.clone()
            }),
            live: live.clone(),
            changes: broadcast::channel(16).0,
        })
    }

    fn fact(&self, session_id: &str, name: &str) -> Value {
        assert_no_database_is_held();
        lock(&self.known)[session_id][name].clone()
    }
}

impl CallerSessions for Sessions {
    fn task_of(&self, session_id: &str) -> Option<String> {
        text(&self.fact(session_id, "task"))
    }

    fn command_terminal_slot(&self, session_id: &str) -> Option<String> {
        text(&self.fact(session_id, "slot"))
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        text(&self.fact(session_id, "designs"))
    }

    fn command_terminal_name(&self, _: &str, _: &str) -> Option<String> {
        None
    }
}

impl AgentSessions for Sessions {
    fn is_writable(&self, session_id: &str) -> bool {
        assert_no_database_is_held();
        let mut known = lock(&self.known);
        let Some(session) = known.get_mut(session_id) else {
            return false;
        };
        // It takes input after it was looked at this many times.
        if let Some(looks) = session["opensAfter"].as_u64() {
            session["opensAfter"] = json!(looks.saturating_sub(1));
            return looks == 0;
        }
        session["closed"] != true
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        let state = state_of(&self.fact(session_id, "state"));
        // What it is from the second look on.
        let mut known = lock(&self.known);
        if let Some(next) = known[session_id].get("then").cloned() {
            known[session_id]["state"] = next;
        }
        state
    }

    fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        text(&self.fact(session_id, "blocker"))
    }

    fn live_session_of_task(&self, task_id: &str) -> Option<String> {
        assert_no_database_is_held();
        text(&self.live[task_id])
    }

    fn project_of(&self, session_id: &str) -> Option<String> {
        text(&self.fact(session_id, "project"))
    }

    fn recent_transitions(&self, session_id: &str) -> Vec<ActivityStatsSnapshotRecentTransition> {
        let changes = self.fact(session_id, "changes");
        let transition = |change: &Value| {
            serde_json::from_value(json!({
                "ts": NOW + change[0].as_i64().unwrap(), "from": change[1], "to": change[2],
                "reasonKind": "idle", "trigger": "",
            }))
            .unwrap()
        };
        changes
            .as_array()
            .into_iter()
            .flatten()
            .map(transition)
            .collect()
    }

    fn changes(&self) -> broadcast::Receiver<SessionChange> {
        self.changes.subscribe()
    }
}

/// Lets everything that can go on do so.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// A clock that moves when a step says so.
struct Hands(AtomicI64);

impl Clock for Hands {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Notes each paste with the step it happened in. While `is_open`, a paste lasts until a step ends it.
struct Pastes {
    step: Arc<AtomicUsize>,
    log: Log,
    is_open: bool,
    unfinished: Mutex<VecDeque<oneshot::Sender<Option<String>>>>,
}

impl MessagePaste for Pastes {
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        clearance: Option<Duration>,
        entered: Box<dyn FnOnce() + Send>,
    ) -> BoxFuture<'static, Result<(), ToolError>> {
        let step = self.step.load(Ordering::SeqCst);
        let clearance = clearance.map(|clearance| clearance.as_millis() as u64);
        self.log
            .push(json!([step, session_id, text, "mcp", true, clearance]));
        entered();
        if !self.is_open {
            return async { Ok(()) }.boxed();
        }
        let (end, ended) = oneshot::channel();
        lock(&self.unfinished).push_back(end);
        async move {
            match ended.await.unwrap() {
                Some(error) => Err(ToolError::new(&error)),
                None => Ok(()),
            }
        }
        .boxed()
    }
}

fn outcome_json(outcome: &SendOutcome) -> Value {
    match outcome {
        Ok(sent) => json!({
            "status": sent.status, "sessionId": sent.session_id,
            "targetActivity": sent.target_activity.map_or("unknown", |state| state.as_str()),
            "hopDepth": sent.hop_depth,
        }),
        Err(error) => json!({ "error": error }),
    }
}

/// Runs the steps of a script. Each entry of the answer has the number of the step it belongs to.
async fn sends(script: &Value) -> Value {
    let step = Arc::new(AtomicUsize::new(0));
    let (records, answers, mut reads) = (Log::default(), Log::default(), Vec::new());
    let sessions = Sessions::new(&script["sessions"], &Value::Null);
    let clock = Arc::new(Hands(AtomicI64::new(NOW)));
    let pastes = Arc::new(Pastes {
        step: Arc::clone(&step),
        log: Log::default(),
        is_open: script["open"] == true,
        unfinished: Mutex::default(),
    });
    let usual = SendLimits::default();
    let limit = |name: &str| script["limits"][name].as_u64();
    let limits = SendLimits {
        sends_per_window: limit("maxSendsPerWindow")
            .map_or(usual.sends_per_window, |most| most as usize),
        window_ms: limit("windowMs").map_or(usual.window_ms, |window| window as i64),
        hop_depth: limit("maxHopDepth").map_or(usual.hop_depth, |most| most as u32),
    };
    let coordinator = SessionSends::new(
        Arc::<Sessions>::clone(&sessions),
        Arc::<Pastes>::clone(&pastes),
        Arc::<Hands>::clone(&clock),
        Handle::current(),
        limits,
    );
    let is_record_broken = script["recordFails"] == true;
    for (at, given) in script["steps"].as_array().unwrap().iter().enumerate() {
        step.store(at, Ordering::SeqCst);
        let name = given[1].as_str().unwrap_or_default();
        match given[0].as_str().unwrap() {
            "send" => {
                let (send, records, now) = (&given[1], records.clone(), Arc::clone(&step));
                let request = SendRequest {
                    target_session_id: text(&send["to"]).unwrap(),
                    message: text(&send["text"]).unwrap_or_else(|| "Hello".to_owned()),
                    caller_session_id: text(&send["from"]),
                    deliver_when: match send["when"].as_str() {
                        Some("idle") => DeliverWhen::Idle,
                        _ => DeliverWhen::Now,
                    },
                    record: Arc::new(move |sent| {
                        let mut entry = Map::new();
                        entry.insert("targetSessionId".to_owned(), json!(sent.target_session_id));
                        if let Some(caller) = sent.caller_session_id {
                            entry.insert("callerSessionId".to_owned(), json!(caller));
                        }
                        entry.insert("message".to_owned(), json!(sent.message));
                        entry.insert("status".to_owned(), json!(sent.status));
                        if let Some(error) = sent.error {
                            entry.insert("error".to_owned(), json!(error));
                        }
                        records.push(json!([now.load(Ordering::SeqCst), at, entry]));
                        if is_record_broken {
                            return Err(ToolError::new("disk I/O error"));
                        }
                        Ok(())
                    }),
                };
                let (coordinator, answers) = (Arc::clone(&coordinator), answers.clone());
                let now = Arc::clone(&step);
                tokio::spawn(async move {
                    let outcome = coordinator.send(request).await;
                    answers.push(json!([
                        now.load(Ordering::SeqCst),
                        at,
                        outcome_json(&outcome)
                    ]));
                });
            }
            "set" => merge(&mut lock(&sessions.known)[name], &given[2]),
            "activity" => {
                lock(&sessions.known)[name]["state"] = given[2].clone();
                coordinator.on_activity(name, state_of(&given[2]));
            }
            "exit" => {
                lock(&sessions.known).as_object_mut().unwrap().remove(name);
                coordinator.on_exit(name);
            }
            "tick" => {
                clock
                    .0
                    .fetch_add(given[1].as_i64().unwrap(), Ordering::SeqCst);
            }
            "hold" => reads.push(json!([at, coordinator.reserve_hold_slot(name)])),
            "end" => {
                if let Some(end) = lock(&pastes.unfinished).pop_front() {
                    end.send(text(&given[1])).unwrap();
                }
            }
            "read" => {
                let (pending, entered) = (
                    coordinator.pending_for(name),
                    coordinator.last_entered_at(name),
                );
                reads.push(json!([at, pending, entered]));
            }
            "sizes" => reads.push(json!([at, coordinator.state_sizes()])),
            "dispose" => coordinator.dispose(),
            other => panic!("{other}"),
        }
        settle().await;
    }
    json!({ "pastes": pastes.log.take(), "records": records.take(), "answers": answers.take(), "reads": reads })
}

#[tokio::test]
async fn sends_messages_one_after_the_other_and_stops_a_loop() {
    for case in cases("session-sends") {
        case.assert_returns(&sends(&case.argument(0)).await);
    }
}

/// The time tokio's paused clock shows.
struct Paused(Instant);

impl Clock for Paused {
    fn now_ms(&self) -> i64 {
        NOW + self.0.elapsed().as_millis() as i64
    }
}

/// The agent of a recording that is waited on.
struct Target(Mutex<Value>);

impl TurnTarget for Target {
    fn current_session(&self) -> Option<String> {
        text(&lock(&self.0)["live"])
    }

    fn arriving(&self) -> bool {
        lock(&self.0)["arriving"] == true
    }

    fn pending_sends(&self, _: &str) -> usize {
        lock(&self.0)["pending"].as_u64().unwrap_or(0) as usize
    }

    fn last_entered_at(&self, _: &str) -> Option<i64> {
        lock(&self.0)["entered"]
            .as_i64()
            .map(|entered| NOW + entered)
    }
}

fn result_json(result: &TurnWaitResult, base: i64) -> Value {
    json!({
        "outcome": result.outcome,
        "state": result.state,
        "sessionId": result.session_id,
        "turnEndedAt": result.turn_ended_at.map(|ended_at| ended_at as i64 - base),
        "turnStarted": result.turn_started,
        "pendingSends": result.pending_sends,
        "waitedMs": result.waited_ms,
        "aborted": result.is_aborted,
    })
}

/// Waits, while what the case says happens at its times.
async fn waits(wait: &Value) -> Value {
    let mut known = json!({ "live": "s" });
    merge(&mut known, wait);
    let sessions = Sessions::new(&wait["sessions"], &Value::Null);
    let target = Target(Mutex::new(known));
    let cancelled = CancellationToken::new();
    if wait["abort"] == true {
        cancelled.cancel();
    }
    let start = Instant::now();
    let options = TurnWaitOptions {
        since: (NOW + wait["since"].as_i64().unwrap()) as f64,
        timeout: Duration::from_millis(wait["timeoutMs"].as_u64().unwrap()),
        cancelled: cancelled.clone(),
    };
    let changes = async {
        for change in wait["changes"].as_array().into_iter().flatten() {
            let at = Duration::from_millis(change[0].as_u64().unwrap());
            tokio::time::sleep_until(start + at).await;
            merge(&mut lock(&target.0), &change[1]);
            if let Some(changed) = change[1].get("sessions") {
                merge(&mut lock(&sessions.known), changed);
            }
            if let Some(event) = change[2].as_str() {
                let session_id = change[3].as_str().unwrap_or("s");
                let activity = (event == "activity").then(|| sessions.activity(session_id));
                // A fifth value sends the event that often, all before the waiter runs again.
                let times = change[4].as_u64().unwrap_or(1);
                let change = SessionChange {
                    session_id: session_id.into(),
                    activity: activity.flatten(),
                };
                for _ in 0..times {
                    sessions.changes.send(change.clone()).unwrap();
                }
            }
            if change[1]["abort"] == true {
                cancelled.cancel();
            }
        }
        std::future::pending::<TurnWaitResult>().await
    };
    let clock = Paused(start);
    let result = tokio::select! {
        result = wait_for_turn_end(&*sessions, &target, &clock, options) => result,
        result = changes => result,
    };
    json!({ "result": result_json(&result, NOW), "listeners": sessions.changes.receiver_count() })
}

#[tokio::test(start_paused = true)]
async fn waits_until_a_turn_that_counts_has_ended() {
    for case in cases("turn-waits") {
        case.assert_returns(&waits(&case.argument(0)).await);
    }
    for case in cases("turn-wait-timeouts") {
        let clamped = clamp_turn_wait_timeout(case.argument(0));
        case.assert_returns(&(clamped.as_millis() as u64));
    }
}

fn resume_end(outcome: &Value) -> ResumeEnd {
    let held = outcome["held"] == true;
    let refusal = &outcome["refusal"];
    let error = |of: &Value| text(&of["error"]).unwrap();
    match outcome["kind"].as_str().unwrap() {
        "resumed" => ResumeEnd::Resumed { held },
        "queued" => ResumeEnd::Queued { held },
        "in_flight" => ResumeEnd::InFlight { held },
        "superseded" => ResumeEnd::Superseded { held },
        "failed" => ResumeEnd::Failed {
            held,
            error: error(outcome),
        },
        "refused" => ResumeEnd::Refused(match refusal["reason"].as_str().unwrap() {
            "not_owner" => ResumeRefusal::NotOwner,
            "column" => {
                ResumeRefusal::Column(serde_json::from_value(refusal["column"].clone()).unwrap())
            }
            "not_paused" => ResumeRefusal::NotPaused,
            "workflow_paused" => ResumeRefusal::WorkflowPaused,
            "workflow_recovery" => ResumeRefusal::WorkflowRecovery,
            "hold_refused" => ResumeRefusal::Hold(error(refusal)),
            other => panic!("{other}"),
        }),
        other => panic!("{other}"),
    }
}

#[test]
fn says_what_became_of_a_message_a_resume_and_a_wait() {
    for case in cases("resume-replies") {
        let end = resume_end(&case.argument(0));
        case.assert_returns(&resume_task_reply(Number::new(7.0), &end));
    }
    for case in cases("held-replies") {
        case.assert_returns(&held_message_reply(case.argument(0)));
    }
    for case in cases("turn-wait-texts") {
        let given: Value = case.argument(1);
        let result = TurnWaitResult {
            outcome: match given["outcome"].as_str().unwrap() {
                "idle" => TurnWaitOutcome::Idle,
                "permission" => TurnWaitOutcome::Permission,
                "exited" => TurnWaitOutcome::Exited,
                "not_running" => TurnWaitOutcome::NotRunning,
                _ => TurnWaitOutcome::Timeout,
            },
            state: state_of(&given["state"]),
            session_id: text(&given["sessionId"]),
            turn_ended_at: given["turnEndedAt"].as_f64(),
            turn_started: given["turnStarted"] == true,
            pending_sends: given["pendingSends"].as_u64().unwrap() as usize,
            waited_ms: given["waitedMs"].as_i64().unwrap(),
            is_aborted: given["aborted"] == true,
        };
        case.assert_returns(&describe_turn_wait(&case.argument::<String>(0), &result));
    }
}

/// The parts of the app the steering tools ask, as a recording describes them.
struct Parts {
    app: Value,
    log: Log,
}

impl MessagePaste for Parts {
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        _: Option<Duration>,
        entered: Box<dyn FnOnce() + Send>,
    ) -> BoxFuture<'static, Result<(), ToolError>> {
        self.log.push(json!({ "paste": session_id, "text": text }));
        let pasted = match self.app["pasteFails"].as_str() {
            Some(error) => Err(ToolError::new(error)),
            None => {
                entered();
                Ok(())
            }
        };
        async { pasted }.boxed()
    }
}

impl HeldMessages for Parts {
    fn hold(
        &self,
        message: HoldTaskMessage,
        admit: &dyn Fn() -> Option<String>,
    ) -> Result<HoldOutcome, ToolError> {
        let HeldMessageCaller {
            caller_session_id,
            caller_task_id,
            caller_project_id,
        } = message.caller;
        self.log.push(json!({ "hold": {
            "projectId": message.project_id, "taskId": message.task_id, "message": message.message,
            "callerSessionId": caller_session_id, "callerTaskId": caller_task_id,
            "callerProjectId": caller_project_id,
        } }));
        let hold = &self.app["hold"];
        if let Some(error) = hold["throws"].as_str() {
            return Err(ToolError::new(error));
        }
        Ok(match text(&hold["refused"]).or_else(admit) {
            Some(error) => HoldOutcome::Refused { error },
            None => HoldOutcome::Held {
                display_id: Number::new(7.0),
                row_id: "held-1".to_owned(),
            },
        })
    }
}

impl TaskResumes for Parts {
    fn resume(
        &self,
        request: ResumeRequest,
    ) -> BoxFuture<'static, Result<ResumeOutcome, ToolError>> {
        self.log.push(json!({
            "resume": {
                "projectId": request.project_id, "taskId": request.task_id,
                "callerSessionId": request.caller_session_id,
            },
            "hasMessage": request.hold_message.is_some(),
        }));
        let resume = self.app["resume"].clone();
        async move {
            if let Some(error) = resume["throws"].as_str() {
                return Err(ToolError::new(error));
            }
            let display_id = Number::new(7.0);
            let hold = request.hold_message.filter(|_| resume["holds"] == true);
            if let Some(HoldOutcome::Refused { error }) = hold.map(|hold| hold()).transpose()? {
                let end = ResumeEnd::Refused(ResumeRefusal::Hold(error));
                return Ok(ResumeOutcome::Ended { display_id, end });
            }
            Ok(match resume["sessionId"].as_str() {
                Some(session_id) => ResumeOutcome::Live {
                    session_id: session_id.to_owned(),
                },
                None => ResumeOutcome::Ended {
                    display_id,
                    end: resume_end(&resume),
                },
            })
        }
        .boxed()
    }
}

impl Parts {
    /// Whether the app's Design agent is the one of this task.
    fn is_of(&self, task_id: &str) -> bool {
        task_id == self.app["design"]["of"].as_str().unwrap_or(TASK)
    }
}

impl DesignAgent for Parts {
    fn is_set(&self, project_id: &str) -> Result<bool, ToolError> {
        Ok(project_id == OWN && self.app["design"]["unset"] != true)
    }

    fn refusal(&self, project_id: &str, task_id: &str) -> Result<Option<String>, ToolError> {
        if project_id != OWN || !self.is_of(task_id) {
            return Ok(Some("It is not of that task.".to_owned()));
        }
        Ok(text(&self.app["design"]["refusal"]))
    }

    fn is_up(&self, task_id: &str) -> bool {
        self.is_of(task_id) && self.app["design"]["up"] == true
    }

    fn live_session(&self, task_id: &str) -> Option<String> {
        text(&self.app["design"]["live"]).filter(|_| self.is_of(task_id))
    }

    fn arriving(&self, project_id: &str, task_id: &str) -> bool {
        project_id == OWN && self.is_of(task_id) && self.app["design"]["arriving"] == true
    }

    fn deliver(
        &self,
        send: DesignSend,
        paste: PasteDesign,
    ) -> BoxFuture<'static, Result<SendOutcome, ToolError>> {
        self.log.push(json!({ "design": {
            "projectId": send.project_id, "taskId": send.task_id, "message": send.message,
        } }));
        let (design, log) = (self.app["design"].clone(), self.log.clone());
        async move {
            if let Some(refusal) = text(&design["refuses"]) {
                return Err(ToolError::refused(refusal));
            }
            if let Some(error) = design["throws"].as_str() {
                return Err(ToolError::new(error));
            }
            let pasting = paste(DesignPaste {
                session_id: text(&design["live"]).unwrap_or_else(|| "design-1".to_owned()),
                text: format!("[job] {}", send.message),
                landed: Arc::new(move || log.push(json!("landed"))),
            });
            Ok(pasting.await)
        }
        .boxed()
    }
}

/// The tools of a caller in the app a recording describes.
pub fn steering_tools_of(
    app: &Value,
    log: &Log,
    design_role: DesignRole,
    caller: Option<String>,
) -> (SteeringTools, Arc<dyn Clock>) {
    let parts = Arc::new(Parts {
        app: app.clone(),
        log: log.clone(),
    });
    let clock = Arc::new(Hands(AtomicI64::new(NOW)));
    let sessions = Sessions::new(&app["sessions"], &app["live"]);
    let sends = SessionSends::new(
        Arc::<Sessions>::clone(&sessions),
        Arc::<Parts>::clone(&parts),
        Arc::<Hands>::clone(&clock),
        Handle::current(),
        SendLimits::default(),
    );
    let is_starting = app.get("resume").is_some_and(Value::is_null);
    let tools = SteeringTools {
        sends,
        sessions,
        held: Arc::<Parts>::clone(&parts),
        resumes: (!is_starting).then(|| -> Arc<dyn TaskResumes> { Arc::<Parts>::clone(&parts) }),
        design_agent: app["design"]
            .is_object()
            .then_some(parts as Arc<dyn DesignAgent>),
        design_role,
        caller_session_id: caller,
    };
    (tools, clock)
}

fn give(agent: &Agent, world: &World, tools: SteeringTools, clock: Arc<dyn Clock>) {
    let (resolver, reports) = (Arc::clone(&world.resolver), Arc::clone(&world.reports));
    agent.give(move || {
        let mut toolbox = Toolbox::new("", Arc::clone(&reports), ToolCaller::External);
        steering_tools::register(&mut toolbox, &resolver, &tools);
        turn_wait_tools::register(&mut toolbox, &resolver, &tools, &clock);
        toolbox.finish().unwrap()
    });
}

/// The last three sent messages the board has, or `None` when the case took its table away.
fn sent_messages(world: &World) -> Option<Vec<Value>> {
    let mut rows = None;
    let read = |connection: &rusqlite::Connection| -> rusqlite::Result<Vec<Value>> {
        let mut statement = connection.prepare(
            "SELECT session_id, task_id, agent, caller_session_id, caller_task_id, caller_project_id, message, status, error FROM session_messages_sent ORDER BY rowid",
        )?;
        let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let rows = statement.query_map([], |row| {
            let cells = names.iter().enumerate().map(|(index, name)| {
                let cell: Option<String> = row.get(index)?;
                Ok((name.clone(), json!(cell)))
            });
            cells
                .collect::<rusqlite::Result<Map<String, Value>>>()
                .map(Value::Object)
        })?;
        rows.collect()
    };
    let app: &dyn kangentic_agent_mcp_http::request::project_resolver::ToolApp = &world.app;
    app.with_project_database(OWN, &mut |connection| rows = read(connection).ok())
        .unwrap();
    rows.map(|mut rows| rows.split_off(rows.len().saturating_sub(3)))
}

#[tokio::test]
async fn steers_other_agents_as_the_original_does() {
    let agent = Agent::start().await;
    for case in cases("steering-calls") {
        let (call, app): (Value, Value) = (case.argument(0), case.argument(1));
        let world = World::new(case.argument(2));
        let log = world.log.clone();
        let (tools, clock) = steering_tools_of(&app, &log, DesignRole::Unset, text(&call["from"]));
        give(&agent, &world, tools, clock);
        if let Some(before) = call.get("before") {
            agent.call("kangentic_send_session_message", before).await;
        }
        let mut result = Value::Null;
        for _ in 0..call["times"].as_u64().unwrap_or(1) {
            log.take();
            result = agent
                .call(call["tool"].as_str().unwrap(), &call["args"])
                .await;
            settle().await;
        }
        case.assert_returns(
            &json!({ "result": result, "log": log.take(), "rows": sent_messages(&world) }),
        );
    }
}

#[tokio::test]
async fn lists_the_steering_tools_for_each_caller() {
    let agent = Agent::start().await;
    for case in cases("steering-lists") {
        let world = World::new(json!({}));
        let role = case
            .argument::<Option<DesignRole>>(0)
            .unwrap_or(DesignRole::Unset);
        let (tools, clock) = steering_tools_of(&json!({}), &world.log, role, None);
        give(&agent, &world, tools, clock);
        case.assert_returns(&agent.list().await);
    }
}

/// The original reads the state and queues in one step. Here the turn may end in between.
#[tokio::test]
async fn a_turn_that_ends_while_its_message_is_queued_still_gets_it() {
    let known = json!({ "a": { "state": "thinking", "then": "idle" } });
    let step = Arc::new(AtomicUsize::new(0));
    let pastes = Arc::new(Pastes {
        step,
        log: Log::default(),
        is_open: false,
        unfinished: Mutex::default(),
    });
    let sends = SessionSends::new(
        Sessions::new(&known, &Value::Null),
        Arc::<Pastes>::clone(&pastes),
        Arc::new(Hands(AtomicI64::new(NOW))),
        Handle::current(),
        SendLimits::default(),
    );
    let sent = sends.send(SendRequest {
        target_session_id: "a".to_owned(),
        message: "Hello".to_owned(),
        caller_session_id: None,
        deliver_when: DeliverWhen::Idle,
        record: Arc::new(|_| Ok(())),
    });
    assert_eq!(outcome_json(&sent.await)["status"], "queued");
    settle().await;
    assert_eq!(pastes.log.take().len(), 1);
    assert_eq!(sends.pending_for("a"), 0);
}

/// The original looks at the session and sends in one step. Here an agent that was hidden can be taken over between two
/// looks. The message goes to it or waits for it, and never both.
#[tokio::test]
async fn a_message_sent_while_a_hidden_agent_is_taken_over_arrives_once() {
    let agent = Agent::start().await;
    let calls = cases("steering-calls");
    let (mut pasted, mut held) = (0, 0);
    for target in [json!({ "taskId": "2" }), json!({ "sessionId": "mate" })] {
        for looks in 0..5 {
            let world = World::new(calls[0].argument(2));
            let mut app: Value = calls[0].argument(1);
            app["sessions"]["mate"]["opensAfter"] = json!(looks);
            let caller = Some("own".to_owned());
            let (tools, clock) = steering_tools_of(&app, &world.log, DesignRole::Unset, caller);
            give(&agent, &world, tools, clock);
            world.log.take();
            let mut message = target.clone();
            message["message"] = json!("Go.");
            let answer = agent.call("kangentic_send_session_message", &message).await;
            assert_eq!(answer.get("isError"), None, "{looks} {answer}");
            settle().await;
            let log = world.log.take();
            let count = |kind: &str| log.iter().filter(|entry| entry.get(kind).is_some()).count();
            let arrived = (count("paste"), count("hold"));
            assert!(
                matches!(arrived, (1, 0) | (0, 1)),
                "{target} {looks} {log:?}"
            );
            pasted += arrived.0;
            held += arrived.1;
        }
    }
    assert!(pasted > 0 && held > 0, "{pasted} {held}");
}

/// The app may keep its sessions in a `LocalSet`, where tokio lets nobody say that a step blocks.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn writes_down_a_message_that_waited_when_its_session_ends_anywhere() {
    let agent = Agent::start().await;
    let world = World::new(cases("steering-calls")[0].argument(2));
    let app = json!({
        "sessions": { "own": { "task": TASK, "project": OWN }, "mate": { "project": OWN, "state": "thinking" } },
        "live": {},
    });
    let (tools, clock) =
        steering_tools_of(&app, &world.log, DesignRole::Unset, Some("own".to_owned()));
    let sends = Arc::clone(&tools.sends);
    give(&agent, &world, tools, clock);
    let message = json!({ "sessionId": "mate", "message": "Go.", "deliverWhen": "idle" });
    let answer = agent.call("kangentic_send_session_message", &message).await;
    assert_eq!(answer.get("isError"), None, "{answer}");
    let exit = async { sends.on_exit("mate") };
    tokio::task::LocalSet::new().run_until(exit).await;
    let sent = sent_messages(&world).unwrap();
    assert_eq!(sent.last().unwrap()["status"], "failed", "{sent:?}");
}

/// Tells of each time it is read. A wait reads it as it begins and as it ends.
struct Told(tokio::sync::mpsc::UnboundedSender<()>);

impl Clock for Told {
    fn now_ms(&self) -> i64 {
        let _ = self.0.send(());
        NOW
    }
}

#[tokio::test]
async fn a_wait_ends_when_its_client_takes_it_back() {
    let agent = Agent::start().await;
    let world = World::new(cases("steering-calls")[0].argument(2));
    let app = json!({
        "sessions": {
            "own": { "task": TASK, "project": OWN },
            "mate": { "project": OWN, "state": "thinking" },
        },
        "live": { "22222222-0000-4000-8000-000000000002": "mate" },
    });
    let (tools, _) = steering_tools_of(&app, &world.log, DesignRole::Unset, Some("own".to_owned()));
    let (told, mut reads) = tokio::sync::mpsc::unbounded_channel();
    give(&agent, &world, tools, Arc::new(Told(told)));
    let wait = json!({ "taskId": "2", "since": NOW });
    let _connection = agent
        .call_and_take_back("kangentic_wait_for_turn", &wait)
        .await;
    reads.recv().await.unwrap();
    // The wait would go on for 45 seconds, because the agent is busy.
    let ended = tokio::time::timeout(Duration::from_secs(20), reads.recv()).await;
    assert_eq!(ended, Ok(Some(())));
}

/// Far more changes of other sessions than the channel holds must not leave the waiter deaf to its own.
/// It would then answer only at its next look a second later.
#[tokio::test(start_paused = true)]
async fn still_hears_of_its_own_session_after_it_fell_behind() {
    let waited = waits(&json!({
        "since": 0, "timeoutMs": 9000,
        "sessions": { "s": { "state": "thinking", "changes": [] } },
        "changes": [
            [600, {}, "activity", "other", 40],
            [700, { "sessions": { "s": { "state": "idle", "changes": [[700, "thinking", "idle"]] } } }, "activity"],
        ],
    }))
    .await;
    assert_eq!(waited["result"]["outcome"], json!("idle"), "{waited}");
    assert_eq!(waited["result"]["waitedMs"], json!(700), "{waited}");
}
