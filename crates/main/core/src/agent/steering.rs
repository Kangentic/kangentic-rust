//! What an agent reaches another agent with, through the tool server: `McpSteeringContext`. Only where `may_start.rs`
//! lets agents start.
//!
//! The rules are in `kangentic-agent-mcp-http` and `kangentic-startup`. The tools ask from threads of their own, and the
//! answers are on the desk's.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use kangentic_activity_tracking::BackgroundShellServiceOutcome;
use kangentic_agent_core::server::{LiveApp, ServerSessions};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::caller_task::CallerSessions;
use kangentic_agent_mcp_http::tools::agent_sessions::{AgentSessions, SessionChange};
use kangentic_agent_mcp_http::tools::background_shell_tools::BackgroundShellSessions;
use kangentic_agent_mcp_http::tools::session_send::MessagePaste;
use kangentic_agent_mcp_http::tools::shell_pane_tools::ShellPanes;
use kangentic_agent_mcp_http::tools::steering_tools::DesignAgent;
use kangentic_automations::turn_end::turn_app::PasteOptions;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_task_handlers::sessions::session_resume_for_agent::{
    AgentResumeParts, ResumesForAgents,
};
use kangentic_pty_lifecycle::main_thread::TokioTasks;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshotRecentTransition, Number, ShellPaneOwner,
};
use kangentic_startup::running::tasks_of_app::{TaskParts, tasks_of_app};
use kangentic_startup::running::tool_server::AgentToolServer;
use tokio::sync::broadcast;

use super::spawns::LiveStarts;
use super::turn_ends::TurnEndSide;
use crate::artifacts::design_agents::DesignAgentSide;
use crate::artifacts::design_app::DesignApp;
use crate::desk::Desk;
use crate::ipc::session_messages::{resumes, task_sessions};
use crate::pty::live::LiveAgents;
use crate::shared::{OnTheDesk, Shared};
use crate::transition_engine::parts::Sides;
use kangentic_pty_session_access::sessions::SessionsAfar;

/// How many events a wait may be behind. One that is further behind looks at the session itself.
const CHANGES_KEPT: usize = 1024;

/// The sessions, as the tools ask them.
struct SteeredSessions {
    sessions: SessionsAfar,
    changes: broadcast::Sender<SessionChange>,
}

fn closing() -> ToolError {
    ToolError::refused("Kangentic is closing.".to_owned())
}

impl CallerSessions for SteeredSessions {
    fn task_of(&self, session_id: &str) -> Option<String> {
        self.sessions.of(session_id, |manager, id| {
            manager.sessions().session_task_id(id)
        })
    }

    fn command_terminal_slot(&self, session_id: &str) -> Option<String> {
        self.sessions
            .of(session_id, |manager, id| manager.command_terminal_slot(id))
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.sessions
            .of(session_id, |manager, id| manager.design_agent_for(id))
    }

    fn command_terminal_name(&self, project_id: &str, slot: &str) -> Option<String> {
        let slot = slot.to_owned();
        self.sessions.of(project_id, move |manager, project_id| {
            manager.command_terminal_name(project_id, &slot)
        })
    }
}

impl AgentSessions for SteeredSessions {
    fn is_writable(&self, session_id: &str) -> bool {
        let is_writable = self
            .sessions
            .of(session_id, |manager, id| Some(manager.is_writable(id)));
        is_writable.unwrap_or_default()
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.sessions
            .of(session_id, |manager, id| manager.shown_activity(id))
    }

    fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        self.sessions
            .of(session_id, |manager, id| manager.automated_keys_blocker(id))
    }

    fn live_session_of_task(&self, task_id: &str) -> Option<String> {
        self.sessions.of(task_id, |manager, id| {
            Some(manager.find_live_session_by_task_id(id)?.id)
        })
    }

    fn project_of(&self, session_id: &str) -> Option<String> {
        self.sessions.of(session_id, |manager, id| {
            manager.sessions().session_project_id(id)
        })
    }

    fn recent_transitions(&self, session_id: &str) -> Vec<ActivityStatsSnapshotRecentTransition> {
        let transitions = self.sessions.of(session_id, |manager, id| {
            let snapshot = manager.telemetry().activity_stats_snapshot(id)?;
            Some(
                snapshot
                    .recent_transitions
                    .iter()
                    .map(|transition| (**transition).clone())
                    .collect(),
            )
        });
        transitions.unwrap_or_default()
    }

    fn changes(&self) -> broadcast::Receiver<SessionChange> {
        self.changes.subscribe()
    }
}

impl BackgroundShellSessions for SteeredSessions {
    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        let shell_ids = shell_ids.to_vec();
        self.sessions.of(session_id, move |manager, id| {
            manager.mark_background_shells_as_services(id, &shell_ids)
        })
    }

    fn reports_background_commands(&self, session_id: &str) -> bool {
        let reports = self.sessions.of(session_id, |manager, id| {
            Some(manager.reports_background_commands(id))
        });
        reports.unwrap_or_default()
    }
}

impl ShellPanes for SteeredSessions {
    fn find_live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<String> {
        let owner = owner.clone();
        self.sessions.of(project_id, move |manager, project_id| {
            Some(manager.live_shell_pane(project_id, &owner)?.id)
        })
    }

