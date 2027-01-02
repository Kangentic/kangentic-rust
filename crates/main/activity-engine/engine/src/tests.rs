//! Tells the recorded stories (`fixtures/record/activity-engine.ts`) to the port, and compares each step.

use std::cell::OnceCell;

use kangentic_activity_tracking::Clock;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::state::SubagentLifecycle;
use super::*;

/// One call of a story: its name, then its arguments.
type Step = Vec<Value>;

fn read<T: DeserializeOwned>(value: Option<&Value>) -> T {
    let value = value.cloned().unwrap_or_default();
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{value}: {error}"))
}

fn json(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[derive(Default)]
struct HandClock {
    elapsed: Cell<Duration>,
    /// How far the time of day is ahead of the timers, once somebody set it.
    ahead_ms: Cell<f64>,
}

impl Clock for HandClock {
    fn now_ms(&self) -> f64 {
        let elapsed = f64::from(u32::try_from(self.elapsed.get().as_millis()).unwrap());
        elapsed + self.ahead_ms.get()
    }

    fn elapsed(&self) -> Duration {
        self.elapsed.get()
    }
}

/// The owner of the engine, which writes down each callback and can call the engine in the middle of one.
struct Teller {
    clock: Rc<HandClock>,
    timers: Rc<Timers>,
    engine: OnceCell<Weak<Engine>>,
    calls: RefCell<Vec<Value>>,
    held: RefCell<Vec<String>>,
    during: RefCell<Option<(String, Vec<Step>)>>,
}

impl Teller {
    fn with_engine(options: EngineOptions) -> (Rc<Self>, Rc<Engine>) {
        let clock = Rc::new(HandClock::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        let teller = Rc::new(Self {
            clock,
            timers: timers.clone(),
            engine: OnceCell::new(),
            calls: RefCell::default(),
            held: RefCell::default(),
            during: RefCell::default(),
        });
        let engine = Engine::new(teller.clone(), timers, options);
        teller.engine.set(Rc::downgrade(&engine)).unwrap();
        (teller, engine)
    }

    fn called(&self, call: &str, values: impl IntoIterator<Item = Value>) {
        let entry: Vec<Value> = [json!(call)].into_iter().chain(values).collect();
        self.calls.borrow_mut().push(Value::from(entry));
        let inside = self
            .during
            .borrow_mut()
            .take_if(|(awaited, _)| awaited == call)
            .map(|(_, steps)| steps);
        for step in inside.into_iter().flatten() {
            let answer = self.perform(&step);
            self.calls.borrow_mut().push(json!(["answer", answer]));
        }
    }

    fn advance(&self, milliseconds: u64) {
        let end = self.clock.elapsed.get() + Duration::from_millis(milliseconds);
        while let Some(next) = self.timers.next_deadline().filter(|next| *next <= end) {
            self.clock.elapsed.set(next.max(self.clock.elapsed.get()));
            self.timers.run_due();
        }
        self.clock.elapsed.set(end);
    }

    fn perform(&self, step: &Step) -> Value {
        let engine = self.engine.get().unwrap().upgrade().unwrap();
        let method: String = read(step.first());
        let session_id = || read::<String>(step.get(1));
        let second = step.get(2);
        match method.as_str() {
            "advance" => self.advance(read(step.get(1))),
            "jump" => {
                let by: f64 = read(step.get(1));
                self.clock.ahead_ms.set(self.clock.ahead_ms.get() + by);
            }
            "held" => *self.held.borrow_mut() = read(step.get(1)),
            "subagents" => {
                for index in 0..read::<u32>(step.get(1)) {
                    let event = json!({
                        "ts": 0, "type": "subagent_start", "detail": "Explore", "subagentId": format!("s{index}"),
                    });
                    engine.process_event("one", &read(Some(&event)));
                }
                return json!(self.calls.take().len());
            }
            "during" => *self.during.borrow_mut() = Some((read(step.get(1)), read(second))),
            "processEvent" => engine.process_event(&session_id(), &read(second)),
            "initSession" => engine.init_session(&session_id(), read(second)),
            "deleteSession" => engine.delete_session(&session_id()),
            "dispose" => engine.dispose(),
            "forceThinking" => {
                engine.force_thinking(
                    &session_id(),
                    read::<Option<bool>>(second).unwrap_or_default(),
                );
            }
            "forceIdle" => {
                let keep = second.and_then(|options| options["keepBackgroundShells"].as_bool());
                engine.force_idle(&session_id(), keep.unwrap_or_default());
            }
            "discardInterruptedTurnWork" => engine.discard_interrupted_turn_work(&session_id()),
            "markThinkingSignal" => engine.mark_thinking_signal(&session_id()),
            "markIdleAuthoritative" => engine.mark_idle_authoritative(&session_id()),
            "markBackgroundShellsAlive" => engine.mark_background_shells_alive(&session_id()),
            "markPtyOutput" => engine.mark_pty_output(&session_id()),
            "markPtyChunk" => engine.mark_pty_chunk(&session_id()),
            "markPermissionRejected" => {
                engine.mark_permission_rejected(&session_id(), &read::<String>(second));
            }
            "adoptAnonymousBackgroundShells" => {
                engine.adopt_anonymous_background_shells(&session_id(), read(second));
            }
            "setIdleTimestamp" => engine.set_idle_timestamp(&session_id(), read(second)),
            "markBackgroundShellEnded" => {
                let source = step.get(3).filter(|options| !options.is_null());
                engine.mark_background_shell_ended(
                    &session_id(),
                    read::<Option<String>>(second).as_deref(),
                    source.map(|options| read(options.get("source"))),
                );
            }
            "restartIdleClock" => return json(engine.restart_idle_clock(&session_id())),
            "isInternalAgentEvent" => {
                return json(engine.is_internal_agent_event(&session_id(), &read(second)));
            }
            "isTurnHeldByBackgroundWork" => {
                return json(engine.is_turn_held_by_background_work(&session_id()));
            }
            "markBackgroundShellsAsServices" => {
                let shell_ids: Vec<String> = read(second);
                return json(engine.mark_background_shells_as_services(&session_id(), &shell_ids));
            }
            "getActivityCache" => return json(engine.activities()),
            "getActivityReason" => return json(engine.activity_reason(&session_id())),
            "getStatsSnapshot" => return json(engine.stats_snapshot(&session_id())),
            "getState" => {
                let session = engine.session(&session_id());
                return json(session.map(|session| fields_of(&session.borrow())));
            }
            "getOrCreateState" => {
                engine.state_or_new(&session_id());
                let session = engine.session(&session_id()).unwrap();
                return json(fields_of(&session.borrow()));
            }
            other => panic!("no step is called {other}"),
        }
        Value::Null
    }
}

impl ActivityEngineHost for Teller {
    fn on_activity_change(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: &ActivityReason,
    ) {
        self.called(
            "activity",
            [json!(session_id), json(activity), json(reason)],
        );
    }

    fn on_reason_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        self.called("reason", [json!(session_id), json(activity), json(reason)]);
    }

    fn on_synthetic_event(&self, session_id: &str, event: &SessionEvent) {
        self.called("synthetic", [json!(session_id), json(event)]);
    }

    fn on_turn_ended(&self, session_id: &str, turn: EndedTurn, held_reported: bool) {
        let EndedTurn {
            started_at,
            work_serial,
        } = turn;
        self.called(
            "ended",
            [
                json!(session_id),
                json(started_at),
                json!(work_serial),
                json!(held_reported),
            ],
        );
    }

    fn on_turn_ended_held(&self, session_id: &str, turn: EndedTurn) {
        self.called(
            "endedHeld",
            [
                json!(session_id),
                json(turn.started_at),
                json!(turn.work_serial),
            ],
        );
    }

    fn on_turn_started(&self, session_id: &str, started_at: Number, cause: TurnStartCause) {
        self.called(
            "started",
            [json!(session_id), json(started_at), json(cause)],
        );
    }

    fn is_held(&self, session_id: &str) -> bool {
        self.called("isHeld", [json!(session_id)]);
        self.held.borrow().iter().any(|held| held == session_id)
    }
}

/// A state as the original has it, without its transitions.
fn fields_of(state: &SessionState) -> Map<String, Value> {
    let moment = |moment: Option<f64>| json(moment.map(Number::new));
    let lifecycles: Vec<Value> = state
        .subagent_lifecycles
        .iter()
        .map(|(id, lifecycle)| {
            let is_live = *lifecycle == SubagentLifecycle::Live;
            json!([id, if is_live { "live" } else { "stopped" }])
        })
        .collect();
    let tools: Vec<Value> = state
        .pending_tools
        .iter()
        .map(|tool| json!([tool.id, tool.name, tool.launches_subagent]))
        .collect();
    let turn_end = state.turn_end_source.map(|source| match source {
        TurnEndSource::Stop => "stop",
        TurnEndSource::IdleHint => "idle-hint",
    });
    let fields = [
        ("activity", json(state.activity)),
        ("turnActive", json(state.turn_active)),
        ("pendingToolCount", json(state.pending_tool_count)),
        ("subagentDepth", json(state.subagent_depth)),
        ("subagentLifecycleById", json(lifecycles)),
        ("startedSubagentIds", json(&state.started_subagents)),
        ("activeBackgroundShellIds", json(&state.shells)),
        (
            "anonymousBackgroundShellCount",
            json(state.anonymous_shell_count),
        ),
        ("exemptBackgroundShellIds", json(&state.exempt_shells)),
        (
            "pendingExemptShellToolIds",
            json(&state.exempt_shell_tool_ids),
        ),
        (
            "pendingServiceShellIds",
            json(&state.pending_service_shells),
        ),
        ("permissionPending", json(state.permission_pending)),
        (
            "permissionAwaitedToolId",
            json(&state.permission_awaited_tool_id),
        ),
        ("permissionWaitKind", json(&state.permission_wait_kind)),
        (
            "permissionSiblingToolIds",
            json(&state.permission_sibling_tool_ids),
        ),
        ("lastSignalAt", moment(state.last_signal_at)),
        ("lastPtyOutputAt", moment(state.last_pty_output_at)),
        ("currentTool", json(&state.current_tool)),
        ("pendingToolStack", json(tools)),
        ("idleTimestamp", moment(state.idle_timestamp)),
        ("needsUserSince", moment(state.needs_user_since)),
        ("idleAuthoritative", json(state.idle_authoritative)),
        ("turnEndSource", json(turn_end)),
        ("turnStartedAt", moment(state.turn_started_at)),
        ("workSerial", json(state.work_serial)),
        ("heldTurnEndSerial", json(state.held_turn_end_serial)),
        ("lastPushedReason", json(&state.last_pushed_reason)),
        (
            "turnForcedByHeartbeat",
            json(state.turn_forced_by_heartbeat),
        ),
        ("pendingIdleAt", moment(state.pending_idle_at)),
        ("bgShellHoldSince", moment(state.shell_hold_since)),
        ("idleHintPending", json(state.idle_hint_pending)),
        ("retryFailurePending", json(state.retry_failure_pending)),
        ("compensationCounters", json(&state.compensation)),
    ];
    fields
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// What the rest of the app reads of a session is what its state holds.
fn assert_view(view: &EngineState, fields: &Map<String, Value>) {
    let tool_ids = fields["pendingToolStack"].as_array().unwrap().iter();
    let tool_ids: Vec<&Value> = tool_ids
        .map(|tool| &tool[0])
        .filter(|id| !id.is_null())
        .collect();
    let shown = [
        ("activity", json(view.activity)),
        ("turnActive", json(view.turn_active)),
        ("pendingToolCount", json(view.pending_tool_count)),
        ("subagentDepth", json(view.subagent_depth)),
        ("activeBackgroundShellIds", json(&view.background_shell_ids)),
        (
            "exemptBackgroundShellIds",
            json(&view.exempt_background_shell_ids),
        ),
        (
            "anonymousBackgroundShellCount",
            json(view.anonymous_background_shell_count),
        ),
        ("permissionPending", json(view.permission_pending)),
        (
            "permissionAwaitedToolId",
            json(&view.permission_awaited_tool_id),
        ),
        ("needsUserSince", json(view.needs_user_since)),
        ("idleTimestamp", json(view.idle_timestamp)),
        ("idleHintPending", json(view.idle_hint_pending)),
        ("idleAuthoritative", json(view.idle_authoritative)),
        ("workSerial", json(view.work_serial)),
    ];
    for (name, value) in shown {
        assert_eq!(value, fields[name], "{name}");
    }
    assert_eq!(json(&view.pending_tool_ids), json(tool_ids));
}

fn options_of(recorded: &Value) -> EngineOptions {
    let mut options = EngineOptions::default();
    for (name, value) in recorded.as_object().unwrap() {
        let field = match name.as_str() {
            "bgShellEscapeHatchMs" => &mut options.bg_shell_escape_hatch_ms,
            "bgShellOnlyGraceMs" => &mut options.bg_shell_only_grace_ms,
            "staleThinkingTimeoutMs" => &mut options.stale_thinking_timeout_ms,
            "staleAfterIdleHintMs" => &mut options.stale_after_idle_hint_ms,
            "staleAfterHeartbeatForcedMs" => &mut options.stale_after_heartbeat_forced_ms,
            "idleStabilityWindowMs" => &mut options.idle_stability_window_ms,
            other => panic!("no option is called {other}"),
        };
        *field = value.as_f64().unwrap();
    }
    options
}

fn tell(options: &Value, steps: &[Step]) -> Value {
    let (teller, engine) = Teller::with_engine(options_of(options));
    let mut before = IndexMap::<String, Map<String, Value>>::new();
    let mut told = Vec::new();
    for step in steps {
        let answer = teller.perform(step);
        let after: IndexMap<String, Map<String, Value>> = engine
            .sessions
            .borrow()
            .iter()
            .map(|(id, session)| (id.clone(), fields_of(&session.borrow())))
            .collect();
        let mut changes = Map::new();
        for (id, fields) in &after {
            assert_view(&engine.state(id).unwrap(), fields);
            let old = before.get(id);
            let changed: Map<String, Value> = fields
                .iter()
                .filter(|(name, value)| old.and_then(|old| old.get(*name)) != Some(*value))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            if !changed.is_empty() {
                changes.insert(id.clone(), Value::Object(changed));
            }
        }
        let ids = engine.session_ids();
        let held: Vec<&String> = ids
            .iter()
            .filter(|id| engine.is_turn_held_by_background_work(id))
            .collect();
        let due = teller.timers.next_deadline().map(|due| due.as_millis());
        let calls = teller.calls.take();
        told.push(json!([
            answer,
            calls,
            changes,
            ids,
            held,
            due.map(|due| u64::try_from(due).unwrap())
        ]));
        before = after;
    }
    let stats: Vec<_> = engine
        .session_ids()
        .iter()
        .map(|id| engine.stats_snapshot(id))
        .collect();
    json!({ "told": told, "stats": stats })
}

fn assert_stories(fixture: &str) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&tell(
            &case.argument::<Value>(0),
            &case.argument::<Vec<Step>>(1),
        ));
    }
}

