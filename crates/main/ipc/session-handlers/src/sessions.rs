//! `sessions.ts`: the messages about sessions, and what the app does when a session tells something.
//!
//! [`AppSessions`] has the methods of the messages, and hears the session manager once [`AppSessions::listen`] is
//! called. What each file adds to it is one subject. The original has a listener for each subject, and here one
//! [`AppSessions::hear`] goes through them in the order the original registers them in.
//!
//! **Messages without a method**, because each hands what it gets to one function that is on `main`:
//!
//! | `IPC` | Answered by |
//! | --- | --- |
//! | `SESSION_RESIZE`, `SESSION_RESET_TERMINAL`, `SESSION_LIST`, `SESSION_GET_FIRST_OUTPUT` | `SessionManager` |
//! | `SESSION_OPEN_HISTORY_VIEW`, `SESSION_CLOSE_HISTORY_VIEW` | `SessionManager` |
//! | `SESSION_GET_ACTIVITY_REASON`, `SESSION_GET_ACTIVITY_STATS`, `SESSION_GET_EVENTS` | `SessionManager` |
//! | `SESSION_GET_TOOL_BREAKDOWN`, `SESSION_NOTIFY_USER_INTERRUPT` | `SessionManager` |
//! | `SESSION_COPY_FILE_TO_HOST` | `kangentic_ipc_task_lifecycle`' `SessionFiles` |
//! | `SESSION_GET_TASK_REPORT`, `SESSION_GET_TASK_ROUTE`, `SESSION_GET_TASK_LAST_MESSAGE` | its `TaskReports` |
//! | `TASK_PR_CHECKS`, `TASK_PR_SEND_CHECKS` | `kangentic_pr`' `PrLinks` and `AgentDelivery` |
//! | `TASK_CHANGES_COMMENT` | `kangentic_automations`' `ChangesComments`, with the project of `ProjectRepos::context` |
//! | `TASK_SEND_BOARD_PROMPT` | the core, with `resolve_saved_prompt_message` of `kangentic_agent_launch` |

mod exit;
mod failed_launch;
mod idle;
pub mod in_app;
mod messages;
mod pages;
pub mod parts;
mod plan_exit;
mod pull_requests;
mod pushes;
mod queue;
mod started;
pub mod tasks_in_app;
pub mod trail;

use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_pty_sessions::events::{EventKind, Events, ManagerEvent, Subscription};
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_workflows::agent::agent_app::Settings;

use crate::app::{
    AppState, Background, FixedTags, ProjectRepos, Reports, TaskLocks, TaskWriteAnnouncer,
};
use parts::{
    ArtifactNews, IdleTasks, KeptOfSessions, LaunchAccounts, LinkPaths, LiveSessions,
    MessageTrails, OwnCalls, PagePorts, QueueReads, ResumeMissMarks, RunMetrics, RunningResumes,
    SessionCounts, SessionPullRequests, SessionWindows, StartNotices, StartedAgents, TaskMoves,
    TaskPauses, TaskResumes, TaskSessionRefs, WorkflowRefresh,
};

pub use messages::{
    mark_own_call_idle, resolve_task_pull_request, summaries_of_project, summary_of_task,
};

