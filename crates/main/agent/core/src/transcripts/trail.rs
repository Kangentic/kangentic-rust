//! `message-trail-tracker.ts`: the newest messages of every session that runs, for its card on the board.
//!
//! An event of a session starts a read at once, and one more a little later: a hook runs as the agent finishes a
//! step, and the line it is about may not be in the file yet. Events in between change nothing.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_launch::conversation::{TranscriptAnchor, TranscriptPositionSource};
use kangentic_agent_launch::running_work::LiveSessionFacts;
use kangentic_shared_content::artifacts::platforms::artifact_key;
use kangentic_shared_types::{
    AssistantMessageTrailEntry, EventType, OrUnknown, StoredCliTarget, TaskArtifactInput,
};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::turns::{MESSAGE_TRAIL_MAX_ENTRIES, ReadFacts, TrailRead};
use crate::adapter::unblocked;
use crate::lock;

/// The least time between two reads of a session.
pub const MESSAGE_TRAIL_MIN_INTERVAL: Duration = Duration::from_millis(300);
/// The same for an agent whose conversation is parsed again each time.
pub const MESSAGE_TRAIL_FALLBACK_MIN_INTERVAL: Duration = Duration::from_secs(2);
/// Past this many sessions, the oldest is forgotten.
pub const MESSAGE_TRAIL_MAX_SESSIONS: usize = 200;

/// `MessageTrailSessionFacts`: where a session's conversation is, as far as that is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFacts {
    pub session_type: String,
    /// Some agents have none until they run.
    pub agent_session_id: Option<String>,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
}

impl From<LiveSessionFacts<StoredCliTarget>> for SessionFacts {
    fn from(facts: LiveSessionFacts<StoredCliTarget>) -> Self {
        Self {
            session_type: facts.session_type,
            agent_session_id: facts.agent_session_id,
            cwd: facts.cwd,
            cli_target: facts.cli_target,
            transcript_path: facts.transcript_path,
        }
    }
}

impl SessionFacts {
    pub(super) fn known_id(&self) -> Option<&str> {
        self.agent_session_id.as_deref().filter(|id| !id.is_empty())
    }

    fn has_path(&self) -> bool {
        self.transcript_path
            .as_ref()
            .is_some_and(|path| !path.is_empty())
    }

    fn to_read(&self) -> Option<ReadFacts> {
        Some(ReadFacts {
            agent_session_id: self.known_id()?.to_owned(),
            session_type: self.session_type.clone(),
            cwd: self.cwd.clone(),
            cli_target: self.cli_target.clone(),
            transcript_path: self.transcript_path.clone(),
        })
    }
}

/// A session the app has a terminal for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailSession {
    pub project_id: String,
    /// A command terminal, which has no card.
    pub is_transient: bool,
}

/// The sessions, the search worker that reads for them, and who hears what it found.
///
/// The tracker holds none of its locks while it calls one of these.
pub trait MessageTrailHost: Send + Sync + 'static {
    fn session(&self, session_id: &str) -> Option<TrailSession>;

    /// `listSessions()`: the ids of all of them.
    fn session_ids(&self) -> HashSet<String>;

    /// `resolveSessionFacts`, from the project's database. It blocks.
    fn session_facts(&self, session_id: &str, project_id: &str) -> Option<SessionFacts>;

    /// `readTrail`, in the search worker. `None` when it failed: the next event reads again.
    fn read_trail(
        &self,
        facts: ReadFacts,
        cursor: Option<u64>,
    ) -> impl Future<Output = Option<TrailRead>> + Send;

    /// `transcriptReadLanded`: a read ended, whatever it found.
    fn read_landed(&self, session_id: &str);

    /// `transcriptReadDropped`: the read that runs will never land, because its session is forgotten.
    fn read_dropped(&self, session_id: &str);

    /// `'trail'`: the session's messages, the oldest first.
    fn trail_changed(
        &self,
        session_id: &str,
        trail: &[AssistantMessageTrailEntry],
        project_id: &str,
    );

    /// `'artifact-links'`: links the agent wrote that this session had not, or had without a name.
    fn artifact_links_found(&self, session_id: &str, links: &[TaskArtifactInput], project_id: &str);
}

