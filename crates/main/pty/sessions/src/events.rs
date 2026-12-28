//! What the session manager tells, and to whom.
//!
//! The original is a Node `EventEmitter`. A listener asks for one kind of event, hears it on the caller's
//! stack, and may add and remove listeners, or make the manager tell more, while it runs.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_pty_host::protocol::{HookFolder, RemoteLinkState};
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_lifecycle::spawn::agent_start_refused::AgentStartRefusedError;
use kangentic_shared_types::{
    ActivityReason, ActivityState, Number, PtyResizeOrigin, Session, SessionEvent, SessionResumer,
    SessionUsage,
};
use serde::{Serialize, Serializer};

/// `TranscriptAnchor` with the names of the original.
fn serialize_anchor<Target: Serializer>(
    anchor: &Option<TranscriptAnchor>,
    serializer: Target,
) -> Result<Target::Ok, Target::Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Fields<'a> {
        agent_session_id: &'a str,
        byte_offset: u64,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        opens_conversation: bool,
    }
    let fields = anchor.as_ref().map(|anchor| Fields {
        agent_session_id: &anchor.agent_session_id,
        byte_offset: anchor.byte_offset,
        opens_conversation: anchor.opens_conversation,
    });
    fields.serialize(serializer)
}

/// `TurnEndedPayload`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEnded {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub agent_session_id: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    pub turn_started_at: Option<Number>,
    pub work_serial: u32,
    #[serde(serialize_with = "serialize_anchor")]
    pub transcript_anchor: Option<TranscriptAnchor>,
    /// The same turn was told as held before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held_reported: bool,
}

/// `TurnAnchorPayload`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnAnchor {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    #[serde(serialize_with = "serialize_anchor")]
    pub anchor: Option<TranscriptAnchor>,
    pub turn_started_at: Option<Number>,
}

/// `SessionResumedPayload`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResumed {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub agent_session_id: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    pub work_serial: u32,
    pub resumed_by: SessionResumer,
}

/// The event `hookFile` of the terminal host.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteHookFile {
    pub session_id: String,
    pub folder: HookFolder,
    pub name: String,
    pub content: String,
    pub claim: Option<bool>,
}

/// The event `fileChunk` of the terminal host.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFileChunk {
    pub session_id: String,
    pub key: String,
    pub offset: u64,
    pub reset: bool,
    pub size: u64,
    pub data: String,
}