/// The rest of the app, as the messages about sessions need it.
#[derive(Clone)]
pub struct SessionParts {
    pub sessions: Rc<dyn LiveSessions>,
    pub repos: ProjectRepos,
    pub windows: Rc<dyn SessionWindows>,
    pub ports: Rc<dyn PagePorts>,
    pub locks: Rc<dyn TaskLocks>,
    pub pauses: Rc<dyn TaskPauses>,
    pub resumes: Rc<dyn TaskResumes>,
    pub running_resumes: Rc<dyn RunningResumes>,
    pub session_refs: Rc<dyn TaskSessionRefs>,
    pub moves: Rc<dyn TaskMoves>,
    pub kept: Rc<dyn KeptOfSessions>,
    pub own_calls: Rc<dyn OwnCalls>,
    pub metrics: Rc<dyn RunMetrics>,
    pub pull_requests: Rc<dyn SessionPullRequests>,
    pub counts: Rc<dyn SessionCounts>,
    pub agents: Rc<dyn StartedAgents>,
    pub notices: Rc<dyn StartNotices>,
    pub accounts: Rc<dyn LaunchAccounts>,
    pub resume_misses: Rc<dyn ResumeMissMarks>,
    pub idle_tasks: Rc<dyn IdleTasks>,
    pub queue: Rc<dyn QueueReads>,
    pub links: Rc<dyn LinkPaths>,
    pub trails: Rc<dyn MessageTrails>,
    pub artifacts: Rc<dyn ArtifactNews>,
    pub workflows: Rc<dyn WorkflowRefresh>,
    pub profiles: Rc<dyn BoardProfileList>,
    pub settings: Rc<dyn Settings>,
    pub browser: Rc<dyn BrowserHolds>,
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub announcer: TaskWriteAnnouncer,
    pub app: Rc<dyn AppState>,
    pub reports: Rc<dyn Reports>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

/// `registerSessionHandlers`
pub struct AppSessions {
    parts: SessionParts,
    pages: pages::WatchedPages,
    held_back: pushes::HeldBack,
    starts: started::Starts,
    queue_push: queue::QueuePush,
    /// The sessions whose pause after too long an idle time goes on.
    idle_pauses: RefCell<HashSet<String>>,
}

/// What the app hears of the session manager.
const HEARD: [EventKind; 24] = [
    EventKind::RendererPortsLost,
    EventKind::PtyResize,
    EventKind::FirstOutput,
    EventKind::Usage,
    EventKind::TranscriptPath,
    EventKind::ActivityReason,
    EventKind::Activity,
    EventKind::Event,
    EventKind::ArtifactLinks,
    EventKind::TurnEnded,
    EventKind::SessionChanged,
    EventKind::SessionRemoved,
    EventKind::QueueChanged,
    EventKind::IdleTimeout,
    EventKind::AgentSessionId,
    EventKind::LaunchEndedBeforeAgentRan,
    EventKind::LaunchEndedAgentUnseen,
    EventKind::AgentAbsent,
    EventKind::AgentNeverStarted,
    EventKind::AgentStartRefused,
    EventKind::Exit,
    EventKind::PullRequestCandidate,
    EventKind::BranchPushed,
    EventKind::PlanExit,
];

impl AppSessions {
    #[must_use]
    pub fn new(parts: SessionParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            pages: pages::WatchedPages::default(),
            held_back: pushes::HeldBack::default(),
            starts: started::Starts::default(),
            queue_push: queue::QueuePush::default(),
            idle_pauses: RefCell::default(),
        })
    }

    /// Hears the session manager until the answer is dropped.
    #[must_use]
    pub fn listen(self: &Rc<Self>, events: &Events) -> Vec<Subscription> {
        let listening = HEARD.iter().map(|kind| {
            let app = self.clone();
            events.on(*kind, move |event| app.hear(event))
        });
        listening.collect()
    }

    /// Something the session manager told.
    pub fn hear(self: &Rc<Self>, event: &ManagerEvent) {
        match event {
            ManagerEvent::RendererPortsLost { renderer_ids } => self.connect_again(renderer_ids),
            ManagerEvent::PtyResize {
                session_id,
                grid,
                origin,
            } => self.resized(session_id, *grid, *origin),
            ManagerEvent::FirstOutput { session_id } => self.printed_first(session_id),
            ManagerEvent::Usage { session_id, usage } => self.used(session_id, usage),
            ManagerEvent::TranscriptPath { session_id, path } => {
                self.parts.kept.path_of_hook(session_id, path);
            }
            ManagerEvent::ActivityReason {
                session_id,
                activity,
                reason,
            } => self.reason_changed(session_id, *activity, reason),
            ManagerEvent::Activity {
                session_id,
                activity,
                reason,
            } => self.activity_changed(session_id, *activity, reason.as_ref()),
            ManagerEvent::Event { session_id, event } => {
                self.push_event(session_id, event);
                self.parts.trails.event(session_id, &event.r#type);
            }
            ManagerEvent::ArtifactLinks {
                session_id,
                urls,
                title,
            } => self
                .parts
                .artifacts
                .published(session_id, urls, title.as_deref()),
            ManagerEvent::TurnEnded(turn) => {
                let artifacts = &self.parts.artifacts;
                self.spawn(artifacts.turn_ended(&turn.session_id, &turn.task_id, &turn.project_id));
            }
            ManagerEvent::SessionChanged {
                session_id,
                session,
            } => {
                self.parts.trails.session_changed(session_id);
                self.session_changed(session_id, session);
                self.push_queue_soon();
                self.parts.workflows.session_changed(session_id, session);
            }
            ManagerEvent::SessionRemoved {
                session_id,
                session,
            } => {
                self.parts.trails.session_removed(session_id);
                self.session_removed(session_id, session);
                self.push_queue_soon();
                self.parts.workflows.session_removed(session_id, session);
            }
            ManagerEvent::QueueChanged => self.push_queue_soon(),
            ManagerEvent::IdleTimeout {
                session_id,
                task_id,
                minutes,
            } => self.idled(session_id, task_id, *minutes),
            ManagerEvent::AgentSessionId {
                session_id,
                task_id,
                project_id,
                agent_session_id,
            } => {
                self.parts
                    .trails
                    .agent_session_id(session_id, agent_session_id);
                self.agent_named_itself(session_id, task_id, project_id, agent_session_id);
            }
            ManagerEvent::LaunchEndedBeforeAgentRan {
                session_id,
                project_id,
                task_id,
            } => self.ended_before_agent_ran(session_id, project_id, task_id),
            ManagerEvent::LaunchEndedAgentUnseen {
                session_id,
                project_id,
                task_id,
            } => self.ended_with_agent_unseen(session_id, project_id, task_id),
            ManagerEvent::AgentAbsent {
                session_id,
                session,
            } => self.agent_absent(session_id, session),
            ManagerEvent::AgentNeverStarted {
                session_id,
                session,
            } => {
                self.agent_never_started(session_id, session);
            }
            ManagerEvent::AgentStartRefused {
                session_id,
                session,
                refused,
            } => self.start_refused(session_id, session, refused),
            ManagerEvent::Exit {
                session_id,
                exit_code,
                intentional,
            } => self.exited(session_id, *exit_code, *intentional),
            ManagerEvent::PullRequestCandidate {
                session_id,
                scrollback,
            } => self.pull_request_named(session_id, scrollback),
            ManagerEvent::BranchPushed { session_id, branch } => {
                self.branch_pushed(session_id, branch)
            }
            ManagerEvent::PlanExit { session_id } => self.plan_exited(session_id),
            _ => {}
        }
    }

    fn spawn(&self, work: impl Future<Output = ()> + 'static) {
        let work: LocalBoxFuture<'static, ()> = Box::pin(work);
        self.parts.background.spawn(work);
    }

    /// `sessionHandlersReporter.report(error, { tags: { stage } })`
    fn report(&self, stage: &'static str, error: &(dyn Error + 'static)) {
        self.report_with(stage, error, &[]);
    }

    fn report_with(
        &self,
        stage: &'static str,
        error: &(dyn Error + 'static),
        detail_tags: FixedTags<'_>,
    ) {
        let tags = [("stage", stage)];
        self.parts
            .reports
            .report("session_handlers", error, &tags, detail_tags);
    }

    /// The project a page names, or else the one that is open.
    fn project(&self, named: Option<&str>) -> Option<String> {
        let project_id = named
            .map(str::to_owned)
            .or_else(|| self.parts.repos.open.id());
        project_id.filter(|id| !id.is_empty())
    }

    /// `getSessionProjectId`, for a session that has one.
    fn project_of(&self, session_id: &str) -> Option<String> {
        let project_id = self.parts.sessions.project_of(session_id);
        project_id.filter(|id| !id.is_empty())
    }
}

impl fmt::Debug for SessionParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppSessions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppSessions")
            .finish_non_exhaustive()
    }
}
