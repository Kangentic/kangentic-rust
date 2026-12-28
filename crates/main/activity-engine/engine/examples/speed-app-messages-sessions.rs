//! The port's half of `node scripts/port-speed.mjs app-messages-sessions`: the engine that decides what an agent
//! is doing.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::rc::Rc;

use kangentic_activity_engine::{Engine, EngineOptions};
use kangentic_activity_tracking::{
    ActivityEngine, ActivityEngineHost, EndedTurn, SystemClock, Timers, TurnEngine, TurnStartCause,
};
use kangentic_shared_types::{ActivityReason, ActivityState, Number, SessionEvent};
use kangentic_speed_kit::{Counted, Speed};
use serde::Deserialize;
use serde_json::Value;

#[global_allocator]
static COUNTED: Counted = Counted;

#[derive(Deserialize)]
struct Turn {
    id: String,
    events: Vec<SessionEvent>,
}

/// The engine's owner, which hears everything and does nothing.
struct Nothing;

impl ActivityEngineHost for Nothing {
    fn on_activity_change(&self, _: &str, _: ActivityState, _: &ActivityReason) {}
    fn on_reason_change(&self, _: &str, _: ActivityState, _: &ActivityReason) {}
    fn on_synthetic_event(&self, _: &str, _: &SessionEvent) {}
    fn on_turn_ended(&self, _: &str, _: EndedTurn, _: bool) {}
    fn on_turn_ended_held(&self, _: &str, _: EndedTurn) {}
    fn on_turn_started(&self, _: &str, _: Number, _: TurnStartCause) {}
    fn is_held(&self, _: &str) -> bool {
        false
    }
}

fn told(engine: &Engine, id: &str) -> String {
    let snapshot = serde_json::to_value(engine.stats_snapshot(id).unwrap()).unwrap();
    let steps = snapshot["recentTransitions"].as_array().unwrap().iter();
    let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let steps = steps.map(|step| {
        ["from", "to", "reasonKind", "trigger", "counterDelta"]
            .map(|key| word(&step[key]))
            .join(" ")
    });
    format!(
        "{} {} {} {}",
        word(&snapshot["reason"]["kind"]),
        snapshot["pendingToolCount"],
        snapshot["turnActive"],
        steps.collect::<Vec<_>>().join("|"),
    )
}

fn main() {
    let speed = Speed::start();
    let turns: Vec<Turn> = serde_json::from_str(&speed.read("turns.json")).unwrap();
    let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
    let engine = Engine::new(Rc::new(Nothing), timers, EngineOptions::default());
    for turn in &turns {
        engine.init_session(&turn.id, false);
    }
    let agent = turns[3].id.as_str();

    speed.case_from(
        "decide what 20 agents do by 400 events",
        || {
            let given = turns
                .iter()
                .map(|turn| (turn.id.as_str(), turn.events.clone()));
            given.collect::<Vec<_>>()
        },
        |given| {
            for index in 0..given[0].1.len() {
                for (id, events) in &given {
                    engine.process_event(id, &events[index]);
                }
            }
        },
        |()| told(&engine, agent),
    );
    for _ in 0..5 {
        for turn in &turns {
            for event in &turn.events {
                engine.process_event(&turn.id, event);
            }
        }
    }
    speed.case(
        "take a snapshot of one agent",
        || engine.stats_snapshot(agent),
        |_| told(&engine, agent),
    );
    speed.case(
        "ask what one agent is doing, and why",
        || {
            (
                engine.state(agent).map(|state| state.activity),
                engine.activity_reason(agent),
            )
        },
        |_| told(&engine, agent),
    );
    engine.dispose();
}
