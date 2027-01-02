//! The original's activity engine, played back from what `engine-trace.ts` of
//! `activity-tracking` wrote down.
//!
//! It answers each call, calls its owner back and sets its timers as the original did. A call that comes in
//! another order, or with other arguments, fails the test.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{
    ActivityEngine, ActivityEngineHost, BackgroundShellServiceOutcome, EndedTurn, EngineState,
    ShellEndSource, TimerId, Timers, TurnEngine,
};
use kangentic_shared_types::{ActivityReason, ActivityStatsSnapshot, Number, SessionEvent};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

type States = IndexMap<String, Map<String, Value>>;

pub struct ReplayedEngine {
    this: Weak<Self>,
    timers: Rc<Timers>,
    host: Rc<dyn ActivityEngineHost>,
    entries: RefCell<VecDeque<Vec<Value>>>,
    played: RefCell<usize>,
    states: RefCell<States>,
    /// The states as the original had them at the last entry.
    original: RefCell<States>,
    armed: RefCell<HashMap<String, TimerId>>,
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{value}: {error}"))
}

/// The state as the original writes it.
fn state_of(fields: &Map<String, Value>) -> EngineState {
    EngineState {
        activity: read(&fields["activity"]),
        turn_active: read(&fields["turnActive"]),
        pending_tool_count: read(&fields["pendingToolCount"]),
        subagent_depth: read(&fields["subagentDepth"]),
        background_shell_ids: read(&fields["backgroundShellIds"]),
        exempt_background_shell_ids: read(&fields["exemptBackgroundShellIds"]),
        anonymous_background_shell_count: read(&fields["anonymousBackgroundShellCount"]),
        pending_tool_ids: read(&fields["pendingToolIds"]),
        permission_pending: read(&fields["permissionPending"]),
        permission_awaited_tool_id: read(&fields["permissionAwaitedToolId"]),
        needs_user_since: read(&fields["needsUserSince"]),
        idle_timestamp: read(&fields["idleTimestamp"]),
        idle_hint_pending: read(&fields["idleHintPending"]),
        idle_authoritative: read(&fields["idleAuthoritative"]),
        work_serial: read(&fields["workSerial"]),
    }
}