/// One thing that happened.
#[derive(Debug, Clone)]
pub enum ManagerEvent {
    /// `event`: a hook of the session's agent.
    Event {
        session_id: String,
        event: Box<SessionEvent>,
    },
    /// `activity`
    Activity {
        session_id: String,
        activity: ActivityState,
        reason: Option<ActivityReason>,
    },
    /// `activity-reason`: the same activity, for another reason.
    ActivityReason {
        session_id: String,
        activity: ActivityState,
        reason: ActivityReason,
    },
    /// `usage`
    Usage {
        session_id: String,
        usage: Box<SessionUsage>,
    },
    /// `agent-ran`: the agent showed that it started.
    AgentRan { session_id: String },
    /// `output-seen`: the terminal printed.
    OutputSeen { session_id: String },
    /// `data-tap`: output of a session somebody asked the output of.
    DataTap {
        session_id: String,
        data: String,
        end_offset: f64,
    },
    /// `first-output`: the agent is ready to be shown.
    FirstOutput { session_id: String },
    /// `exit`
    Exit {
        session_id: String,
        exit_code: i64,
        intentional: bool,
    },
    /// `hidden-session-exit`: the same, of a session nobody took over yet.
    HiddenSessionExit {
        session_id: String,
        exit_code: i64,
        intentional: bool,
    },
    /// `session-changed`
    SessionChanged {
        session_id: String,
        session: Box<Session>,
    },
    /// `session-removed`, with the row as it last was.
    SessionRemoved {
        session_id: String,
        session: Box<Session>,
    },
    /// `session-resumed`
    SessionResumed(Box<SessionResumed>),
    /// `pty-resize`
    PtyResize {
        session_id: String,
        grid: Grid,
        origin: PtyResizeOrigin,
    },
    /// `queue-changed`: starts may have left the line.
    QueueChanged,
    /// `transient-turn-ended`: a turn of a Command Terminal.
    TransientTurnEnded {
        session_id: String,
        turn_started_at: Option<Number>,
    },
    /// `turn-ended`
    TurnEnded(Box<TurnEnded>),
    /// `turn-ended-held`: the turn is over, and the background work it left goes on.
    TurnEndedHeld(Box<TurnEnded>),
    /// `turn-anchor`: where in its transcript the open turn began.
    TurnAnchor(Box<TurnAnchor>),
    /// `transcript-path`: the agent named its transcript.
    TranscriptPath { session_id: String, path: String },
    /// `agent-session-id`
    AgentSessionId {
        session_id: String,
        task_id: String,
        project_id: String,
        agent_session_id: String,
    },
    /// `idle-timeout`
    IdleTimeout {
        session_id: String,
        task_id: String,
        minutes: f64,
    },
    /// `plan-exit`: the agent left plan mode.
    PlanExit { session_id: String },
    /// `pr-candidate`: the output may hold the link of a new pull request.
    PullRequestCandidate {
        session_id: String,
        scrollback: String,
    },
    /// `branch-pushed`
    BranchPushed { session_id: String, branch: String },
    /// `artifact-links`: the agent published an artifact. The original's payload also says `source: 'publish'`,
    /// which is always so here. Whoever links the artifact goes by it to note the session's account.
    ArtifactLinks {
        session_id: String,
        urls: Vec<String>,
        title: Option<String>,
    },
    /// `artifact-publish-no-link`
    ArtifactPublishedWithoutLink { session_id: String },
    /// `agent-start-refused`: a start from the queue. Whoever listens decides what becomes of its row.
    AgentStartRefused {
        session_id: String,
        session: Box<Session>,
        refused: Rc<AgentStartRefusedError>,
    },
    /// `agent-never-started`: whoever listens may try once more.
    AgentNeverStarted {
        session_id: String,
        session: Box<Session>,
    },
    /// `agent-absent`: the terminal runs, and its agent does not.
    AgentAbsent {
        session_id: String,
        session: Box<Session>,
    },
    /// `launch-ended-before-agent-ran`: nothing holds the minted conversation.
    LaunchEndedBeforeAgentRan {
        session_id: String,
        project_id: String,
        task_id: String,
    },
    /// `launch-ended-agent-unseen`: the line ran, and the agent said nothing.
    LaunchEndedAgentUnseen {
        session_id: String,
        project_id: String,
        task_id: String,
    },
    /// `pty-host-lost`, with the sessions it took down that nobody had ended.
    HostLost { session_ids: Vec<String> },
    /// `pty-host-restarted`
    HostRestarted,
    /// `renderer-ports-lost`: these windows need a new connection to the terminals.
    RendererPortsLost { renderer_ids: Vec<u64> },
    /// `remote-link`
    RemoteLink {
        host_id: String,
        state: RemoteLinkState,
        detail: Option<String>,
    },
    /// `remote-hook-file`: a file a hook wrote on an SSH host.
    RemoteHookFile(Box<RemoteHookFile>),
    /// `remote-file-chunk`: a piece of a file on an SSH host.
    RemoteFileChunk(Box<RemoteFileChunk>),
}

/// The name of an event, which a listener asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Event,
    Activity,
    ActivityReason,
    Usage,
    AgentRan,
    OutputSeen,
    DataTap,
    FirstOutput,
    Exit,
    HiddenSessionExit,
    SessionChanged,
    SessionRemoved,
    SessionResumed,
    PtyResize,
    QueueChanged,
    TransientTurnEnded,
    TurnEnded,
    TurnEndedHeld,
    TurnAnchor,
    TranscriptPath,
    AgentSessionId,
    IdleTimeout,
    PlanExit,
    PullRequestCandidate,
    BranchPushed,
    ArtifactLinks,
    ArtifactPublishedWithoutLink,
    AgentStartRefused,
    AgentNeverStarted,
    AgentAbsent,
    LaunchEndedBeforeAgentRan,
    LaunchEndedAgentUnseen,
    HostLost,
    HostRestarted,
    RendererPortsLost,
    RemoteLink,
    RemoteHookFile,
    RemoteFileChunk,
}