    fn raw_scrollback(
        &self,
        session_id: &str,
        tail_chars: usize,
    ) -> BoxFuture<'static, Result<String, ToolError>> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let id = session_id.to_owned();
        self.sessions.0.tell(move |manager| {
            #[expect(clippy::cast_precision_loss, reason = "a length far below 2^53")]
            let asked = manager.raw_scrollback(&id, Some(Number::new(tail_chars as f64)));
            tokio::task::spawn_local(async move {
                let read = asked.await.map_err(|error| ToolError(caught(&error)));
                // Nobody waits any more when this fails.
                let _ = answer.send(read);
            });
        });
        Box::pin(async move { answered.await.unwrap_or_else(|_| Err(closing())) })
    }
}

impl ServerSessions for SteeredSessions {
    fn command_cwd(&self, session_id: &str) -> Option<String> {
        self.sessions
            .of(session_id, |manager, id| manager.command_cwd(id))
    }
}

/// `terminalSubmit.submitContent`, for a message from one agent to another.
struct ToolPaste(DesignApp);

impl MessagePaste for ToolPaste {
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        clearance: Option<Duration>,
        entered: Box<dyn FnOnce() + Send>,
    ) -> BoxFuture<'static, Result<(), ToolError>> {
        let (session_id, text) = (session_id.to_owned(), text.to_owned());
        let pasting = self.0.later(move |desk| {
            let options = PasteOptions {
                source: "mcp".to_owned(),
                automated: true,
                clearance_timeout_ms: clearance.map(|wait| wait.as_secs_f64() * 1000.0),
                on_entered: Some(entered),
                ..PasteOptions::default()
            };
            let submitting = desk.paste.submit(&session_id, &text, options);
            submitting
                .map(|pasted| pasted.map_err(|error| ToolError(caught(&*error))))
                .boxed_local()
        });
        Box::pin(async move { pasting.await.unwrap_or_else(|| Err(closing())) })
    }
}

/// What [`SteeringSide::new`] is made of.
pub struct SteeringFrom<'a> {
    pub live: &'a LiveAgents,
    pub started: &'a LiveStarts,
    pub sides: &'a Sides<'a>,
    pub designs: &'a DesignAgentSide,
    pub design_agent: Arc<dyn DesignAgent>,
    pub turn_ends: &'a TurnEndSide,
}

/// The one of the core.
#[derive(Clone)]
pub struct SteeringSide {
    pub app: LiveApp,
    changes: broadcast::Sender<SessionChange>,
    /// The tools hold only a weak hand on these.
    parts: Rc<TaskParts>,
    manager: Rc<SessionManager>,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

impl SteeringSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn new(desk: &Desk, shared: &Shared, from: &SteeringFrom<'_>) -> Self {
        let (tasks, landing) = tasks_of_app();
        let references = task_sessions(shared, &from.sides.board.settings.reconcile);
        let resumes = ResumesForAgents::new(AgentResumeParts {
            resumes: resumes(shared, from.sides.starts, from.started, references),
            sessions: Rc::clone(&shared.agents.sessions),
            workflows: Rc::new(shared.workflows.clone()),
            owners: Rc::clone(&from.turn_ends.owner) as _,
            app: Rc::new(shared.running.clone()),
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
        });
        let parts = Rc::new(TaskParts {
            held: Rc::new(Rc::clone(&shared.messaging.held)),
            resumes: Rc::new(resumes),
        });
        landing.serve(Rc::new(TokioTasks), &parts);

        let (changes, _) = broadcast::channel(CHANGES_KEPT);
        let tasks = Arc::new(tasks);
        let app = LiveApp {
            sessions: Arc::new(SteeredSessions {
                sessions: from.live.afar.clone(),
                changes: changes.clone(),
            }),
            paste: Arc::new(ToolPaste(from.designs.app.clone())),
            held: tasks.clone(),
            resumes: tasks,
            design_agent: Arc::clone(&from.design_agent),
        };
        Self {
            app,
            changes,
            parts,
            manager: Rc::clone(&from.live.side.manager),
            heard: Rc::default(),
        }
    }

    /// Tells the messages that wait of each change first, and then whoever waits for a turn.
    pub fn hear(&self, server: &Rc<AgentToolServer>) {
        let events = self.manager.events();
        let kinds = [
            EventKind::Activity,
            EventKind::Exit,
            EventKind::SessionRemoved,
        ];
        let hear = |kind| {
            let (changes, server) = (self.changes.clone(), Rc::downgrade(server));
            events.on(kind, move |event| {
                let sends = server.upgrade().and_then(|server| server.sends());
                let (session_id, activity) = match event {
                    ManagerEvent::Activity {
                        session_id,
                        activity,
                        ..
                    } => {
                        if let Some(sends) = sends {
                            sends.on_activity(session_id, Some(*activity));
                        }
                        (session_id, Some(*activity))
                    }
                    ManagerEvent::Exit { session_id, .. } => {
                        if let Some(sends) = sends {
                            sends.on_exit(session_id);
                        }
                        (session_id, None)
                    }
                    ManagerEvent::SessionRemoved { session_id, .. } => (session_id, None),
                    _ => return,
                };
                // Nobody waits when this fails.
                let _ = changes.send(SessionChange {
                    session_id: Arc::from(session_id.as_str()),
                    activity,
                });
            })
        };
        self.heard.borrow_mut().extend(kinds.into_iter().map(hear));
    }

    /// Stops hearing, and lets go of what the tools ask.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (heard, parts) = (Rc::clone(&self.heard), Rc::clone(&self.parts));
        move || {
            drop(heard.take());
            drop(parts);
        }
    }
}
