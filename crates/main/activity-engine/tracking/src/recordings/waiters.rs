//! The parts that wait on a timer and call back.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_types::{ActivityState, IdleReason, SessionEvent};
use serde_json::{Value, json};

use super::{Step, json as answer, load, steps};
use crate::timers::{Clock, ManualClock, Timers};
use crate::{
    EngineState, InterruptHost, PlanApprovalGate, PlanApprovalHost, PtyActivityHost,
    PtyActivityTracker, TurnEngine, UserInterruptCoordinator, UserInterruptReason,
};

/// The owner of the part under test: facts a script sets, and the calls the part made back.
struct Owner {
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    facts: RefCell<HashMap<String, Value>>,
    calls: RefCell<Vec<Value>>,
}

impl Owner {
    fn new() -> Rc<Self> {
        let (clock, timers) = ManualClock::with_timers();
        Rc::new(Self {
            clock,
            timers,
            facts: RefCell::default(),
            calls: RefCell::default(),
        })
    }

    fn fact(&self, name: &str) -> Value {
        self.facts.borrow().get(name).cloned().unwrap_or_default()
    }

    /// Notes a call with the time it came at.
    fn call(&self, mut call: Value) {
        call.as_array_mut()
            .unwrap()
            .push(json!(self.clock.now_ms()));
        self.calls.borrow_mut().push(call);
    }
}

impl PtyActivityHost for Owner {
    fn output_shows_thinking(&self, session_id: &str) {
        self.call(json!(["thinking", session_id]));
    }

    fn output_shows_idle(&self, session_id: &str, reason: IdleReason) {
        self.call(json!(["idle", session_id, reason]));
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        serde_json::from_value(self.fact(&format!("activity:{session_id}"))).unwrap()
    }

    fn is_session_running(&self, session_id: &str) -> bool {
        self.fact(&format!("stopped:{session_id}")) != json!(true)
    }
}

impl PlanApprovalHost for Owner {
    fn approves_plans(&self, _session_id: &str) -> bool {
        self.fact("approves") == json!(true)
    }

    fn may_approve_tool(&self, _session_id: &str, tool: &str) -> bool {
        tool.starts_with("mcp__")
    }

    fn release(&self, session_id: &str, event: SessionEvent) {
        self.call(json!(["release", session_id, event]));
    }
}

impl InterruptHost for Owner {
    fn push_event(&self, session_id: &str, event: &SessionEvent) {
        self.call(json!(["push", session_id, event]));
    }
}

impl TurnEngine for Owner {
    fn state(&self, session_id: &str) -> Option<EngineState> {
        let state = self.fact(session_id);
        let count = |name: &str| u32::try_from(state[name].as_u64().unwrap()).unwrap();
        (!state.is_null()).then(|| EngineState {
            activity: serde_json::from_value(state["activity"].clone()).unwrap(),
            turn_active: state["turnActive"] == json!(true),
            pending_tool_count: count("pendingToolCount"),
            subagent_depth: count("subagentDepth"),
            ..EngineState::default()
        })
    }

    fn process_event(&self, session_id: &str, event: &SessionEvent) {
        self.call(json!(["process", session_id, event]));
    }

    fn discard_interrupted_turn_work(&self, session_id: &str) {
        self.call(json!(["discard", session_id]));
    }
}

/// Runs each script on a new target, and compares each step's answer and the calls made back during it.
fn assert_waiting_scripts<Target>(
    fixture: &str,
    build: impl Fn(&Rc<Owner>) -> Target,
    run: impl Fn(&Target, &Owner, &Step) -> Value,
) {
    for case in load(fixture) {
        let owner = Owner::new();
        let target = build(&owner);
        let answers: Vec<Value> = steps(&case)
            .iter()
            .map(|step| {
                let answer = match step.method.as_str() {
                    "advance" => {
                        owner.clock.advance(&owner.timers, step.argument(0));
                        Value::Null
                    }
                    "set" => {
                        owner
                            .facts
                            .borrow_mut()
                            .insert(step.text(0), step.argument(1));
                        Value::Null
                    }
                    _ => run(&target, &owner, step),
                };
                json!([answer, owner.calls.take()])
            })
            .collect();
        case.assert_returns(&answers);
    }
}

