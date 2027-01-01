//! Which agent takes a message, beside the originals. `fixtures/record/agent.ts` has the inputs.

use std::cell::RefCell;

use kangentic_port_fixtures::load;
use kangentic_shared_types::{ActivityReason, ActivityState, Session, SessionStatus};
use kangentic_ui_artifacts::app::Storage;
use kangentic_ui_artifacts::artifacts::artifact_agent_state::{
    ArtifactAgentSession, DesignerState, designer_mark, designer_state_of,
    select_artifact_agent_session,
};
use kangentic_ui_artifacts::artifacts::view::agent::artifact_agent::{
    ArtifactAgentInput, resolve_artifact_agent,
};
use kangentic_ui_artifacts::artifacts::view::agent::artifact_tool_choice::{
    next_artifact_tool, read_artifact_tool, store_artifact_tool,
};
use kangentic_ui_stores_board::{Shared, rows};
use serde::Deserialize;
use serde_json::json;

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn the_same_session_takes_messages() {
    for case in load(CRATE, "agent-session") {
        let sessions = rows(case.argument::<Vec<Session>>(0));
        let design_agent: Option<String> = case.argument(3);
        let picked = select_artifact_agent_session(
            &sessions,
            &case.argument::<String>(1),
            &case.argument::<String>(2),
            design_agent.as_deref(),
        );
        case.assert_returns(&picked.map(|session| session.id.clone()));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentInput {
    design_agent: Option<String>,
    task_agent: Option<String>,
    session_status: Option<SessionStatus>,
    spawning: bool,
    hydrated: bool,
}

#[test]
fn an_agent_is_there_in_the_same_cases() {
    for case in load(CRATE, "agent-resolved") {
        let input: AgentInput = case.argument(0);
        let agent = resolve_artifact_agent(ArtifactAgentInput {
            design_agent: input.design_agent,
            task_agent: input.task_agent,
            session_status: input.session_status,
            spawning: input.spawning,
            hydrated: input.hydrated,
        });
        case.assert_returns(&json!({
            "available": agent.available,
            "designAgent": agent.design_agent,
            "taskAgent": agent.task_agent,
        }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentSession {
    session: Option<Session>,
    #[serde(default)]
    activity: Option<ActivityState>,
    message_on_its_way: bool,
    waits_on_person: bool,
}

#[test]
fn the_designer_is_in_the_same_state() {
    for case in load(CRATE, "newer/designer-state") {
        let input: AgentSession = case.argument(0);
        let state = designer_state_of(&ArtifactAgentSession {
            session: input.session.map(Shared::from),
            activity: input.activity,
            message_on_its_way: input.message_on_its_way,
            waits_on_person: input.waits_on_person,
        });
        case.assert_returns(&state.map(|state| match state {
            DesignerState::Working => "working",
            DesignerState::Asking => "asking",
            DesignerState::Waiting => "waiting",
        }));
    }
}

#[test]
fn the_bar_of_the_designer_has_the_same_mark() {
    for case in load(CRATE, "newer/designer-mark") {
        let state = match case.argument::<String>(0).as_str() {
            "working" => DesignerState::Working,
            "asking" => DesignerState::Asking,
            "waiting" => DesignerState::Waiting,
            other => unreachable!("{other}"),
        };
        let reason: Option<ActivityReason> = case.argument(2);
        let drawn = designer_mark(state, case.argument(1), reason.as_ref());
        let mut answer = json!({
            "mark": drawn.mark.as_str(),
            "toneClass": drawn.tone_class,
        });
        if let Some(reason) = drawn.reason {
            answer["reason"] = json!(reason);
        }
        case.assert_returns(&answer);
    }
}

#[derive(Default)]
struct Kept(RefCell<Option<String>>);

impl Storage for Kept {
    fn read(&self, _key: &str) -> Option<String> {
        self.0.borrow().clone()
    }

    fn write(&self, key: &str, value: &str) {
        *self.0.borrow_mut() = Some(format!("{key}={value}"));
    }
}

#[test]
fn a_canvas_opens_on_the_same_tool() {
    for case in load(CRATE, "tool-read") {
        case.assert_returns(&read_artifact_tool(&Kept(RefCell::new(case.argument(0)))));
    }
    for case in load(CRATE, "tool-pressed") {
        let next = next_artifact_tool(case.argument(0), case.argument(1));
        case.assert_returns(&next);
        let kept = Kept::default();
        store_artifact_tool(&kept, next);
        assert_eq!(
            kept.0.into_inner(),
            Some(format!("kng-artifact-tool={}", next.as_str()))
        );
    }
}
