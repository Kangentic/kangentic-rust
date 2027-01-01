//! What a story puts around the manager: the parts of the app it asks.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_agent_launch::conversation::{TranscriptAnchor, TranscriptPositionSource};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::remote_sessions::{
    LiveRefusalInput, LiveRefusals, RemoteRegistration, RemoteSessions, SiblingHostRemoval,
};
use kangentic_pty_lifecycle::spawn::start_error::{LiveRefusal, StartError};
use kangentic_remote_hosts::sessions::live_spawn_refusal::sibling_host_removal;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::Session;
use kangentic_usage_stats::ToolCallTotals;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::events;
use crate::events::{ManagerEvent, RemoteFileChunk, RemoteHookFile};
use crate::manager::{EarlierRuns, HearSessionId, MobileTerminals, RemoteRelay};
use crate::queue::{GatedInput, QueueGate};
use crate::testing::StoryLog;

/// Holds back the tasks it names.
pub struct PlayedGate(pub Vec<String>);

impl PlayedGate {
    fn waits(&self, input: &GatedInput<'_>) -> bool {
        self.0.iter().any(|task_id| task_id == input.task_id)
    }
}

impl QueueGate for PlayedGate {
    fn must_wait(&self, input: &GatedInput<'_>, _: &[GatedInput<'_>]) -> Result<bool, Caught> {
        Ok(self.waits(input))
    }

    fn pick(&self, queued: &[GatedInput<'_>]) -> Result<Option<usize>, Caught> {
        Ok(queued.iter().position(|input| !self.waits(input)))
    }

    fn count_blocked(&self, queued: &[GatedInput<'_>]) -> Result<usize, Caught> {
        Ok(queued.iter().filter(|input| self.waits(input)).count())
    }
}

pub struct PlayedPhone {
    pub held: Vec<String>,
    pub streaming: Vec<String>,
}

impl MobileTerminals for PlayedPhone {
    fn is_size_held(&self, session_id: &str) -> bool {
        self.held.iter().any(|id| id == session_id)
    }

    fn has_stream_subscriber(&self, session_id: &str) -> bool {
        self.streaming.iter().any(|id| id == session_id)
    }
}

/// The conversation of every session, or of the one it names, was read this far.
#[derive(Deserialize)]
pub struct PlayedTrail {
    anchor: Option<PlayedAnchor>,
    pending: bool,
    reading: bool,
    of: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayedAnchor {
    agent_session_id: String,
    byte_offset: u64,
}

impl TranscriptPositionSource for PlayedTrail {
    fn transcript_position(&self, session_id: &str) -> Option<TranscriptAnchor> {
        let is_of_it = self.of.as_deref().is_none_or(|of| of == session_id);
        let anchor = self.anchor.as_ref().filter(|_| is_of_it)?;
        Some(TranscriptAnchor {
            agent_session_id: anchor.agent_session_id.clone(),
            byte_offset: anchor.byte_offset,
            opens_conversation: false,
        })
    }

    fn has_pending_read(&self, _: &str) -> bool {
        self.pending
    }

    fn has_read_in_flight(&self, _: &str) -> bool {
        self.reading
    }
}

/// `relay` of the recorder.
#[derive(Deserialize)]
pub struct RelaySettings {
    refuses: Option<String>,
    #[serde(default)]
    settles: Vec<String>,
    #[serde(default)]
    after: u64,
}

/// Carries the files of sessions on hosts, and notes what it is told.
pub struct PlayedRelay {
    settings: RelaySettings,
    log: StoryLog,
    timers: Rc<Timers>,
    hears: RefCell<Option<HearSessionId>>,
}

impl PlayedRelay {
    pub fn new(settings: RelaySettings, log: &StoryLog, timers: &Rc<Timers>) -> Self {
        Self {
            settings,
            log: log.clone(),
            timers: timers.clone(),
            hears: RefCell::default(),
        }
    }

    pub fn find(&self, session_id: &str, agent_session_id: &str) {
        self.hears.borrow().as_ref().unwrap()(session_id, agent_session_id);
    }
}

impl RemoteSessions for PlayedRelay {
    fn register(
        &self,
        asked: RemoteRegistration,
    ) -> LocalBoxFuture<'static, Result<(), StartError>> {
        let place = &asked.place;
        let roots: Vec<Value> = place
            .roots
            .iter()
            .map(|root| json!({ "local": root.local, "host": root.host }))
            .collect();
        let launcher = asked.launcher.map(
            |launcher| json!({ "filePath": launcher.file_path, "contents": launcher.contents }),
        );
        self.log.note(json!(["register", {
            "hostId": asked.host_id,
            "sessionId": asked.session_id,
            "place": {
                "hostId": place.host_id, "home": place.home, "shellName": place.shell_name,
                "localHome": place.local_home, "roots": roots,
            },
            "localSessionDirectory": asked.local_session_directory,
            "statusOutputPath": asked.status_output_path,
            "extraFiles": asked.extra_files,
            "launcher": launcher,
            "agentSessionId": asked.agent_session_id,
            "reattach": asked.reattach,
            "resumeSeed": asked.resume_seed.map(|_| "a folder"),
        }]));
        let refuses = self.settings.refuses.clone();
        let (is_over, waiting) = oneshot::channel();
        if self.settings.after > 0 {
            let delay = Duration::from_millis(self.settings.after);
            self.timers.after(delay, move || is_over.send(()).unwrap());
        } else {
            is_over.send(()).unwrap();
        }
        Box::pin(async move {
            waiting.await.unwrap();
            refuses.map_or(Ok(()), |refuses| Err(RemoteError::new(refuses).into()))
        })
    }

    fn release(&self, session_id: &str) {
        self.log.note(json!(["relay", "release", session_id]));
    }
}

impl RemoteRelay for PlayedRelay {
    fn on_session_id_found(&self, listener: HearSessionId) {
        *self.hears.borrow_mut() = Some(listener);
    }

    fn set_agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        self.log
            .note(json!(["relay", "agent id", session_id, agent_session_id]));
    }

    fn transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>> {
        let is_known = self.settings.settles.iter().any(|id| id == session_id);
        is_known.then(|| Box::pin(std::future::ready(())) as LocalBoxFuture<'static, ()>)
    }

    fn deliver(&self, file: &RemoteHookFile) {
        let told = events::values_of(&ManagerEvent::RemoteHookFile(Box::new(file.clone())));
        self.log.note(json!(["relay", "file", told[0]]));
    }

    fn deliver_chunk(&self, chunk: &RemoteFileChunk) {
        let told = events::values_of(&ManagerEvent::RemoteFileChunk(Box::new(chunk.clone())));
        self.log.note(json!(["relay", "chunk", told[0]]));
    }
}

/// `settler` of the recorder: says at once what became of the task's earlier terminal on the host.
pub struct PlayedSettler {
    pub log: StoryLog,
    pub settlement: Value,
}

impl LiveRefusals for PlayedSettler {
    fn settle(&self, input: LiveRefusalInput) -> LocalBoxFuture<'static, LiveRefusal> {
        self.log.note(json!(["settle", {
            "hostId": input.host_id, "taskId": input.task_id, "projectId": input.project_id,
            "sessionId": input.session_id,
        }]));
        let settlement = LiveRefusal {
            outcome: serde_json::from_value(self.settlement["outcome"].clone()).unwrap(),
            ran_for_ms: self.settlement["ranForMs"].as_i64().unwrap(),
            old_kill: serde_json::from_value(self.settlement["oldKill"].clone()).unwrap(),
            live_session_ids: serde_json::from_value(self.settlement["liveSessionIds"].clone())
                .unwrap(),
        };
        Box::pin(std::future::ready(settlement))
    }

    fn sibling_host_removal(
        &self,
        sibling_id: &str,
        held_here: &[String],
        live_session_ids: Option<&[String]>,
    ) -> SiblingHostRemoval {
        sibling_host_removal(sibling_id, held_here, live_session_ids)
    }
}

/// `None` when the records cannot be read.
pub struct PlayedRuns {
    pub log: StoryLog,
    pub totals: Value,
}

impl EarlierRuns for PlayedRuns {
    fn read_tool_totals(&self, session: &Session) -> Result<ToolCallTotals, Caught> {
        self.log.note(json!(["earlier", session.id]));
        if self.totals.is_null() {
            return Err(Caught::named("Error", "no rows"));
        }
        Ok(serde_json::from_value(self.totals.clone()).unwrap())
    }

    fn fill_missing_result_tokens(&self, session: &Session) {
        self.log.note(json!(["fills", session.id]));
    }
}