impl ManagerEvent {
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Event { .. } => EventKind::Event,
            Self::Activity { .. } => EventKind::Activity,
            Self::ActivityReason { .. } => EventKind::ActivityReason,
            Self::Usage { .. } => EventKind::Usage,
            Self::AgentRan { .. } => EventKind::AgentRan,
            Self::OutputSeen { .. } => EventKind::OutputSeen,
            Self::DataTap { .. } => EventKind::DataTap,
            Self::FirstOutput { .. } => EventKind::FirstOutput,
            Self::Exit { .. } => EventKind::Exit,
            Self::HiddenSessionExit { .. } => EventKind::HiddenSessionExit,
            Self::SessionChanged { .. } => EventKind::SessionChanged,
            Self::SessionRemoved { .. } => EventKind::SessionRemoved,
            Self::SessionResumed(_) => EventKind::SessionResumed,
            Self::PtyResize { .. } => EventKind::PtyResize,
            Self::QueueChanged => EventKind::QueueChanged,
            Self::TransientTurnEnded { .. } => EventKind::TransientTurnEnded,
            Self::TurnEnded(_) => EventKind::TurnEnded,
            Self::TurnEndedHeld(_) => EventKind::TurnEndedHeld,
            Self::TurnAnchor(_) => EventKind::TurnAnchor,
            Self::TranscriptPath { .. } => EventKind::TranscriptPath,
            Self::AgentSessionId { .. } => EventKind::AgentSessionId,
            Self::IdleTimeout { .. } => EventKind::IdleTimeout,
            Self::PlanExit { .. } => EventKind::PlanExit,
            Self::PullRequestCandidate { .. } => EventKind::PullRequestCandidate,
            Self::BranchPushed { .. } => EventKind::BranchPushed,
            Self::ArtifactLinks { .. } => EventKind::ArtifactLinks,
            Self::ArtifactPublishedWithoutLink { .. } => EventKind::ArtifactPublishedWithoutLink,
            Self::AgentStartRefused { .. } => EventKind::AgentStartRefused,
            Self::AgentNeverStarted { .. } => EventKind::AgentNeverStarted,
            Self::AgentAbsent { .. } => EventKind::AgentAbsent,
            Self::LaunchEndedBeforeAgentRan { .. } => EventKind::LaunchEndedBeforeAgentRan,
            Self::LaunchEndedAgentUnseen { .. } => EventKind::LaunchEndedAgentUnseen,
            Self::HostLost { .. } => EventKind::HostLost,
            Self::HostRestarted => EventKind::HostRestarted,
            Self::RendererPortsLost { .. } => EventKind::RendererPortsLost,
            Self::RemoteLink { .. } => EventKind::RemoteLink,
            Self::RemoteHookFile(_) => EventKind::RemoteHookFile,
            Self::RemoteFileChunk(_) => EventKind::RemoteFileChunk,
        }
    }

    /// The session a listener is told first. A hidden session is hidden from these events alone: the original
    /// looks at the first value of an event, which is an object for some.
    #[must_use]
    pub fn first_session_id(&self) -> Option<&str> {
        match self {
            Self::Event { session_id, .. }
            | Self::Activity { session_id, .. }
            | Self::ActivityReason { session_id, .. }
            | Self::Usage { session_id, .. }
            | Self::AgentRan { session_id, .. }
            | Self::OutputSeen { session_id, .. }
            | Self::DataTap { session_id, .. }
            | Self::FirstOutput { session_id, .. }
            | Self::Exit { session_id, .. }
            | Self::HiddenSessionExit { session_id, .. }
            | Self::SessionChanged { session_id, .. }
            | Self::SessionRemoved { session_id, .. }
            | Self::PtyResize { session_id, .. }
            | Self::TranscriptPath { session_id, .. }
            | Self::AgentSessionId { session_id, .. }
            | Self::IdleTimeout { session_id, .. }
            | Self::PlanExit { session_id, .. }
            | Self::PullRequestCandidate { session_id, .. }
            | Self::BranchPushed { session_id, .. }
            | Self::ArtifactLinks { session_id, .. }
            | Self::ArtifactPublishedWithoutLink { session_id, .. }
            | Self::AgentStartRefused { session_id, .. }
            | Self::AgentNeverStarted { session_id, .. }
            | Self::AgentAbsent { session_id, .. }
            | Self::LaunchEndedBeforeAgentRan { session_id, .. }
            | Self::LaunchEndedAgentUnseen { session_id, .. } => Some(session_id),
            _ => None,
        }
    }
}

