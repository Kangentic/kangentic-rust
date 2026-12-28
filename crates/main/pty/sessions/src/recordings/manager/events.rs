//! What a listener of the original gets for each event.

use serde_json::{Value, json};

use crate::events::{EventKind, ManagerEvent};

/// `EVENTS` of the recorder, in its order.
pub const HEARD: [(&str, EventKind); 35] = [
    ("pty-host-lost", EventKind::HostLost),
    ("renderer-ports-lost", EventKind::RendererPortsLost),
    ("pty-host-restarted", EventKind::HostRestarted),
    ("usage", EventKind::Usage),
    ("activity", EventKind::Activity),
    ("activity-reason", EventKind::ActivityReason),
    ("transient-turn-ended", EventKind::TransientTurnEnded),
    ("turn-ended", EventKind::TurnEnded),
    ("turn-ended-held", EventKind::TurnEndedHeld),
    ("event", EventKind::Event),
    ("idle-timeout", EventKind::IdleTimeout),
    ("plan-exit", EventKind::PlanExit),
    ("pr-candidate", EventKind::PullRequestCandidate),
    ("branch-pushed", EventKind::BranchPushed),
    ("artifact-links", EventKind::ArtifactLinks),
    (
        "artifact-publish-no-link",
        EventKind::ArtifactPublishedWithoutLink,
    ),
    ("session-changed", EventKind::SessionChanged),
    ("agent-session-id", EventKind::AgentSessionId),
    ("data-tap", EventKind::DataTap),
    ("output-seen", EventKind::OutputSeen),
    ("remote-link", EventKind::RemoteLink),
    ("remote-hook-file", EventKind::RemoteHookFile),
    ("remote-file-chunk", EventKind::RemoteFileChunk),
    ("first-output", EventKind::FirstOutput),
    ("agent-ran", EventKind::AgentRan),
    (
        "launch-ended-before-agent-ran",
        EventKind::LaunchEndedBeforeAgentRan,
    ),
    (
        "launch-ended-agent-unseen",
        EventKind::LaunchEndedAgentUnseen,
    ),
    ("turn-anchor", EventKind::TurnAnchor),
    ("queue-changed", EventKind::QueueChanged),
    ("session-resumed", EventKind::SessionResumed),
    ("pty-resize", EventKind::PtyResize),
    ("session-removed", EventKind::SessionRemoved),
    ("agent-absent", EventKind::AgentAbsent),
    ("transcript-path", EventKind::TranscriptPath),
    ("exit", EventKind::Exit),
];

/// Events that a story listens to only when it says so.
pub fn kind_of(name: &str) -> EventKind {
    match name {
        "agent-start-refused" => EventKind::AgentStartRefused,
        "agent-never-started" => EventKind::AgentNeverStarted,
        other => panic!("{other}"),
    }
}

/// Takes the names that hold nothing out, as `JSON.stringify` does with `undefined`.
fn without_missing(mut value: Value) -> Value {
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|_, field| !field.is_null());
    }
    value
}

/// The arguments of the listener.
pub fn values_of(event: &ManagerEvent) -> Value {
    match event {
        ManagerEvent::Event { session_id, event } => json!([session_id, event]),
        ManagerEvent::Activity {
            session_id,
            activity,
            reason,
        } => json!([session_id, activity, reason]),
        ManagerEvent::ActivityReason {
            session_id,
            activity,
            reason,
        } => json!([session_id, activity, reason]),
        ManagerEvent::Usage { session_id, usage } => json!([session_id, usage]),
        ManagerEvent::AgentRan { session_id }
        | ManagerEvent::OutputSeen { session_id }
        | ManagerEvent::FirstOutput { session_id }
        | ManagerEvent::PlanExit { session_id }
        | ManagerEvent::ArtifactPublishedWithoutLink { session_id } => json!([session_id]),
        ManagerEvent::DataTap {
            session_id,
            data,
            end_offset,
        } => json!([
            session_id,
            data,
            kangentic_shared_types::Number::new(*end_offset)
        ]),
        ManagerEvent::Exit {
            session_id,
            exit_code,
            intentional,
        }
        | ManagerEvent::HiddenSessionExit {
            session_id,
            exit_code,
            intentional,
        } => json!([session_id, exit_code, intentional]),
        ManagerEvent::SessionChanged {
            session_id,
            session,
        }
        | ManagerEvent::SessionRemoved {
            session_id,
            session,
        }
        | ManagerEvent::AgentNeverStarted {
            session_id,
            session,
        }
        | ManagerEvent::AgentAbsent {
            session_id,
            session,
        } => json!([session_id, session]),
        ManagerEvent::AgentStartRefused {
            session_id,
            session,
            refused,
        } => json!([session_id, session, {
            "error": refused.name(), "message": refused.to_string(),
        }]),
        ManagerEvent::SessionResumed(resumed) => json!([resumed]),
        ManagerEvent::PtyResize {
            session_id,
            grid,
            origin,
        } => json!([session_id, grid.cols, grid.rows, origin]),
        ManagerEvent::QueueChanged | ManagerEvent::HostRestarted => json!([]),
        ManagerEvent::TransientTurnEnded {
            session_id,
            turn_started_at,
        } => json!([{ "sessionId": session_id, "turnStartedAt": turn_started_at }]),
        ManagerEvent::TurnEnded(ended) | ManagerEvent::TurnEndedHeld(ended) => json!([ended]),
        ManagerEvent::TurnAnchor(anchor) => json!([anchor]),
        ManagerEvent::TranscriptPath { session_id, path } => json!([session_id, path]),
        ManagerEvent::AgentSessionId {
            session_id,
            task_id,
            project_id,
            agent_session_id,
        } => json!([session_id, task_id, project_id, agent_session_id]),
        ManagerEvent::IdleTimeout {
            session_id,
            task_id,
            minutes,
        } => json!([
            session_id,
            task_id,
            kangentic_shared_types::Number::new(*minutes)
        ]),
        ManagerEvent::PullRequestCandidate {
            session_id,
            scrollback,
        } => json!([session_id, scrollback]),
        ManagerEvent::BranchPushed { session_id, branch } => json!([session_id, branch]),
        ManagerEvent::ArtifactLinks {
            session_id,
            urls,
            title,
        } => json!([session_id, { "urls": urls, "title": title, "source": "publish" }]),
        ManagerEvent::LaunchEndedBeforeAgentRan {
            session_id,
            project_id,
            task_id,
        }
        | ManagerEvent::LaunchEndedAgentUnseen {
            session_id,
            project_id,
            task_id,
        } => json!([session_id, project_id, task_id]),
        ManagerEvent::HostLost { session_ids } => json!([session_ids]),
        ManagerEvent::RendererPortsLost { renderer_ids } => json!([renderer_ids]),
        ManagerEvent::RemoteLink {
            host_id,
            state,
            detail,
        } => json!([{ "hostId": host_id, "state": state, "detail": detail }]),
        ManagerEvent::RemoteHookFile(file) => json!([without_missing(json!({
            "type": "hookFile",
            "sessionId": file.session_id,
            "folder": file.folder,
            "name": file.name,
            "content": file.content,
            "claim": file.claim,
        }))]),
        ManagerEvent::RemoteFileChunk(chunk) => json!([{
            "type": "fileChunk",
            "sessionId": chunk.session_id,
            "key": chunk.key,
            "offset": chunk.offset,
            "reset": chunk.reset,
            "size": chunk.size,
            "data": chunk.data,
        }]),
    }
}