#[test]
fn does_what_the_original_does() {
    assert_stories("activity-engine");
    assert_stories("newer/activity-engine");
}

#[test]
fn does_the_same_when_a_callback_calls_it_again() {
    assert_stories("activity-engine-called-back");
}

#[test]
fn does_the_same_in_any_story() {
    assert_stories("activity-engine-any-story");
}

/// The recorder builds the original as a release, which counts none. The values are those of its source: pieces
/// of 100 ms, kept for two minutes.
#[test]
fn counts_terminal_output_only_in_a_development_build() {
    let options = EngineOptions {
        is_development: true,
        ..EngineOptions::default()
    };
    let (teller, engine) = Teller::with_engine(options);
    let chunks = || {
        let chunks = engine.stats_snapshot("one").unwrap().recent_pty_chunks;
        let read = |chunk: &kangentic_shared_types::ActivityStatsSnapshotRecentPtyChunk| {
            (chunk.ts_bucket.get(), chunk.count.get())
        };
        chunks.iter().map(read).collect::<Vec<_>>()
    };
    engine.init_session("one", false);
    engine.mark_pty_chunk("nobody");
    engine.mark_pty_chunk("one");
    teller.advance(99);
    engine.mark_pty_chunk("one");
    teller.advance(1);
    engine.mark_pty_chunk("one");
    assert_eq!(chunks(), [(0.0, 2.0), (100.0, 1.0)]);
    teller.advance(119_900);
    engine.mark_pty_chunk("one");
    assert_eq!(chunks(), [(0.0, 2.0), (100.0, 1.0), (120_000.0, 1.0)]);
    teller.advance(1);
    engine.mark_pty_chunk("one");
    assert_eq!(chunks(), [(100.0, 1.0), (120_000.0, 2.0)]);
}

