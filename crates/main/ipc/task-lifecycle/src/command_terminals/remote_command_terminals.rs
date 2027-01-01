//! `remote-command-terminals.ts`: the Command Terminals that keep running on a host while the app is closed. Each
//! has a row with its place, until the host says that it is gone.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use indexmap::IndexSet;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{shell_for_target, to_stored_cli_target};
use kangentic_db_repositories::{RemoteCommandTerminalRecord, RemoteCommandTerminalRepository};
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::hosting::remote_hosting::RemoteHosting;
use kangentic_remote_hosts::report::ReportSource;
use kangentic_remote_hosts::sessions::remote_launch::{LaunchAgent, RemoteLaunch};
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_shared_domain::command_terminal::is_command_terminal_slot_id;
use kangentic_shared_types::{
    LaunchStartPath, Number, Project, Session, SpawnSessionInput, SpawnSessionInputRestoredGrid,
    SshHostConnectionState,
};
use kangentic_transition_engine::sessions::session_paths::session_output_paths;
use kangentic_workflows::agent::agent_app::Background;

use crate::app::{AgentSessionReport, Agents, AppState, Failure, Reports, Sessions};
use crate::command_terminals::command_terminal_history::CommandTerminalHistory;
use crate::detach;
use crate::projects::project_repos::ProjectRepos;

/// The hosts, as far as their Command Terminals ask them.
pub trait TerminalHosts {
    /// `remoteHosting.status.get(hostId).state === 'connected'`. False until the hosts are set up.
    fn is_connected(&self, host_id: &str) -> bool;

    /// `hostService.snapshot(hostId)`: the sessions the host has.
    fn sessions(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, HostError>>;

    /// `resolveRemoteLaunch`
    fn resolve_launch<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: LaunchAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<RemoteLaunch>, HostError>>;
}

impl TerminalHosts for RemoteHosting {
    fn is_connected(&self, host_id: &str) -> bool {
        let status = self.status.get(host_id);
        status.is_some_and(|status| status.state == SshHostConnectionState::Connected)
    }

    fn sessions(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, HostError>> {
        let snapshot = self.service.snapshot(host_id);
        Box::pin(async { Ok(snapshot.await?.sessions) })
    }

    fn resolve_launch<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: LaunchAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<RemoteLaunch>, HostError>> {
        Box::pin(self.launches.resolve(Some(project_path), cwd, agent))
    }
}

/// `sessionManager`, for a Command Terminal that comes back.
pub trait TerminalSessions: Sessions {
    /// `adoptRemoteSession`: `None` when the terminal could not be taken back.
    fn adopt_remote_session(
        &self,
        request: SpawnRequest,
    ) -> LocalBoxFuture<'static, Result<Option<Session>, Failure>>;

    /// `renameCommandTerminal`
    fn rename_command_terminal(&self, session_id: &str, name: Option<&str>);

    /// `setCommandTerminalLabel`
    fn set_command_terminal_label(&self, session_id: &str, label: &str);

    /// Emits `agent-session-id`.
    fn announce_agent_session_id(&self, report: AgentSessionReport<'_>);
}

type Launching = Rc<RefCell<HashSet<String>>>;

/// The start of a Command Terminal, until this is dropped. No recovery touches its row meanwhile.
#[must_use]
#[derive(Debug)]
pub struct TerminalLaunch {
    launching: Launching,
    session_id: String,
}

impl Drop for TerminalLaunch {
    fn drop(&mut self) {
        self.launching.borrow_mut().remove(&self.session_id);
    }
}

type Recovery = Shared<LocalBoxFuture<'static, ()>>;

/// What [`RemoteCommandTerminals`] is made of.
#[derive(Clone)]
pub struct RemoteCommandTerminalParts {
    pub repos: ProjectRepos,
    pub hosts: Rc<dyn TerminalHosts>,
    pub sessions: Rc<dyn TerminalSessions>,
    pub agents: Rc<dyn Agents>,
    pub history: Rc<CommandTerminalHistory>,
    pub app: Rc<dyn AppState>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
    pub platform: Platform,
}

/// The app has one.
pub struct RemoteCommandTerminals {
    parts: RemoteCommandTerminalParts,
    /// The sessions whose start is not over.
    launching: Launching,
    /// By project.
    recoveries: RefCell<HashMap<String, Recovery>>,
}

/// `Boolean(value)` of a text that may be missing.
fn given(value: Option<&String>) -> Option<&String> {
    value.filter(|text| !text.is_empty())
}

impl RemoteCommandTerminals {
    #[must_use]
    pub fn new(parts: RemoteCommandTerminalParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            launching: Launching::default(),
            recoveries: RefCell::default(),
        })
    }