type Listener = Rc<dyn Fn(&ManagerEvent)>;

struct Entry {
    number: u64,
    kind: EventKind,
    listener: Listener,
}

#[derive(Default)]
struct Listeners {
    so_far: Cell<u64>,
    entries: RefCell<Vec<Entry>>,
}

/// The listeners of one manager.
#[derive(Default)]
pub struct Events(Rc<Listeners>);

/// Ends the listening when it is dropped.
#[must_use = "the listener is removed when this is dropped"]
pub struct Subscription {
    number: u64,
    listeners: Weak<Listeners>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let Some(listeners) = self.listeners.upgrade() else {
            return;
        };
        let mut entries = listeners.entries.borrow_mut();
        let removed = entries
            .iter()
            .position(|entry| entry.number == self.number)
            .map(|index| entries.remove(index));
        // What the listener held is dropped only after the list is free again.
        drop(entries);
        drop(removed);
    }
}

impl Events {
    /// `on(kind, listener)`
    pub fn on(&self, kind: EventKind, listener: impl Fn(&ManagerEvent) + 'static) -> Subscription {
        let number = self.0.so_far.get();
        self.0.so_far.set(number + 1);
        self.0.entries.borrow_mut().push(Entry {
            number,
            kind,
            listener: Rc::new(listener),
        });
        Subscription {
            number,
            listeners: Rc::downgrade(&self.0),
        }
    }

    /// `emit`: tells everybody who listened when it was called, also one that another listener removes
    /// meanwhile. Whether there was anybody.
    pub fn emit(&self, event: &ManagerEvent) -> bool {
        let kind = event.kind();
        let listeners: Vec<Listener> = self
            .0
            .entries
            .borrow()
            .iter()
            .filter(|entry| entry.kind == kind)
            .map(|entry| entry.listener.clone())
            .collect();
        for listener in &listeners {
            listener(event);
        }
        !listeners.is_empty()
    }

    #[must_use]
    pub fn listener_count(&self) -> usize {
        self.0.entries.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran() -> ManagerEvent {
        ManagerEvent::AgentRan {
            session_id: "one".to_owned(),
        }
    }

    #[test]
    fn tells_only_those_who_asked_for_the_kind() {
        let events = Events::default();
        let heard = Rc::new(Cell::new(0));
        let count = heard.clone();
        let listening = events.on(EventKind::AgentRan, move |_| count.set(count.get() + 1));
        let exit = ManagerEvent::Exit {
            session_id: "one".to_owned(),
            exit_code: 0,
            intentional: false,
        };
        assert!(!events.emit(&exit));
        assert!(events.emit(&ran()));
        drop(listening);
        assert!(!events.emit(&ran()));
        assert_eq!(heard.get(), 1);
    }

    /// Node copies the list before it calls anybody.
    #[test]
    fn a_listener_can_remove_and_add_listeners_while_it_runs() {
        let events = Rc::new(Events::default());
        let heard: Rc<RefCell<Vec<&str>>> = Rc::default();
        let second: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let late: Rc<RefCell<Vec<Subscription>>> = Rc::default();
        let (log, to_remove, added, source) = (
            heard.clone(),
            second.clone(),
            late.clone(),
            Rc::downgrade(&events),
        );
        let _first = events.on(EventKind::AgentRan, move |_| {
            log.borrow_mut().push("first");
            to_remove.take();
            let log = log.clone();
            let listening = source
                .upgrade()
                .unwrap()
                .on(EventKind::AgentRan, move |_| log.borrow_mut().push("late"));
            added.borrow_mut().push(listening);
        });
        let log = heard.clone();
        *second.borrow_mut() = Some(events.on(EventKind::AgentRan, move |_| {
            log.borrow_mut().push("second")
        }));
        events.emit(&ran());
        assert_eq!(heard.take(), ["first", "second"]);
        events.emit(&ran());
        assert_eq!(heard.take(), ["first", "late"]);
    }
}