#[derive(Default)]
struct Trail {
    project_id: String,
    facts: Option<SessionFacts>,
    /// An id the agent took on since the read began.
    newer_id: Option<String>,
    cursor: Option<u64>,
    uses_fallback: bool,
    messages: Vec<AssistantMessageTrailEntry>,
    /// The links announced, and whether each had a name.
    announced: HashMap<String, bool>,
    last_read: Option<Instant>,
    is_reading: bool,
    read_again: bool,
    timer: Option<AbortHandle>,
}

impl Trail {
    const fn min_interval(&self) -> Duration {
        if self.uses_fallback {
            MESSAGE_TRAIL_FALLBACK_MIN_INTERVAL
        } else {
            MESSAGE_TRAIL_MIN_INTERVAL
        }
    }

    /// From here on an id the agent takes on is newer than what the row will say.
    fn begin_read(&mut self) {
        self.is_reading = true;
        self.newer_id = None;
        self.last_read = Some(Instant::now());
    }

    /// The links not announced yet, which from now on are.
    fn announce(&mut self, links: Vec<TaskArtifactInput>) -> Vec<TaskArtifactInput> {
        let is_new = |link: &TaskArtifactInput| match self.announced.get(&artifact_key(&link.url)) {
            None => true,
            Some(had_name) => !had_name && link.name.is_some(),
        };
        let fresh: Vec<_> = links.into_iter().filter(is_new).collect();
        for link in &fresh {
            self.announced
                .insert(artifact_key(&link.url), link.name.is_some());
        }
        fresh
    }

    /// Adds the messages not there yet. The whole trail when there was one.
    fn merge(
        &mut self,
        read: Vec<AssistantMessageTrailEntry>,
    ) -> Option<Vec<AssistantMessageTrailEntry>> {
        let known: HashSet<&str> = self
            .messages
            .iter()
            .map(|entry| entry.uuid.as_str())
            .collect();
        let fresh: Vec<_> = read
            .into_iter()
            .filter(|entry| !known.contains(entry.uuid.as_str()))
            .collect();
        if fresh.is_empty() {
            return None;
        }
        self.messages.extend(fresh);
        let surplus = self
            .messages
            .len()
            .saturating_sub(MESSAGE_TRAIL_MAX_ENTRIES);
        self.messages.drain(..surplus);
        Some(self.messages.clone())
    }
}

type SharedTrail = Arc<Mutex<Trail>>;

struct Tracker<Host> {
    host: Host,
    runtime: Handle,
    /// By session, the oldest first. Taken before a trail's own lock, never after it.
    trails: Mutex<IndexMap<String, SharedTrail>>,
}

/// Keeps the newest messages of each session. The app has one, and tells it what happens to its sessions.
///
/// Where its last read of a session ended is also where the next turn begins, so it is the
/// [`TranscriptPositionSource`] of the terminals. That place moves only when a read lands.
pub struct MessageTrailTracker<Host: MessageTrailHost>(Arc<Tracker<Host>>);

impl<Host: MessageTrailHost> MessageTrailTracker<Host> {
    /// The reads run on `runtime`.
    #[must_use]
    pub fn new(host: Host, runtime: Handle) -> Self {
        Self(Arc::new(Tracker {
            host,
            runtime,
            trails: Mutex::default(),
        }))
    }

    /// `'event'`. An agent writes its text before the tool call or the end of the turn that follows, so the end of a
    /// tool and the user's own prompt bring nothing new.
    pub fn on_event(&self, session_id: &str, event: &OrUnknown<EventType>) {
        if !matches!(event.known(), Some(EventType::ToolEnd | EventType::Prompt)) {
            self.schedule(session_id);
        }
    }

    /// `'session-changed'`
    pub fn on_session_changed(&self, session_id: &str) {
        self.schedule(session_id);
    }

    /// `'session-removed'`
    pub fn on_session_removed(&self, session_id: &str) {
        self.0.forget(session_id);
    }