    /// `recordRemoteCommandTerminal`. `None` for a terminal of this computer.
    ///
    /// # Errors
    /// When the start has no id, slot or agent, or the slot is taken.
    pub fn record(&self, input: &SpawnSessionInput) -> Result<Option<TerminalLaunch>, Failure> {
        let Some(remote) = &input.remote else {
            return Ok(None);
        };
        let slot = input
            .command_terminal_slot
            .as_ref()
            .and_then(Option::as_ref);
        let slot = slot.filter(|slot| is_command_terminal_slot_id(slot));
        let (Some(id), Some(slot), Some(agent_name)) = (
            given(input.id.as_ref()),
            slot,
            given(input.agent_name.as_ref()),
        ) else {
            return Err(
                "A remote Command Terminal needs a persistent session id, slot and agent.".into(),
            );
        };
        let grid = input.restored_grid.as_ref();
        let record = RemoteCommandTerminalRecord {
            session_id: id.clone(),
            host_id: remote.host_id.clone(),
            task_tag: input.task_id.clone(),
            slot: slot.clone(),
            cwd: input.cwd.clone(),
            host_cwd: remote.cwd.clone(),
            agent_name: agent_name.clone(),
            agent_session_id: input.agent_session_id.clone().flatten(),
            branch: input.command_terminal_branch.clone().flatten(),
            permission_mode: input.permission_mode.clone().flatten(),
            used: Number::from(u32::from(input.has_user_input == Some(true))),
            cols: grid.map(|grid| grid.cols).or(input.cols),
            rows: grid.map(|grid| grid.rows).or(input.rows),
        };
        let database = self.parts.repos.databases.get(&input.project_id)?;
        RemoteCommandTerminalRepository::new(&database).record(&record)?;
        self.launching.borrow_mut().insert(id.clone());
        Ok(Some(TerminalLaunch {
            launching: self.launching.clone(),
            session_id: id.clone(),
        }))
    }

    /// `isRemoteCommandTerminalLaunching`
    #[must_use]
    pub fn is_launching(&self, session_id: &str) -> bool {
        self.launching.borrow().contains(session_id)
    }

    /// `listRemoteCommandTerminals`. A project that has no database yet has none.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list(&self, project_id: &str) -> Result<Vec<RemoteCommandTerminalRecord>, Failure> {
        let Some(database) = self.parts.repos.databases.existing(project_id)? else {
            return Ok(Vec::new());
        };
        Ok(RemoteCommandTerminalRepository::new(&database).list()?)
    }

    /// `remoteCommandTerminalSlots`
    ///
    /// # Errors
    /// As [`list`](Self::list).
    pub fn slots(&self, project_id: &str) -> Result<IndexSet<String>, Failure> {
        let records = self.list(project_id)?.into_iter();
        Ok(records.map(|record| record.slot).collect())
    }

    /// `updateRemoteCommandTerminalConversation`
    ///
    /// # Errors
    /// As [`list`](Self::list).
    pub fn set_conversation(
        &self,
        project_id: &str,
        session_id: &str,
        agent_session_id: &str,
    ) -> Result<(), Failure> {
        if let Some(database) = self.parts.repos.databases.existing(project_id)? {
            RemoteCommandTerminalRepository::new(&database)
                .set_conversation(session_id, agent_session_id)?;
        }
        Ok(())
    }

    /// `endRemoteCommandTerminal`
    ///
    /// # Errors
    /// As [`list`](Self::list).
    pub fn end(&self, project_id: &str, session_id: &str) -> Result<(), Failure> {
        if let Some(database) = self.parts.repos.databases.existing(project_id)? {
            RemoteCommandTerminalRepository::new(&database).end(session_id)?;
        }
        Ok(())
    }

