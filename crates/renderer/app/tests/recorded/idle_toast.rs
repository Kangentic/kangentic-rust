//! When the app says that an agent waits, and with which words.

use kangentic_shared_types::ActivityReason;
use kangentic_ui_app::app::idle_toast::{IdleToastInput, ends_own_call_turn, resolve_idle_toast};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::app_stores::wait_kind;
use crate::cases;

fn read<Answer: DeserializeOwned>(value: &Value) -> Answer {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn says_that_an_agent_waits() {
    for case in cases("idle-toast") {
        let input: Value = case.argument(0);
        let reason: Option<ActivityReason> = read(&input["reason"]);
        let is = |name: &str| input[name] == true;
        let input = IdleToastInput {
            state: read(&input["state"]),
            previous_state: read(&input["previousState"]),
            enabled: is("enabled"),
            is_current_project: is("isCurrentProject"),
            transient: is("transient"),
            owned_by_detail_surface: is("ownedByDetailSurface"),
            task_title: input["taskTitle"].as_str(),
            session_id_short: input["sessionIdShort"].as_str().unwrap(),
            ends_own_call: is("endsOwnCall"),
            reason: reason.as_ref(),
            in_running_workflow: is("inRunningWorkflow"),
        };
        case.assert_returns(&resolve_idle_toast(&input, wait_kind));
    }
    for case in cases("ends-own-call-turn") {
        let reason: Option<ActivityReason> = case.argument(0);
        case.assert_returns(&ends_own_call_turn(reason.as_ref()));
    }
}
