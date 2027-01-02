//! The agents of this computer work on while an update replaces the app. The version that ends leaves them in the terminal
//! host with a note, and the next one takes them over before it answers its first message.
//!
//! Their rows are written as at every end of the app. So a next version that cannot take them over resumes them as after
//! any other start, and that is what happens when anything goes wrong here.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kangentic_agent_bridge::BridgedAgents;
use kangentic_database::Stamps;
use kangentic_db_repositories::{SessionRepository, TaskRepository};
use kangentic_mcp_server::EarlierServer;
use kangentic_pty_host::host_link::handover::{
    LastNumbers, LeaveHost, WaitingHost, take_over_waiting_host,
};
use kangentic_pty_host::host_transport::UtilityHostTransport;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::McpRelayServer;
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::manager::{HandedOverSession, SessionManager, TakenOver};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::{SuspendedBy, TaskUpdateInput};
use kangentic_transition_engine::sessions::session_lifecycle::SessionRows;
use kangentic_transition_engine::transition_engine::LaunchAgent as _;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Databases;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};

use crate::agent::may_start::MayStart;

/// How long the host waits for the next version. An installer waits twice 30 s for what still runs, and then it copies.
const NEXT_VERSION_COMES_WITHIN: Duration = Duration::from_secs(180);

/// Where the agents find the tool server. Each of them was started with this address and its token.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolServerPlace {
    base_url: String,
    token: String,
}

/// What one version tells the next. It stays in the memory of the host. It has no `Debug`, because of the token and of what
/// the user has typed.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// `None` when no tool server ran.
    tool_server: Option<ToolServerPlace>,
    sessions: Vec<HandedOverSession>,
}

/// The agents of this version, from the moment that it lets go of them.
pub struct LeavesAgents {
    tool_server: Option<ToolServerPlace>,
}

impl LeavesAgents {
    /// Lets go of the agents that can work on. `None` when there are none, or when the host does not keep them.
    pub async fn begin(
        manager: &Rc<SessionManager>,
        tool_server: Option<McpRelayServer>,
    ) -> Option<Self> {
        let tool_server = tool_server
            .map(|McpRelayServer { base_url, token }| ToolServerPlace { base_url, token });
        manager
            .begin_leaving()
            .await
            .then_some(Self { tool_server })
    }

    /// The last thing that this version does, once all else has ended. Agents that the host does not keep end in order.
    pub async fn leave(self, manager: &SessionManager, host: &UtilityHostTransport) {
        let agents = manager.leaving_agents();
        let count = agents.sessions.len();
        let note = Note {
            tool_server: self.tool_server,
            sessions: agents.sessions,
        };
        let left = match to_raw_value(&note) {
            Ok(note) => {
                let left = host.leave(LeaveHost {
                    note,
                    ends: agents.ends,
                    wait_ms: NEXT_VERSION_COMES_WITHIN.as_secs() * 1000,
                });
                left.await.map_err(|error| error.to_string())
            }
            Err(error) => Err(error.to_string()),
        };
        match left {
            Ok(()) => tracing::info!("[update] {count} agent(s) work on while the app is replaced"),
            Err(why) => {
                tracing::warn!("[update] {count} agent(s) end with this version: {why}");
                manager.end_leaving().await;
            }
        }
    }
}

/// The agents of the version before this one. They wait in their host.
pub struct Earlier {
    pub host: WaitingHost,
    pub note: Note,
}

impl Earlier {
    /// Asks for them, which at an ordinary start is one connection that nobody takes. Call it before anything can start an
    /// agent. Where none may be started, there are none.
    pub async fn find(guard: &RunGuard) -> Option<Self> {
        MayStart::of_core(guard)?;
        let read = |note: &RawValue| serde_json::from_str(note.get()).ok();
        let (host, note) = take_over_waiting_host(guard, read).await?;
        Some(Self { host, note })
    }
}

impl Note {
    /// Has the manager know the agents before the host tells anything of them, and before a task can start another one.
    /// `last` are the numbers that the earlier version has given.
    pub fn hold(self, last: LastNumbers, manager: &SessionManager) -> ToTakeOver {
        let rows = self.sessions.iter().map(KeptRow::of).collect();
        manager.hold_kept(last, self.sessions);
        ToTakeOver {
            tool_server: self.tool_server,
            rows,
        }
    }
}