fn event(engine: &Engine, event: Value) {
    engine.process_event("one", &read(Some(&event)));
}

/// An agent with a command that runs and a shell in the background, in the middle of its second turn.
fn at_work() -> (Rc<Teller>, Rc<Engine>) {
    let (teller, engine) = Teller::with_engine(EngineOptions::default());
    engine.init_session("one", false);
    teller.advance(1_000);
    event(&engine, json!({ "ts": 1, "type": "prompt" }));
    event(
        &engine,
        json!({ "ts": 2, "type": "background_shell_start", "detail": "shell-1" }),
    );
    event(
        &engine,
        json!({ "ts": 3, "type": "tool_start", "tool": "Bash", "toolId": "t-1" }),
    );
    teller.advance(1_000);
    (teller, engine)
}

/// The state goes to an engine in another program, whose timers begin anew.
fn taken_over(engine: &Engine) -> (Rc<Teller>, Rc<Engine>) {
    let text = engine.carried_state("one").unwrap().to_string();
    let (teller, next) = Teller::with_engine(EngineOptions::default());
    teller.clock.ahead_ms.set(60_000.0);
    assert!(next.take_over_session("one", &serde_json::from_str(&text).unwrap()));
    (teller, next)
}

#[test]
fn a_session_goes_on_in_another_engine_as_it_was() {
    let (_, engine) = at_work();
    let before = fields_of(&engine.session("one").unwrap().borrow());
    let (teller, next) = taken_over(&engine);
    let mut after = fields_of(&next.session("one").unwrap().borrow());
    for (name, value) in &before {
        // These say when somebody last heard of the agent.
        if !["lastSignalAt", "bgShellHoldSince", "lastPushedReason"].contains(&name.as_str()) {
            assert_eq!(after.shift_remove(name).as_ref(), Some(value), "{name}");
        }
    }
    let told = teller.calls.take();
    assert_eq!(told.len(), 1, "no turn begins again: {told:?}");
    assert_eq!(told[0][0], "activity");
    assert_eq!(told[0][2], "thinking");
}

