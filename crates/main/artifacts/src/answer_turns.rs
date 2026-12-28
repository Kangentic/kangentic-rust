//! Which turn end answers what the Artifacts view sent. The view shows the version that is being built from a send
//! until the turn that read the send ended.
//!
//! A send can reach an agent in the middle of a turn. Some agents take such a paste with the next tool result of
//! that turn, and with no tool call left they run it as the next turn. For these agents the answer is read off
//! their own hook events. The first stop after the paste landed answers when no turn was running at the landing, or
//! when a tool of the agent's own ended or a prompt arrived after it. Otherwise that stop ended the turn that never
//! read the paste, and the next stop answers.
//!
//! A send that is held for an agent that still starts lands with the paste that carries its row, never at the send.
//!
//! Any other agent answers at its first turn end by the activity engine.
//!
//! Whoever starts the app passes on what the sessions say: `event` to [`AnswerTurns::on_session_event`],
//! `turn-ended` and `transient-turn-ended` to [`AnswerTurns::on_turn_ended`], `exit` and `session-removed` to
//! [`AnswerTurns::on_session_gone`], and `onHeldPasteEntered` to [`AnswerTurns::note_held_landed`]. Each is passed
//! on once, or a build ends a turn early.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_shared_types::{ArtifactBuildEndedEvent, EventType, IdleReason, SessionEvent, ipc};

use crate::lock;
use crate::outside::{TaskAgents, ViewWindows};

/// One send to an agent, for one artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerSend {
    pub project_id: String,
    pub task_id: String,
    pub artifact_id: String,
    pub session_id: String,
}

impl AnswerSend {
    fn key(&self) -> SendKey {
        let Self {
            project_id,
            task_id,
            artifact_id,
            ..
        } = self;
        (project_id.clone(), task_id.clone(), artifact_id.clone())
    }
}

/// A project, a task and an artifact.
type SendKey = (String, String, String);

/// A hook event of the agent's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentTurnEvent {
    Prompt,
    ToolStart,
    ToolEnd,
    Stop,
}

/// `isSyntheticSessionEvent(event)`: the app made this event, with no hook behind it.
pub type IsSynthetic = fn(&SessionEvent) -> bool;

/// `agentTurnEventOf(event)`: `None` for an event that says nothing of the agent's own turns.
#[must_use]
pub fn agent_turn_event_of(
    event: &SessionEvent,
    is_synthetic: IsSynthetic,
) -> Option<AgentTurnEvent> {
    // What a subagent does carries no paste in.
    if event.subagent_id.is_some() || is_synthetic(event) {
        return None;
    }
    match event.r#type.known()? {
        EventType::Prompt => Some(AgentTurnEvent::Prompt),
        EventType::ToolStart => Some(AgentTurnEvent::ToolStart),
        EventType::ToolEnd => Some(AgentTurnEvent::ToolEnd),
        // The turn goes on once a permission is given.
        EventType::Idle if event.detail.as_deref() == Some(IdleReason::Permission.as_str()) => None,
        EventType::Idle | EventType::Interrupted | EventType::TurnFailed => {
            Some(AgentTurnEvent::Stop)
        }
        _ => None,
    }
}

struct WaitingSend {
    send: AnswerSend,
    /// It lands with the paste that carries this row.
    held_row_id: Option<String>,
    is_landed: bool,
    /// A turn that ran when the paste landed has not ended yet, so its stop may come before the paste is read.
    has_unread_turn: bool,
    /// A tool of the agent's own ended after the landing, or a prompt began a turn.
    has_work_after_landing: bool,
}

#[derive(Default)]
struct State {
    waiting: IndexMap<SendKey, WaitingSend>,
    /// The sessions with a prompt or a tool since their last stop.
    in_turn: HashSet<String>,
}

impl State {
    fn has_sends_of(&self, session_id: &str) -> bool {
        self.waiting
            .values()
            .any(|waiting| waiting.send.session_id == session_id)
    }

    fn sends_of<'state>(
        &'state mut self,
        session_id: &'state str,
    ) -> impl Iterator<Item = &'state mut WaitingSend> {
        let sends = self.waiting.values_mut();
        sends.filter(move |waiting| waiting.send.session_id == session_id)
    }

    fn land(&mut self, session_id: &str, carries: impl Fn(&WaitingSend) -> bool) {
        let has_unread_turn = self.in_turn.contains(session_id);
        for waiting in self.sends_of(session_id) {
            if !waiting.is_landed && carries(waiting) {
                waiting.is_landed = true;
                waiting.has_unread_turn = has_unread_turn;
            }
        }
    }

    /// Takes out the sends of a session that are answered.
    fn end(
        &mut self,
        session_id: &str,
        is_answered: impl Fn(&WaitingSend) -> bool,
    ) -> Vec<AnswerSend> {
        let answered = self.waiting.extract_if(.., |_, waiting| {
            waiting.send.session_id == session_id && is_answered(waiting)
        });
        answered.map(|(_, waiting)| waiting.send).collect()
    }
}

/// The sends that wait for their answer. The app has one. A restart forgets them.
pub struct AnswerTurns {
    agents: Arc<dyn TaskAgents>,
    windows: Arc<dyn ViewWindows>,
    is_synthetic: IsSynthetic,
    state: Mutex<State>,
}

