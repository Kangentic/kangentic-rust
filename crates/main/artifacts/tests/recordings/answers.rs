//! Which turn end answers a send, with the cases of `artifact-answer-turns.test.ts` and
//! `artifact-answer-turns-wiring.test.ts`.

use std::sync::Arc;

use kangentic_artifacts::delivery::answer_turns::AgentTurnEvent::{
    self, Prompt, Stop, ToolEnd, ToolStart,
};
use kangentic_artifacts::delivery::answer_turns::{AnswerSend, AnswerTurns, agent_turn_event_of};
use kangentic_shared_types::{SessionEvent, ipc};
use serde_json::{Value, json};

use super::app::{FakeAgents, FakeWindows};

const SESSION: &str = "design-session";
const HELD: Option<&str> = Some("row-notes");

fn send(artifact_id: &str) -> AnswerSend {
    AnswerSend {
        project_id: "project-1".to_owned(),
        task_id: "task-1".to_owned(),
        artifact_id: artifact_id.to_owned(),
        session_id: SESSION.to_owned(),
    }
}

struct Rig {
    turns: AnswerTurns,
    windows: Arc<FakeWindows>,
}

impl Rig {
    fn new(takes_paste_at_tool_result: bool) -> Self {
        let agents = FakeAgents::default();
        agents.set(|state| state.takes_paste_at_tool_result = takes_paste_at_tool_result);
        let windows = Arc::new(FakeWindows::default());
        Self {
            turns: AnswerTurns::new(Arc::new(agents), windows.clone(), is_synthetic),
            windows,
        }
    }

    fn hooks(&self, events: &[AgentTurnEvent]) {
        for event in events {
            self.turns.on_agent_event(SESSION, *event);
        }
    }

    fn sent_and_landed(&self) {
        self.turns.note_sent(&send("artifact-1"), None);
        self.turns.note_landed(&send("artifact-1"));
    }

    fn held_landed(&self, rows: &[&str]) {
        let rows: Vec<String> = rows.iter().map(|row| (*row).to_owned()).collect();
        self.turns.note_held_landed(SESSION, &rows);
    }

    /// The artifacts whose build ended since the last look, each told once and in full.
    fn ended(&self) -> Vec<String> {
        let told = std::mem::take(&mut *self.windows.told.lock().unwrap());
        let names = told.into_iter().map(|(channel, event)| {
            assert_eq!(channel, ipc::ARTIFACTS_BUILD_ENDED);
            let artifact_id = event["artifactId"].as_str().unwrap().to_owned();
            let expected = json!({
                "projectId": "project-1", "taskId": "task-1", "artifactId": artifact_id, "sessionId": SESSION,
            });
            assert_eq!(event, expected);
            artifact_id
        });
        names.collect()
    }

    fn assert_goes_on(&self) {
        assert_eq!(self.ended(), [""; 0]);
    }

    fn assert_ended(&self) {
        assert_eq!(self.ended(), ["artifact-1"]);
    }
}

#[test]
fn skips_the_stop_of_a_turn_that_never_read_the_paste() {
    let rig = Rig::new(true);
    rig.hooks(&[Prompt, ToolStart, ToolEnd]);
    rig.sent_and_landed();
    rig.hooks(&[Stop]);
    rig.assert_goes_on();
    rig.hooks(&[ToolStart, ToolEnd, Stop]);
    rig.assert_ended();

    // The next turn only wrote text, so its stop is all the agent says.
    let rig = Rig::new(true);
    rig.hooks(&[Prompt]);
    rig.sent_and_landed();
    rig.hooks(&[Stop]);
    rig.assert_goes_on();
    rig.hooks(&[Stop]);
    rig.assert_ended();

    // The hook of that stop came just after the Enter, for a turn that had ended before it.
    let rig = Rig::new(true);
    rig.hooks(&[Prompt]);
    rig.sent_and_landed();
    rig.hooks(&[Stop, Prompt]);
    rig.assert_goes_on();
    rig.hooks(&[Stop]);
    rig.assert_ended();
}

#[test]
fn ends_at_the_turn_whose_tool_result_took_the_paste_in() {
    let rig = Rig::new(true);
    rig.hooks(&[Prompt, ToolStart]);
    rig.sent_and_landed();
    rig.hooks(&[ToolEnd, Stop]);
    rig.assert_ended();

    // A tool that ended while the paste was typed counts for nothing.
    let rig = Rig::new(true);
    rig.hooks(&[Prompt]);
    rig.turns.note_sent(&send("artifact-1"), None);
    rig.hooks(&[ToolEnd]);
    rig.turns.note_landed(&send("artifact-1"));
    rig.hooks(&[Stop]);
    rig.assert_goes_on();
}

#[test]
fn ends_at_the_first_stop_of_an_idle_agent() {
    let rig = Rig::new(true);
    rig.hooks(&[Prompt, Stop]);
    rig.sent_and_landed();
    rig.hooks(&[Prompt, Stop]);
    rig.assert_ended();
}