    /// The project's host, while it can be asked.
    fn reachable_host<'a>(&self, project: &'a Project) -> Option<&'a str> {
        let remote = project.remote.as_ref()?.as_ref()?;
        let host_id = given(Some(&remote.host_id))?;
        let can_ask = self.parts.hosts.is_connected(host_id) && !self.parts.app.is_shutting_down();
        can_ask.then_some(host_id)
    }

    fn report(&self, error: &Failure, stage: &str) {
        let source = ReportSource::Host.as_str();
        self.parts
            .reports
            .report(source, &**error, &[("stage", stage)], &[]);
    }

    /// `settleFailedRemoteCommandTerminal`: a start that got no answer keeps its row until the host says that the
    /// terminal is not there.
    pub async fn settle_failed(&self, project: &Project, session_id: &str) {
        let Some(host_id) = self.reachable_host(project) else {
            return;
        };
        let settling = async {
            let sessions = self.parts.hosts.sessions(host_id).await?;
            if find_alive(&sessions, session_id).is_none() {
                self.end(&project.id, session_id)?;
            }
            Ok::<_, Failure>(())
        };
        if let Err(error) = settling.await {
            self.report(&error, "command_terminal_settle");
        }
    }

    /// `recoverRemoteCommandTerminals`: takes the project's terminals back. It begins now, also when nobody waits
    /// for the answer, and who asks meanwhile gets the same one.
    pub fn recover(self: &Rc<Self>, project: &Project) -> LocalBoxFuture<'static, ()> {
        let Some(host_id) = self.reachable_host(project) else {
            return Box::pin(std::future::ready(()));
        };
        if let Some(recovery) = self.recoveries.borrow().get(&project.id) {
            return recovery.clone().boxed_local();
        }
        let (terminals, project, host_id) = (self.clone(), project.clone(), host_id.to_owned());
        let project_id = project.id.clone();
        let recovery = async move {
            if let Err(error) = terminals.take_back_all(&project, &host_id).await {
                terminals.report(&error, "command_terminal_recover");
            }
            terminals.recoveries.borrow_mut().remove(&project.id);
        };
        let recovery = recovery.boxed_local().shared();
        self.recoveries
            .borrow_mut()
            .insert(project_id, recovery.clone());
        detach(&*self.parts.background, recovery.clone());
        recovery.boxed_local()
    }

    async fn take_back_all(&self, project: &Project, host_id: &str) -> Result<(), Failure> {
        let mut records = self.list(&project.id)?;
        records.retain(|record| {
            record.host_id == host_id
                && !self.is_launching(&record.session_id)
                && self.parts.sessions.get(&record.session_id).is_none()
        });
        if records.is_empty() {
            return Ok(());
        }
        let sessions = self.parts.hosts.sessions(host_id).await?;
        for record in records {
            if self.parts.app.is_shutting_down() {
                return Ok(());
            }
            if let Err(error) = self.take_back(project, record, &sessions).await {
                self.report(&error, "command_terminal_adopt");
            }
        }
        Ok(())
    }

    /// The row goes when the terminal can never come back, because it holds a slot. It stays when the terminal may
    /// still run.
    async fn take_back(
        &self,
        project: &Project,
        record: RemoteCommandTerminalRecord,
        sessions: &[HelperSessionRecord],
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let session_id = record.session_id.clone();
        let end = || self.end(&project.id, &session_id);
        let conversation = given(record.agent_session_id.as_ref())
            .and_then(|agent_session_id| parts.history.find(&project.id, agent_session_id));
        let Some(running) = find_alive(sessions, &session_id) else {
            return end();
        };
        // It is another one's.
        if running.project_id != project.id || running.task_id.as_ref() != Some(&record.task_tag) {
            return Ok(());
        }
        let agent = parts.agents.get(&record.agent_name);
        let Some(agent) = agent.filter(|_| is_command_terminal_slot_id(&record.slot)) else {
            return end();
        };
        let launch_agent = LaunchAgent {
            display_name: agent.display_name(),
            remote_cli_name: agent.remote_cli_name(),
        };
        let launch = parts
            .hosts
            .resolve_launch(&project.path, &record.cwd, launch_agent)
            .await?;
        if parts.app.is_shutting_down() {
            return Ok(());
        }
        let launch = launch.filter(|launch| {
            launch.remote.host_id == record.host_id && launch.remote.cwd == record.host_cwd
        });
        let Some(launch) = launch else {
            return end();
        };

        let folder = [&record.cwd, ".kangentic", "sessions", &session_id];
        let paths = session_output_paths(parts.platform, &parts.platform.join(&folder));
        let known = conversation.as_ref();
        let cols = known.and_then(|known| known.last_pty_cols).or(record.cols);
        let rows = known.and_then(|known| known.last_pty_rows).or(record.rows);
        let place = launch.target.place();
        let was_touched = known.is_some_and(|known| given(known.touched_at.as_ref()).is_some());
        let input = SpawnSessionInput {
            id: Some(session_id.clone()),
            task_id: record.task_tag,
            project_id: project.id.clone(),
            command: String::new(),
            cwd: record.cwd,
            start_path: LaunchStartPath::StartupRecovery,
            status_output_path: Some(paths.status_output_path),
            events_output_path: Some(paths.events_output_path),
            transient: Some(true),
            command_terminal_slot: Some(Some(record.slot)),
            command_terminal_branch: Some(record.branch),
            agent_name: Some(record.agent_name),
            agent_session_id: Some(record.agent_session_id),
            has_user_input: Some(record.used == Number::from(1) || was_touched),
            permission_mode: Some(record.permission_mode),
            exit_sequence: Some(agent.exit_sequence()),
            shell: shell_for_target(Some(place)),
            cli_target: Some(Some(to_stored_cli_target(place))),
            remote: Some(launch.remote),
            restored_grid: restored_grid(cols, rows),
            opening_prompt: None,
            session_id_creation: None,
            minted_agent_session_id: None,
            agent_cli_version: None,
            agent_cli_path: None,
            resume_evidence: None,
            env: None,
            resuming: None,
            resumed_by: None,
            workflow_id: None,
            shell_for: None,
            design_agent_for: None,
            design_agent_last_turn_ms: None,
            process_tag: None,
            account_id: None,
            account_kind: None,
            isolated_swimlane_id: None,
            cols: None,
            rows: None,
            seed_idle: None,
            hidden_until_adopted: None,
            input_in_alternate_screen: None,
            renderer_from: None,
        };
        let request = SpawnRequest {
            input,
            agent: Some(agent.parser()),
        };
        if let Some(session) = parts.sessions.adopt_remote_session(request).await? {
            if let Some(known) = known {
                if known.named_by_user {
                    parts
                        .sessions
                        .rename_command_terminal(&session.id, known.label.as_deref());
                } else if let Some(label) = given(known.label.as_ref()) {
                    parts
                        .sessions
                        .set_command_terminal_label(&session.id, label);
                }
            }
            let now = parts.sessions.get(&session.id);
            let agent_session_id = now
                .and_then(|session| session.agent_session_id)
                .or(session.agent_session_id);
            if let Some(agent_session_id) = given(agent_session_id.as_ref()) {
                parts
                    .sessions
                    .announce_agent_session_id(AgentSessionReport {
                        session_id: &session.id,
                        task_id: &session.task_id,
                        project_id: &project.id,
                        agent_session_id,
                    });
            }
            return Ok(());
        }
        // Only the host can say that it ended.
        let sessions = parts.hosts.sessions(&record.host_id).await?;
        if find_alive(&sessions, &session_id).is_some() {
            return Ok(());
        }
        end()
    }
}

fn find_alive<'a>(
    sessions: &'a [HelperSessionRecord],
    session_id: &str,
) -> Option<&'a HelperSessionRecord> {
    let mut sessions = sessions.iter();
    sessions.find(|session| session.session_id == session_id && session.alive)
}

fn restored_grid(
    cols: Option<Number>,
    rows: Option<Number>,
) -> Option<SpawnSessionInputRestoredGrid> {
    let is_size = |size: &Number| size.get() != 0.0;
    Some(SpawnSessionInputRestoredGrid {
        cols: cols.filter(is_size)?,
        rows: rows.filter(is_size)?,
    })
}

impl fmt::Debug for RemoteCommandTerminalParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = formatter.debug_struct("RemoteCommandTerminalParts");
        parts.finish_non_exhaustive()
    }
}

impl fmt::Debug for RemoteCommandTerminals {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut terminals = formatter.debug_struct("RemoteCommandTerminals");
        terminals.finish_non_exhaustive()
    }
}