impl AnswerTurns {
    #[must_use]
    pub fn new(
        agents: Arc<dyn TaskAgents>,
        windows: Arc<dyn ViewWindows>,
        is_synthetic: IsSynthetic,
    ) -> Self {
        Self {
            agents,
            windows,
            is_synthetic,
            state: Mutex::default(),
        }
    }

    fn say_ended(&self, sends: Vec<AnswerSend>) {
        for send in sends {
            let event = ArtifactBuildEndedEvent {
                project_id: send.project_id,
                task_id: send.task_id,
                artifact_id: send.artifact_id,
                session_id: send.session_id,
            };
            // Four texts always serialize.
            if let Ok(event) = serde_json::to_value(event) {
                self.windows.broadcast(ipc::ARTIFACTS_BUILD_ENDED, event);
            }
        }
    }

    /// `noteSent`: something left for an agent. A later send for the same artifact replaces it. `held_row_id` is
    /// the held message that carries it to an agent that still starts.
    pub fn note_sent(&self, send: &AnswerSend, held_row_id: Option<&str>) {
        let waiting = WaitingSend {
            send: send.clone(),
            held_row_id: held_row_id.map(str::to_owned),
            is_landed: false,
            has_unread_turn: false,
            has_work_after_landing: false,
        };
        let mut state = lock(&self.state);
        state.waiting.shift_remove(&send.key());
        state.waiting.insert(send.key(), waiting);
    }

    /// `noteLanded`: the Enter of the send's paste went in.
    pub fn note_landed(&self, send: &AnswerSend) {
        lock(&self.state).land(&send.session_id, |waiting| {
            waiting.send == *send && waiting.held_row_id.is_none()
        });
    }

    /// `noteHeldLanded`: a paste of held messages went in, and carried these rows.
    pub fn note_held_landed(&self, session_id: &str, row_ids: &[String]) {
        lock(&self.state).land(session_id, |waiting| {
            waiting
                .held_row_id
                .as_ref()
                .is_some_and(|row_id| row_ids.contains(row_id))
        });
    }

    /// `forgetSend`: the send never reached the agent.
    pub fn forget(&self, send: &AnswerSend) {
        let mut state = lock(&self.state);
        if state
            .waiting
            .get(&send.key())
            .is_some_and(|waiting| waiting.send == *send)
        {
            state.waiting.shift_remove(&send.key());
        }
    }

    /// Whether the session has a send that waits, and its agent takes a paste at a tool result.
    fn reads_hooks_for(&self, session_id: &str) -> bool {
        let has_sends = lock(&self.state).has_sends_of(session_id);
        // Asked with nothing locked, because the sessions may have a lock of their own.
        has_sends && self.agents.takes_paste_at_tool_result(session_id)
    }

    /// `event` of the sessions, the Design agent's among them.
    pub fn on_session_event(&self, session_id: &str, event: &SessionEvent) {
        if let Some(event) = agent_turn_event_of(event, self.is_synthetic) {
            self.on_agent_event(session_id, event);
        }
    }

    /// `onAgentEvent`: a hook event of the agent's own, in the order they came.
    pub fn on_agent_event(&self, session_id: &str, event: AgentTurnEvent) {
        let reads_hooks = self.reads_hooks_for(session_id);
        let mut state = lock(&self.state);
        let mut answered = Vec::new();
        if reads_hooks {
            match event {
                AgentTurnEvent::Prompt | AgentTurnEvent::ToolEnd => {
                    for waiting in state
                        .sends_of(session_id)
                        .filter(|waiting| waiting.is_landed)
                    {
                        waiting.has_work_after_landing = true;
                    }
                }
                AgentTurnEvent::Stop => {
                    answered = state.end(session_id, |waiting| {
                        waiting.is_landed
                            && (!waiting.has_unread_turn || waiting.has_work_after_landing)
                    });
                    // The turn ended without the paste, which the agent runs next.
                    for waiting in state.sends_of(session_id) {
                        waiting.has_unread_turn = false;
                    }
                }
                AgentTurnEvent::ToolStart => {}
            }
        }
        // Kept for every session, because a send that lands later reads it.
        if event == AgentTurnEvent::Stop {
            state.in_turn.remove(session_id);
        } else {
            state.in_turn.insert(session_id.to_owned());
        }
        drop(state);
        self.say_ended(answered);
    }

    /// `onTurnEnded`: a turn end by the activity engine.
    pub fn on_turn_ended(&self, session_id: &str) {
        if self.agents.takes_paste_at_tool_result(session_id) {
            return;
        }
        // The first turn of an agent that was starting ran before its held notes went in.
        let answered = lock(&self.state).end(session_id, |waiting| {
            waiting.held_row_id.is_none() || waiting.is_landed
        });
        self.say_ended(answered);
    }

    /// `onSessionGone`: nothing it was sent is answered any more, so each of its sends ends.
    pub fn on_session_gone(&self, session_id: &str) {
        let mut state = lock(&self.state);
        let ended = state.end(session_id, |_| true);
        state.in_turn.remove(session_id);
        drop(state);
        self.say_ended(ended);
    }
}
