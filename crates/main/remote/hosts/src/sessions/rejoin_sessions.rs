//! `src/main/remote/rejoin-sessions.ts`: which of the agents a quit left on a host come back.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{shell_for_target, to_stored_cli_target};
use kangentic_config::databases::recorded_pty_grid;
use kangentic_db_repositories::parse_tool_breakdown;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::HelperSnapshot;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{
    ExitSequenceStep, LaunchStartPath, Number, OrUnknown, PerToolStat, Session, SessionRecord,
    SpawnSessionInput, SpawnSessionInputRestoredGrid,
};
use serde::Serialize;

use crate::Log;
use crate::error::{HostError, Result};
use crate::hosting::record_host::host_of_record;
use crate::report::{ReportSource, Reporter};
use crate::sessions::remote_launch::{LaunchAgent, RemoteLaunchResolver};

#[cfg(test)]
mod tests;

/// What became of the agent of a record that says it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RejoinOutcome {
    Rejoined,
    /// The host could not be asked. The record stays as it is, and nothing starts for its task.
    Pending,
    /// The host itself says the agent runs no more.
    Gone,
}

/// Which agents a host kept running.
pub type SnapshotOfHost = Arc<dyn Fn(&str) -> Later<Result<HelperSnapshot>> + Send + Sync>;

/// Takes one agent back. `None` when the host lost it meanwhile.
pub type AdoptRecord = Arc<dyn Fn(SessionRecord) -> Later<Result<Option<Session>>> + Send + Sync>;

#[derive(Clone)]
pub struct RejoinDeps {
    pub snapshot: SnapshotOfHost,
    pub adopt: AdoptRecord,
    pub reporter: Arc<dyn Reporter>,
    pub log: Log,
}

/// `rejoinRunningRemoteSessions(records, deps)`: the outcome of each record that ran on a host, by its id.
pub async fn rejoin_running_remote_sessions(
    records: &[SessionRecord],
    deps: &RejoinDeps,
) -> IndexMap<String, RejoinOutcome> {
    let mut outcomes = IndexMap::new();
    let mut by_host: IndexMap<String, Vec<&SessionRecord>> = IndexMap::new();
    for record in records {
        let host_id = host_of_record(record.cli_target.as_deref());
        if let Some(host_id) = host_id.filter(|host_id| !host_id.is_empty()) {
            by_host.entry(host_id).or_default().push(record);
        }
    }
    let report = |error: &HostError, stage: &str| {
        deps.reporter.report(ReportSource::Host, error, stage, None)
    };
    for (host_id, group) in by_host {
        let snapshot = match (deps.snapshot)(&host_id).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                report(&error, "rejoin_snapshot");
                (deps.log)(&format!(
                    "[remote] could not ask {} which agents it kept running: {}",
                    first_units(&host_id, 8),
                    error.message()
                ));
                outcomes.extend(
                    group
                        .iter()
                        .map(|record| (record.id.clone(), RejoinOutcome::Pending)),
                );
                continue;
            }
        };
        for record in group {
            let mut sessions = snapshot.sessions.iter();
            let is_alive = sessions.any(|entry| entry.alive && entry.session_id == record.id);
            let outcome = if is_alive {
                match (deps.adopt)(record.clone()).await {
                    Ok(Some(_)) => RejoinOutcome::Rejoined,
                    Ok(None) => RejoinOutcome::Gone,
                    Err(error) => {
                        report(&error, "rejoin_adopt");
                        (deps.log)(&format!(
                            "[remote] could not take back the agent of session {}: {}",
                            first_units(&record.id, 8),
                            error.message()
                        ));
                        RejoinOutcome::Pending
                    }
                }
            } else {
                RejoinOutcome::Gone
            };
            outcomes.insert(record.id.clone(), outcome);
        }
    }
    outcomes
}

/// What a take-back asks of an `AgentAdapter`. Its parser is the one of the agent with this name.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentOfRecord {
    pub name: String,
    pub display_name: String,
    pub remote_cli_name: Option<String>,
    /// `getExitSequence()`, for an agent that has one.
    pub exit_sequence: Option<Vec<ExitSequenceStep>>,
}

/// What the run counted before the quit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSoFar {
    pub tool_breakdown: Vec<PerToolStat>,
    pub compaction_count: Number,
}

/// The model the record last saw, shown until the agent reports one again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSoFar {
    pub id: String,
    pub display_name: String,
}

/// `RemoteSessionAdoption`: what the session manager takes an agent back with. The input always has an id and
/// a host.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionAdoption {
    #[serde(flatten)]
    pub input: SpawnSessionInput,
    pub run_so_far: RunSoFar,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_so_far: Option<ModelSoFar>,
    /// How full the context was, in percent, shown until the agent reports it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occupancy_so_far: Option<Number>,
    /// The command and prompt the agent was started with. They can still be on its screen, and an id in them is not its
    /// own. The command has what the prompt's column leaves out, such as a follow-up, and the prompt has an opening that
    /// was too long for the command.
    pub opening_text: String,
}