#[test]
fn pty_activity_tracker() {
    assert_waiting_scripts(
        "pty-activity-tracker",
        |owner| PtyActivityTracker::new(owner.timers.clone(), owner.clone()),
        |tracker, _, step| {
            match step.method.as_str() {
                "onData" => tracker.on_data(&step.text(0)),
                "onIdleDetected" => tracker.on_idle_detected(&step.text(0)),
                "suppress" => tracker.suppress(&step.text(0)),
                "isSuppressed" => return answer(tracker.is_suppressed(&step.text(0))),
                "clearSession" => tracker.clear_session(&step.text(0)),
                "dispose" => tracker.dispose(),
                other => panic!("{other}"),
            }
            Value::Null
        },
    );
}

#[test]
fn plan_approval_gate() {
    assert_waiting_scripts(
        "plan-approval-gate",
        |owner| PlanApprovalGate::new(owner.timers.clone(), owner.clone()),
        |gate, _, step| {
            match step.method.as_str() {
                "admit" => return answer(gate.admit(&step.text(0), step.argument(1))),
                "clear" => gate.clear(&step.text(0)),
                "end" => gate.end(&step.text(0)),
                "dispose" => gate.dispose(),
                other => panic!("{other}"),
            }
            Value::Null
        },
    );
}

#[test]
fn user_interrupt_coordinator() {
    assert_waiting_scripts(
        "user-interrupt-coordinator",
        |owner| UserInterruptCoordinator::new(owner.timers.clone(), owner.clone(), owner.clone()),
        |coordinator, owner, step| {
            match step.method.as_str() {
                "notify" => {
                    let reason = match step.argument::<Option<String>>(1).as_deref() {
                        Some("idle-prompt") => UserInterruptReason::IdlePrompt,
                        _ => UserInterruptReason::UserCtrlC,
                    };
                    coordinator.notify(&step.text(0), reason);
                }
                "cancelIdlePrompt" => coordinator.cancel_idle_prompt(&step.text(0)),
                "promptSubmitted" => {
                    let prompt_ts = owner.clock.now_ms() + step.argument::<f64>(1);
                    return answer(coordinator.note_prompt_submitted(&step.text(0), prompt_ts));
                }
                "dispose" => coordinator.dispose(),
                other => panic!("{other}"),
            }
            Value::Null
        },
    );
}

/// The original has no such call. An app that goes away while an agent works passes on what it held back, or the next one
/// would never hear that the agent waits for the user.
#[test]
fn what_is_held_back_is_passed_on_before_another_app_goes_on() {
    let owner = Owner::new();
    owner
        .facts
        .borrow_mut()
        .insert("approves".to_owned(), json!(true));
    let gate = PlanApprovalGate::new(owner.timers.clone(), owner.clone());
    let asks = |tool: &str| {
        let event = json!({ "ts": 1, "type": "idle", "detail": "permission", "tool": tool });
        serde_json::from_value::<SessionEvent>(event).unwrap()
    };
    for (session, tool) in [
        ("s-1", "ExitPlanMode"),
        ("s-1", "mcp__a"),
        ("s-2", "mcp__b"),
    ] {
        assert!(gate.admit(session, asks(tool)).is_empty(), "{tool}");
    }
    let released = || {
        let calls = owner.calls.take();
        let tools = calls.iter().map(|call| call[2]["tool"].clone());
        tools.collect::<Vec<_>>()
    };
    gate.release_held("s-1");
    assert_eq!(released(), ["ExitPlanMode", "mcp__a"]);
    // Once is enough, and the other session still waits its time.
    owner.clock.advance(&owner.timers, 60_000);
    assert_eq!(released(), ["mcp__b"]);
}