#[test]
fn a_held_send_lands_with_the_paste_that_carries_its_row() {
    let rig = Rig::new(true);
    rig.turns.note_sent(&send("artifact-1"), HELD);
    rig.hooks(&[Prompt, ToolEnd, Stop]);
    rig.turns.note_landed(&send("artifact-1"));
    rig.held_landed(&["row-earlier"]);
    rig.hooks(&[Prompt, Stop]);
    rig.assert_goes_on();
    rig.held_landed(&["row-notes"]);
    rig.hooks(&[Prompt, Stop]);
    rig.assert_ended();

    let rig = Rig::new(false);
    rig.turns.note_sent(&send("artifact-1"), HELD);
    rig.turns.on_turn_ended(SESSION);
    rig.assert_goes_on();
    rig.held_landed(&["row-earlier", "row-notes"]);
    rig.turns.on_turn_ended(SESSION);
    rig.assert_ended();
}

#[test]
fn one_kind_of_agent_answers_by_its_hooks_and_the_other_by_the_engine() {
    let rig = Rig::new(false);
    rig.hooks(&[Prompt]);
    rig.sent_and_landed();
    rig.hooks(&[Stop]);
    rig.assert_goes_on();
    rig.turns.on_turn_ended(SESSION);
    rig.assert_ended();

    let rig = Rig::new(true);
    rig.sent_and_landed();
    rig.turns.on_turn_ended(SESSION);
    rig.assert_goes_on();
}

#[test]
fn answers_only_the_newest_send_of_an_artifact() {
    let rig = Rig::new(true);
    rig.sent_and_landed();
    rig.turns.note_sent(&send("artifact-1"), None);
    rig.hooks(&[Stop]);
    rig.turns.on_agent_event("other-session", Stop);
    rig.assert_goes_on();
    rig.turns.note_landed(&send("artifact-1"));
    rig.hooks(&[Stop]);
    rig.assert_ended();
}

#[test]
fn a_send_that_failed_waits_for_nothing() {
    let rig = Rig::new(true);
    rig.sent_and_landed();
    // One to another session is not this one.
    rig.turns.forget(&AnswerSend {
        session_id: "other-session".to_owned(),
        ..send("artifact-1")
    });
    rig.hooks(&[Stop]);
    rig.assert_ended();

    rig.sent_and_landed();
    rig.turns.forget(&send("artifact-1"));
    rig.hooks(&[Stop]);
    rig.assert_goes_on();
}

#[test]
fn a_session_that_ends_ends_its_sends_once() {
    let rig = Rig::new(true);
    rig.turns.note_sent(&send("artifact-1"), None);
    rig.turns.note_sent(&send("artifact-2"), HELD);
    rig.turns.note_landed(&send("artifact-1"));
    rig.turns.on_session_gone("other-session");
    rig.assert_goes_on();
    rig.turns.on_session_gone(SESSION);
    assert_eq!(rig.ended(), ["artifact-1", "artifact-2"]);
    rig.hooks(&[Stop]);
    rig.turns.on_session_gone(SESSION);
    rig.assert_goes_on();
}

/// The events the app makes itself, as the sessions know them.
fn is_synthetic(event: &SessionEvent) -> bool {
    let made = ["pty-activity", "silence", "timeout", "prompt"];
    event
        .detail
        .as_deref()
        .is_some_and(|detail| made.contains(&detail))
}

fn event(value: Value) -> SessionEvent {
    let mut event = json!({ "ts": 1 });
    event
        .as_object_mut()
        .unwrap()
        .extend(value.as_object().unwrap().clone());
    serde_json::from_value(event).unwrap()
}

#[test]
fn reads_only_the_hooks_of_the_agent_itself() {
    let read = |value: Value| agent_turn_event_of(&event(value), is_synthetic);
    assert_eq!(read(json!({ "type": "prompt" })), Some(Prompt));
    assert_eq!(read(json!({ "type": "tool_start" })), Some(ToolStart));
    assert_eq!(read(json!({ "type": "tool_end" })), Some(ToolEnd));
    for stop in ["idle", "interrupted", "turn_failed"] {
        assert_eq!(read(json!({ "type": stop })), Some(Stop), "{stop}");
    }
    assert_eq!(
        read(json!({ "type": "idle", "detail": "anything else" })),
        Some(Stop)
    );
    for silent in [
        json!({ "type": "prompt", "detail": "pty-activity" }),
        json!({ "type": "idle", "detail": "silence" }),
        json!({ "type": "idle", "detail": "timeout" }),
        json!({ "type": "idle", "detail": "prompt" }),
        json!({ "type": "idle", "detail": "permission" }),
        json!({ "type": "tool_end", "subagentId": "agent-1" }),
        json!({ "type": "compact" }),
        json!({ "type": "of a later version" }),
    ] {
        assert_eq!(read(silent.clone()), None, "{silent}");
    }
}

#[test]
fn takes_the_events_of_the_sessions_as_they_come() {
    let rig = Rig::new(true);
    rig.sent_and_landed();
    let say = |value: Value| rig.turns.on_session_event(SESSION, &event(value));
    say(json!({ "type": "prompt" }));
    say(json!({ "type": "tool_end" }));
    say(json!({ "type": "idle", "detail": "permission" }));
    say(json!({ "type": "idle", "subagentId": "subagent-1" }));
    rig.assert_goes_on();
    say(json!({ "type": "idle" }));
    rig.assert_ended();
}