#[test]
fn a_turn_that_was_taken_over_ends_once_and_knows_when_it_began() {
    let (_, engine) = at_work();
    let (teller, next) = taken_over(&engine);
    teller.calls.take();
    event(
        &next,
        json!({ "ts": 4, "type": "tool_end", "tool": "Bash", "toolId": "t-1" }),
    );
    event(
        &next,
        json!({ "ts": 5, "type": "background_shell_end", "detail": "shell-1" }),
    );
    event(&next, json!({ "ts": 6, "type": "idle" }));
    teller.advance(5_000);
    let told = teller.calls.take();
    let ended: Vec<_> = told.iter().filter(|call| call[0] == "ended").collect();
    assert_eq!(ended.len(), 1, "{told:?}");
    assert_eq!(ended[0][2], json!(1_000));
}

#[test]
fn a_stop_that_waited_to_be_told_is_told_by_the_next_engine() {
    let (_, engine) = at_work();
    event(
        &engine,
        json!({ "ts": 4, "type": "tool_end", "tool": "Bash", "toolId": "t-1" }),
    );
    event(
        &engine,
        json!({ "ts": 5, "type": "background_shell_end", "detail": "shell-1" }),
    );
    event(&engine, json!({ "ts": 6, "type": "idle" }));
    let (teller, _next) = taken_over(&engine);
    teller.advance(5_000);
    let told = teller.calls.take();
    assert_eq!(
        told.iter().filter(|call| call[0] == "ended").count(),
        1,
        "{told:?}"
    );
}

#[test]
fn a_state_that_cannot_be_read_changes_nothing() {
    let (teller, engine) = at_work();
    let before = engine.carried_state("one");
    teller.calls.take();
    assert!(!engine.take_over_session("one", &json!({ "activity": "asleep" })));
    assert_eq!(engine.carried_state("one"), before);
    assert_eq!(engine.carried_state("two"), None);
    assert!(teller.calls.take().is_empty());
    engine.dispose();
    assert!(!engine.take_over_session("one", &before.unwrap()));
}