/// The agents that the manager knows and does not show yet.
pub struct ToTakeOver {
    tool_server: Option<ToolServerPlace>,
    rows: Vec<KeptRow>,
}

impl ToTakeOver {
    /// Goes on with them. `server_again` starts the tool server in the place of the earlier one, and answers whether it is
    /// there. Without it the agents would work on without their tools, so then they end and are resumed.
    pub async fn take_over(
        self,
        manager: &Rc<SessionManager>,
        agents: BridgedAgents,
        (databases, stamps): (&dyn Databases, &dyn Stamps),
        server_again: impl AsyncFnOnce(EarlierServer) -> bool,
    ) {
        let since = Instant::now();
        let has_tools = match &self.tool_server {
            Some(place) => match EarlierServer::read(&place.base_url, &place.token) {
                Some(earlier) => server_again(earlier).await,
                None => false,
            },
            None => true,
        };
        // Before the manager shows them, so that what it tells of one finds the row of a session that runs.
        let running: HashSet<String> = self
            .rows
            .iter()
            .filter(|row| has_tools && row.is_running_again(databases, stamps))
            .map(|row| row.session_id.clone())
            .collect();
        let of_running = running.clone();
        let taking = manager.take_over_kept(move |kept| {
            of_running.get(&kept.terminal.session_id)?;
            let agent = agents.find(kept.input.agent_name.as_deref()?)?;
            Some((agents.as_session_agent())(agent.parser()) as Rc<dyn SessionAgent>)
        });
        let TakenOver { sessions, ended } = taking.await;
        for row in self
            .rows
            .iter()
            .filter(|row| running.contains(&row.session_id) && ended.contains(&row.session_id))
        {
            row.is_paused_again(databases, stamps);
        }
        tracing::info!(
            "[update] {} agent(s) of the earlier version work on here, and {} ended, after {} ms",
            sessions.len(),
            ended.len(),
            since.elapsed().as_millis()
        );
    }
}

/// Where a session has its row.
struct KeptRow {
    project_id: String,
    task_id: String,
    session_id: String,
}

impl KeptRow {
    fn of(session: &HandedOverSession) -> Self {
        Self {
            project_id: session.input.project_id.clone(),
            task_id: session.input.task_id.clone(),
            session_id: session.terminal.session_id.clone(),
        }
    }

    /// Takes back what the end of the earlier version has written. Answers whether the session has a row that runs now.
    fn is_running_again(&self, databases: &dyn Databases, stamps: &dyn Stamps) -> bool {
        let written = self.write(databases, |database| {
            let sessions = SessionRepository::new(database, stamps);
            let Some(record) = sessions.find_by_any_id(&self.session_id)? else {
                return Ok(false);
            };
            if !sessions.mark_running_again(&record.id)? {
                return Ok(false);
            }
            self.set_session_of_task(database, stamps, Some(&self.session_id))?;
            Ok(true)
        });
        written.unwrap_or(false)
    }

    /// Its agent ended after all. So the row says again what the earlier version has written.
    fn is_paused_again(&self, databases: &dyn Databases, stamps: &dyn Stamps) {
        self.write(databases, |database| {
            let sessions = SessionRepository::new(database, stamps);
            if let Some(record) = sessions.find_by_any_id(&self.session_id)? {
                let rows = SessionRows {
                    sessions: &sessions,
                    stamps,
                };
                rows.mark_suspended(&record.id, SuspendedBy::System)?;
            }
            self.set_session_of_task(database, stamps, None)
        });
    }

    fn set_session_of_task(
        &self,
        database: &Connection,
        stamps: &dyn Stamps,
        session_id: Option<&str>,
    ) -> Result<(), WorkflowError> {
        let change = TaskUpdateInput {
            session_id: Some(session_id.map(str::to_owned)),
            ..TaskUpdateInput::no_change(&self.task_id)
        };
        TaskRepository::new(database, stamps).update(change)?;
        Ok(())
    }

    fn write<T>(
        &self,
        databases: &dyn Databases,
        change: impl FnOnce(&Connection) -> Result<T, WorkflowError>,
    ) -> Option<T> {
        let written = databases
            .get(&self.project_id)
            .and_then(|database| change(&database));
        written
            .inspect_err(|error| {
                tracing::error!(
                    "[update] the row of a session that worked on was not written: {error}"
                );
            })
            .ok()
    }
}

#[cfg(test)]
mod tests;