/// `sessionOutputPaths(sessionDirectory)`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOutputPaths {
    pub status_output_path: String,
    pub events_output_path: String,
}

/// The parts of the session manager and the agents a take-back asks for.
pub trait RecordAdopterHost: Send + Sync {
    /// `agentRegistry.getBySessionType(sessionType)`
    fn agent_by_session_type(&self, session_type: &str) -> Option<AgentOfRecord>;
    fn session_output_paths(&self, session_directory: &str) -> SessionOutputPaths;
    /// `sessionManager.adoptRemoteSession(input)`
    fn adopt_remote_session(
        &self,
        adoption: RemoteSessionAdoption,
    ) -> Later<Result<Option<Session>>>;
}

/// The terminal size the record holds.
fn restored_grid(record: &SessionRecord) -> Option<SpawnSessionInputRestoredGrid> {
    let grid = recorded_pty_grid(record.last_pty_cols, record.last_pty_rows)?;
    Some(SpawnSessionInputRestoredGrid {
        cols: grid.cols,
        rows: grid.rows,
    })
}

/// `createRecordAdopter(context)`: takes the agents of one project back.
#[derive(Clone)]
pub struct RecordAdopter {
    pub host: Arc<dyn RecordAdopterHost>,
    /// `None` until the hosts are set up, and then nothing comes back.
    pub resolver: Option<RemoteLaunchResolver>,
    pub platform: Platform,
    pub project_id: String,
    pub project_path: String,
}

impl RecordAdopter {
    pub async fn adopt(&self, record: SessionRecord) -> Result<Option<Session>> {
        let Some(agent) = self.host.agent_by_session_type(&record.session_type) else {
            return Ok(None);
        };
        let Some(resolver) = &self.resolver else {
            return Ok(None);
        };
        let launch_agent = LaunchAgent {
            display_name: &agent.display_name,
            remote_cli_name: agent.remote_cli_name.as_deref(),
        };
        let launch = resolver.resolve(Some(&self.project_path), &record.cwd, launch_agent);
        let Some(launch) = launch.await? else {
            return Ok(None);
        };
        let folder = [&self.project_path, ".kangentic", "sessions", &record.id];
        let paths = self.host.session_output_paths(&self.platform.join(&folder));
        let model_name = record
            .model_display_name
            .clone()
            .filter(|name| !name.is_empty());
        let model_id = record.model_id.clone().filter(|id| !id.is_empty());
        let place = launch.target.place();
        let opening: Vec<&str> = [
            record.command.as_str(),
            record.prompt.as_deref().unwrap_or_default(),
        ]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect();
        let adoption = RemoteSessionAdoption {
            opening_text: opening.join("\n"),
            run_so_far: RunSoFar {
                tool_breakdown: parse_tool_breakdown(record.tool_breakdown.as_deref()),
                compaction_count: record.compaction_count,
            },
            model_so_far: model_id.map(|id| ModelSoFar {
                display_name: model_name.unwrap_or_else(|| id.clone()),
                id,
            }),
            occupancy_so_far: record.used_percentage.filter(|used| used.get() > 0.0),
            input: SpawnSessionInput {
                restored_grid: restored_grid(&record),
                shell: shell_for_target(Some(place)),
                cli_target: Some(Some(to_stored_cli_target(place))),
                remote: Some(launch.remote),
                id: Some(record.id),
                task_id: record.task_id,
                project_id: self.project_id.clone(),
                command: String::new(),
                cwd: record.cwd,
                start_path: LaunchStartPath::StartupRecovery,
                status_output_path: Some(paths.status_output_path),
                events_output_path: Some(paths.events_output_path),
                agent_name: Some(agent.name),
                agent_session_id: Some(record.agent_session_id),
                isolated_swimlane_id: Some(record.isolated_swimlane_id),
                permission_mode: Some(record.permission_mode.as_deref().map(OrUnknown::from_text)),
                exit_sequence: Some(
                    agent
                        .exit_sequence
                        .unwrap_or_else(|| vec![ExitSequenceStep::Keys("\u{3}".to_owned())]),
                ),
                opening_prompt: None,
                session_id_creation: None,
                minted_agent_session_id: None,
                agent_cli_version: None,
                agent_cli_path: None,
                resume_evidence: None,
                env: None,
                resuming: None,
                resumed_by: None,
                transient: None,
                workflow_id: None,
                shell_for: None,
                design_agent_for: None,
                design_agent_last_turn_ms: None,
                process_tag: None,
                command_terminal_slot: None,
                command_terminal_branch: None,
                account_id: None,
                account_kind: None,
                cols: None,
                rows: None,
                has_user_input: None,
                seed_idle: None,
                hidden_until_adopted: None,
                input_in_alternate_screen: None,
                renderer_from: None,
            },
        };
        self.host.adopt_remote_session(adoption).await
    }
}