    /// `'agent-session-id'`: the conversation is in another file from here on. What was said before stays.
    pub fn on_agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        if let Some(trail) = self.0.trail(session_id) {
            let mut trail = lock(&trail);
            trail.newer_id = Some(agent_session_id.to_owned());
            if let Some(facts) = &mut trail.facts {
                facts.agent_session_id = Some(agent_session_id.to_owned());
            }
            trail.cursor = None;
        }
        self.schedule(session_id);
    }

    /// Reads the session's messages now or soon. Any id may be given.
    pub fn schedule(&self, session_id: &str) {
        self.0.schedule(session_id);
    }

    /// Every session's messages, the oldest first.
    #[must_use]
    pub fn snapshot(&self) -> IndexMap<String, Vec<AssistantMessageTrailEntry>> {
        // The trails first: a session that starts in between is then only missing here, and not forgotten.
        let trails = lock(&self.0.trails).clone();
        let live = self.0.host.session_ids();
        let mut messages = IndexMap::new();
        for (session_id, trail) in trails {
            if !live.contains(&session_id) {
                self.0.forget(&session_id);
                continue;
            }
            let trail = lock(&trail);
            if !trail.messages.is_empty() {
                messages.insert(session_id, trail.messages.clone());
            }
        }
        messages
    }

    /// Forgets every session.
    pub fn dispose(&self) {
        let ids: Vec<String> = lock(&self.0.trails).keys().cloned().collect();
        for session_id in ids {
            self.0.forget(&session_id);
        }
    }
}

impl<Host: MessageTrailHost> TranscriptPositionSource for MessageTrailTracker<Host> {
    fn transcript_position(&self, session_id: &str) -> Option<TranscriptAnchor> {
        let trail = self.0.trail(session_id)?;
        let trail = lock(&trail);
        if trail.uses_fallback {
            return None;
        }
        Some(TranscriptAnchor {
            agent_session_id: trail.facts.as_ref()?.known_id()?.to_owned(),
            byte_offset: trail.cursor?,
            opens_conversation: false,
        })
    }

    fn has_pending_read(&self, session_id: &str) -> bool {
        self.0.trail(session_id).is_some_and(|trail| {
            let trail = lock(&trail);
            trail.is_reading || trail.timer.is_some()
        })
    }

    fn has_read_in_flight(&self, session_id: &str) -> bool {
        let trail = self.0.trail(session_id);
        trail.is_some_and(|trail| lock(&trail).is_reading)
    }
}

impl<Host: MessageTrailHost> Tracker<Host> {
    fn trail(&self, session_id: &str) -> Option<SharedTrail> {
        lock(&self.trails).get(session_id).cloned()
    }

    /// `stateFor(sessionId, projectId)`
    fn trail_for(&self, session_id: &str, project_id: String) -> SharedTrail {
        let mut trails = lock(&self.trails);
        if let Some(trail) = trails.get(session_id) {
            return Arc::clone(trail);
        }
        let oldest = (trails.len() >= MESSAGE_TRAIL_MAX_SESSIONS)
            .then(|| trails.shift_remove_index(0))
            .flatten()
            .filter(|(_, trail)| Self::stop(trail));
        let trail = SharedTrail::new(Mutex::new(Trail {
            project_id,
            ..Trail::default()
        }));
        trails.insert(session_id.to_owned(), Arc::clone(&trail));
        drop(trails);
        if let Some((oldest, _)) = oldest {
            self.host.read_dropped(&oldest);
        }
        trail
    }

    /// Ends the timer of a trail that is no longer kept. Whether a read of it still runs.
    fn stop(trail: &SharedTrail) -> bool {
        let mut trail = lock(trail);
        if let Some(timer) = trail.timer.take() {
            timer.abort();
        }
        trail.is_reading
    }

    /// `dropState(sessionId, state)`
    fn forget(&self, session_id: &str) {
        let is_reading = {
            let mut trails = lock(&self.trails);
            let forgotten = trails.shift_remove(session_id);
            forgotten.is_some_and(|trail| Self::stop(&trail))
        };
        if is_reading {
            self.host.read_dropped(session_id);
        }
    }

    fn schedule(self: &Arc<Self>, session_id: &str) {
        let Some(session) = self
            .host
            .session(session_id)
            .filter(|session| !session.is_transient)
        else {
            return;
        };
        let trail = self.trail_for(session_id, session.project_id);
        let mut state = lock(&trail);
        if state.is_reading {
            state.read_again = true;
            return;
        }
        let interval = state.min_interval();
        let passed = state.last_read.map(|last| last.elapsed());
        let left = passed.map_or(Duration::ZERO, |passed| interval.saturating_sub(passed));
        if left.is_zero() {
            state.begin_read();
            self.arm(session_id, &trail, &mut state, interval);
            drop(state);
            let (tracker, session_id) = (Arc::clone(self), session_id.to_owned());
            self.runtime
                .spawn(async move { tracker.read(&session_id, &trail).await });
        } else {
            self.arm(session_id, &trail, &mut state, left);
        }
    }

