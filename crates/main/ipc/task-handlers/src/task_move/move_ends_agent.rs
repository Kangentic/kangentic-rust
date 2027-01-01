//! `move-ends-agent.ts`: whether a move stops the task's agent, and why its old column sends it no message then.

use kangentic_shared_types::{OrUnknown, Swimlane, SwimlaneRole};

use kangentic_ipc_task_lifecycle::agents::live_session_fate::LiveSessionFate;

/// `MoveEndsAgent`: the kind of column that stops the agent of a card that arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveEndsAgent {
    Todo,
    Done,
    /// The column starts no agent. So is the To Do of another board for a task from a To Do: it has not started over, and
    /// a worktree that it kept from before stays.
    Parked,
}

/// `moveEndsAgent`
#[must_use]
pub fn move_ends_agent(
    to_lane: Option<&Swimlane>,
    from_lane: Option<&Swimlane>,
) -> Option<MoveEndsAgent> {
    let role_of = |lane: &Swimlane| lane.role.as_ref().and_then(OrUnknown::known);
    let to_lane = to_lane?;
    match role_of(to_lane) {
        Some(SwimlaneRole::Todo) if from_lane.and_then(role_of) == Some(SwimlaneRole::Todo) => {
            Some(MoveEndsAgent::Parked)
        }
        Some(SwimlaneRole::Todo) => Some(MoveEndsAgent::Todo),
        Some(SwimlaneRole::Done) => Some(MoveEndsAgent::Done),
        None => (!to_lane.auto_spawn).then_some(MoveEndsAgent::Parked),
    }
}

/// `exitAgentEndingReason`: why a "leaves" message is not sent. `None` when it is.
#[must_use]
pub fn exit_agent_ending_reason(
    ending: Option<MoveEndsAgent>,
    to_lane: Option<&Swimlane>,
    fate: Option<&LiveSessionFate>,
) -> Option<String> {
    let column = &to_lane?.name;
    Some(match (ending, fate) {
        (None, Some(LiveSessionFate::Switch)) => format!(
            "Not sent: moving to {column} starts a new session, so this one could not act on the message."
        ),
        (None, Some(LiveSessionFate::Handoff { .. })) => format!(
            "Not sent: moving to {column} hands the task to another agent, so this one could not act on the message."
        ),
        (None, _) => return None,
        (Some(MoveEndsAgent::Todo), _) => {
            format!(
                "Not sent: moving to {column} ends the agent, so it could not act on the message."
            )
        }
        (Some(MoveEndsAgent::Done), _) => {
            format!(
                "Not sent: moving to {column} stops the agent, so it could not act on the message."
            )
        }
        (Some(MoveEndsAgent::Parked), _) => {
            format!(
                "Not sent: {column} starts no agent and stops this one, so it could not act on the message."
            )
        }
    })
}