impl ReplayedEngine {
    pub fn new(
        trace: Vec<Vec<Value>>,
        timers: Rc<Timers>,
        host: Rc<dyn ActivityEngineHost>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            host,
            entries: RefCell::new(trace.into()),
            played: RefCell::default(),
            states: RefCell::default(),
            original: RefCell::default(),
            armed: RefCell::default(),
        })
    }

    pub fn assert_all_played(&self) {
        let next = self.entries.borrow().front().cloned();
        assert_eq!(next, None, "the original's engine was called once more");
    }

    fn next(&self) -> Vec<Value> {
        *self.played.borrow_mut() += 1;
        let next = self.entries.borrow_mut().pop_front();
        next.expect("the original's engine was called no more")
    }

    /// Takes the next entry, which has to start like this.
    fn expect(&self, start: &[Value]) -> Vec<Value> {
        let entry = self.with_random_ids(self.next(), start);
        let same = entry.len() > start.len() && entry[..start.len()] == *start;
        assert!(
            same,
            "engine entry {}: the port has {}, the original {}",
            self.played.borrow(),
            Value::from(start),
            Value::from(entry)
        );
        entry
    }

    /// The recording numbers the random ids, and the port has made one of its own now: from here on it takes that.
    fn with_random_ids(&self, entry: Vec<Value>, start: &[Value]) -> Vec<Value> {
        let id_in =
            |value: Option<&Value>| value.and_then(|value| value[0].as_str()).map(str::to_owned);
        let (Some(numbered), Some(id)) = (id_in(entry.get(2)), id_in(start.get(2))) else {
            return entry;
        };
        if !numbered.starts_with("random-") || id.starts_with("random-") {
            return entry;
        }
        let with_id = |entry: &Vec<Value>| -> Vec<Value> {
            let text = json!(entry).to_string();
            serde_json::from_str(&text.replace(&numbered, &id)).unwrap()
        };
        let mut entries = self.entries.borrow_mut();
        *entries = entries.iter().map(with_id).collect();
        with_id(&entry)
    }

    /// What the engine itself changed, in both.
    fn apply(&self, changes: &Value) {
        Self::change(&mut self.states.borrow_mut(), changes);
        Self::change(&mut self.original.borrow_mut(), changes);
    }

    fn change(states: &mut States, changes: &Value) {
        for (session_id, fields) in changes.as_object().into_iter().flatten() {
            match fields {
                Value::Object(fields) => {
                    let state = states.entry(session_id.clone()).or_default();
                    state.extend(fields.clone());
                }
                _ => {
                    states.shift_remove(session_id);
                }
            }
        }
    }

    /// What the original's owner wrote into a state itself, which the port has done by now, and nothing else.
    fn assert_applied(&self, changes: &Value) {
        Self::change(&mut self.original.borrow_mut(), changes);
        assert_eq!(*self.states.borrow(), *self.original.borrow());
    }

    fn call(&self, name: &str, arguments: Value) -> Value {
        let entry = self.expect(&[json!("call"), json!(name), arguments]);
        self.assert_applied(&entry[3]);
        self.play()
    }

    fn tick(&self, session_id: &str) {
        self.armed.borrow_mut().remove(session_id);
        let entry = self.expect(&[json!("tick"), json!(session_id)]);
        self.assert_applied(&entry[2]);
        self.play();
    }

    /// Plays what the engine did until it returned, and gives back its answer.
    fn play(&self) -> Value {
        loop {
            let entry = self.next();
            match entry[0].as_str().unwrap() {
                "return" => {
                    self.apply(&entry[2]);
                    return entry[1].clone();
                }
                "arm" => self.arm(&read::<String>(&entry[1]), read(&entry[2])),
                "clear" => {
                    if let Some(timer) = self.armed.borrow_mut().remove(entry[1].as_str().unwrap())
                    {
                        self.timers.clear(timer);
                    }
                }
                "callback" => {
                    self.apply(&entry[3]);
                    let answer = self.call_back(entry[1].as_str().unwrap(), &entry[2]);
                    let done = self.expect(&[json!("done"), answer]);
                    self.assert_applied(&done[2]);
                }
                other => panic!("the original's engine was not called: {other} {entry:?}"),
            }
        }
    }

    fn arm(&self, session_id: &str, delay_ms: f64) {
        let (this, id) = (self.this.clone(), session_id.to_owned());
        let delay = Duration::from_secs_f64((delay_ms / 1000.0).max(0.0));
        let timer = self.timers.after(delay, move || {
            if let Some(engine) = this.upgrade() {
                engine.tick(&id);
            }
        });
        let before = self.armed.borrow_mut().insert(session_id.to_owned(), timer);
        assert_eq!(before, None, "{session_id} has a timer");
    }

    fn call_back(&self, name: &str, values: &Value) -> Value {
        let session_id: String = read(&values[0]);
        let ended = || EndedTurn {
            started_at: read(&values[1]),
            work_serial: read(&values[2]),
        };
        match name {
            "onActivityChange" => {
                self.host
                    .on_activity_change(&session_id, read(&values[1]), &read(&values[2]));
            }
            "onReasonChange" => {
                self.host
                    .on_reason_change(&session_id, read(&values[1]), &read(&values[2]));
            }
            "onSyntheticEvent" => self.host.on_synthetic_event(&session_id, &read(&values[1])),
            "onTurnEnded" => self
                .host
                .on_turn_ended(&session_id, ended(), read(&values[3])),
            "onTurnEndedHeld" => self.host.on_turn_ended_held(&session_id, ended()),
            "onTurnStarted" => {
                self.host
                    .on_turn_started(&session_id, read(&values[1]), read(&values[2]));
            }
            "isHeld" => return json!(self.host.is_held(&session_id)),
            other => panic!("{other}"),
        }
        Value::Null
    }
}