    /// `armTrailingRead`: one timer for each session at a time.
    fn arm(
        self: &Arc<Self>,
        session_id: &str,
        trail: &SharedTrail,
        state: &mut Trail,
        delay: Duration,
    ) {
        if state.timer.is_some() {
            return;
        }
        let (tracker, trail, session_id) =
            (Arc::clone(self), Arc::clone(trail), session_id.to_owned());
        let due = Instant::now() + delay;
        let timer = self.runtime.spawn(async move {
            tokio::time::sleep_until(due).await;
            {
                let mut state = lock(&trail);
                // Stopped just as its time was up.
                if state.timer.take().is_none() {
                    return;
                }
                if state.is_reading {
                    state.read_again = true;
                    return;
                }
                state.begin_read();
            }
            tracker.read(&session_id, &trail).await;
        });
        state.timer = Some(timer.abort_handle());
    }

    /// The caller began the read.
    async fn read(self: &Arc<Self>, session_id: &str, trail: &SharedTrail) {
        self.read_messages(session_id, trail).await;
        let is_kept = {
            let trails = lock(&self.trails);
            let is_kept = trails
                .get(session_id)
                .is_some_and(|kept| Arc::ptr_eq(kept, trail));
            let mut state = lock(trail);
            state.is_reading = false;
            if std::mem::take(&mut state.read_again) && is_kept {
                let interval = state.min_interval();
                self.arm(session_id, trail, &mut state, interval);
            }
            is_kept
        };
        if is_kept {
            self.host.read_landed(session_id);
        }
    }

    async fn read_messages(self: &Arc<Self>, session_id: &str, trail: &SharedTrail) {
        self.look_up(session_id, trail).await;
        let (project_id, facts, cursor) = {
            let state = lock(trail);
            let Some(facts) = state.facts.as_ref().and_then(SessionFacts::to_read) else {
                return;
            };
            (state.project_id.clone(), facts, state.cursor)
        };
        let agent_session_id = facts.agent_session_id.clone();
        let Some(read) = self.host.read_trail(facts, cursor).await else {
            return;
        };
        let is_kept = self
            .trail(session_id)
            .is_some_and(|kept| Arc::ptr_eq(&kept, trail));
        let (links, messages) = {
            let mut state = lock(trail);
            let links = if is_kept {
                state.announce(read.artifact_links)
            } else {
                Vec::new()
            };
            // A place in a file the session has left is none in the new one.
            if state.facts.as_ref().and_then(SessionFacts::known_id)
                == Some(agent_session_id.as_str())
            {
                state.cursor = read.cursor;
                state.uses_fallback = read.used_fallback;
            }
            (links, state.merge(read.previews))
        };
        if !links.is_empty() {
            self.host
                .artifact_links_found(session_id, &links, &project_id);
        }
        if let Some(messages) = messages {
            self.host.trail_changed(session_id, &messages, &project_id);
        }
    }

    /// Asks the session's row until it has the agent's id, and then until it has the path the agent reported, which
    /// can come later.
    async fn look_up(self: &Arc<Self>, session_id: &str, trail: &SharedTrail) {
        let (project_id, asked_id) = {
            let state = lock(trail);
            let known = state
                .facts
                .as_ref()
                .filter(|facts| facts.known_id().is_some());
            if known.is_some_and(SessionFacts::has_path) {
                return;
            }
            let asked_id = known.and_then(|facts| facts.agent_session_id.clone());
            (state.project_id.clone(), asked_id)
        };
        let (tracker, id) = (Arc::clone(self), session_id.to_owned());
        let found = unblocked(move || tracker.host.session_facts(&id, &project_id)).await;
        let mut state = lock(trail);
        if asked_id.is_none() {
            let newer_id = state.newer_id.take();
            state.facts = found.map(|facts| SessionFacts {
                agent_session_id: newer_id.or(facts.agent_session_id),
                ..facts
            });
        } else if let Some(found) = found.filter(SessionFacts::has_path)
            && let Some(facts) = &mut state.facts
            && facts.agent_session_id == found.agent_session_id
        {
            facts.transcript_path = found.transcript_path;
        }
    }
}
