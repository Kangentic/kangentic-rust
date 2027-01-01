//! Which moves end the agent of a task, against `fixtures/record/move-ends-agent.ts`.

use kangentic_ipc_task_lifecycle::agents::live_session_fate::LiveSessionFate;
use kangentic_shared_types::Swimlane;
use kangentic_transition_engine::messages::injection_plan::InjectionRestartReason;
use serde_json::{Value, json};

use super::cases;
use crate::task_move::move_ends_agent::{MoveEndsAgent, exit_agent_ending_reason, move_ends_agent};

fn restart_reason(name: &str) -> InjectionRestartReason {
    match name {
        "model" => InjectionRestartReason::Model,
        "effort" => InjectionRestartReason::Effort,
        "plan-mode" => InjectionRestartReason::PlanMode,
        other => panic!("no reason {other}"),
    }
}

#[test]
fn says_why_a_message_is_not_sent() {
    for case in cases("moves-that-end-agents") {
        let to_lane: Option<Swimlane> = case.argument(0);
        let fate: Option<Value> = case.argument(1);
        let fate = fate.map(|fate| match fate["kind"].as_str().unwrap() {
            "switch" => LiveSessionFate::Switch,
            "handoff" => LiveSessionFate::Handoff {
                target_agent: fate["targetAgent"].as_str().unwrap().to_owned(),
            },
            "restart" => LiveSessionFate::Restart(restart_reason(fate["reason"].as_str().unwrap())),
            "yield" => LiveSessionFate::Yield,
            _ => LiveSessionFate::Keep,
        });
        let ending = move_ends_agent(to_lane.as_ref(), None);
        let name = ending.map(|ending| match ending {
            MoveEndsAgent::Todo => "todo",
            MoveEndsAgent::Done => "done",
            MoveEndsAgent::Parked => "parked",
        });
        let reason = exit_agent_ending_reason(ending, to_lane.as_ref(), fate.as_ref());
        case.assert_returns(&json!([name, reason]));
    }
}