impl TurnEngine for ReplayedEngine {
    fn state(&self, session_id: &str) -> Option<EngineState> {
        let states = self.states.borrow();
        states.get(session_id).map(state_of)
    }

    fn process_event(&self, session_id: &str, event: &SessionEvent) {
        self.call("processEvent", json!([session_id, event]));
    }

    fn discard_interrupted_turn_work(&self, session_id: &str) {
        self.call("discardInterruptedTurnWork", json!([session_id]));
    }
}

impl ActivityEngine for ReplayedEngine {
    fn session_ids(&self) -> Vec<String> {
        self.states.borrow().keys().cloned().collect()
    }

    fn state_or_new(&self, session_id: &str) -> EngineState {
        self.call("getOrCreateState", json!([session_id]));
        self.state(session_id).unwrap()
    }

    fn init_session(&self, session_id: &str, initial_turn_active: bool) {
        self.call("initSession", json!([session_id, initial_turn_active]));
    }

    fn carried_state(&self, _: &str) -> Option<Value> {
        panic!("the original hands no session over")
    }

    fn take_over_session(&self, _: &str, _: &Value) -> bool {
        panic!("the original takes no session over")
    }

    fn delete_session(&self, session_id: &str) {
        self.call("deleteSession", json!([session_id]));
    }

    fn dispose(&self) {
        self.call("dispose", json!([]));
    }

    fn is_internal_agent_event(&self, session_id: &str, event: &SessionEvent) -> bool {
        read(&self.call("isInternalAgentEvent", json!([session_id, event])))
    }

    fn force_thinking(&self, session_id: &str, forced_by_heartbeat: bool) {
        self.call("forceThinking", json!([session_id, forced_by_heartbeat]));
    }

    fn force_idle(&self, session_id: &str, keep_background_shells: bool) {
        self.call("forceIdle", json!([session_id, keep_background_shells]));
    }

    fn mark_thinking_signal(&self, session_id: &str) {
        self.call("markThinkingSignal", json!([session_id]));
    }

    fn mark_idle_authoritative(&self, session_id: &str) {
        self.call("markIdleAuthoritative", json!([session_id]));
    }

    fn restart_idle_clock(&self, session_id: &str) -> bool {
        read(&self.call("restartIdleClock", json!([session_id])))
    }

    fn set_idle_timestamp(&self, session_id: &str, at_ms: f64) {
        let mut states = self.states.borrow_mut();
        let state = states.get_mut(session_id).unwrap();
        state.insert("idleTimestamp".to_owned(), json!(Number::new(at_ms)));
    }

    fn mark_background_shell_ended(
        &self,
        session_id: &str,
        shell_id: Option<&str>,
        source: Option<ShellEndSource>,
    ) {
        self.call(
            "markBackgroundShellEnded",
            json!([session_id, shell_id, source]),
        );
    }

    fn mark_background_shells_alive(&self, session_id: &str) {
        self.call("markBackgroundShellsAlive", json!([session_id]));
    }

    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        read(&self.call(
            "markBackgroundShellsAsServices",
            json!([session_id, shell_ids]),
        ))
    }

    fn mark_permission_rejected(&self, session_id: &str, tool_id: &str) {
        self.call("markPermissionRejected", json!([session_id, tool_id]));
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        read(&self.call("isTurnHeldByBackgroundWork", json!([session_id])))
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        read(&self.call("getActivityReason", json!([session_id])))
    }

    fn stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot> {
        read(&self.call("getStatsSnapshot", json!([session_id])))
    }

    fn mark_pty_output(&self, session_id: &str) {
        self.call("markPtyOutput", json!([session_id]));
    }

    fn mark_pty_chunk(&self, session_id: &str) {
        self.call("markPtyChunk", json!([session_id]));
    }
}
