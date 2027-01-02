//! A made-up app around the commands, the same as `fixtures/record/world.ts`: real tables in memory, and a list of
//! what the commands asked of everything else.

mod artifacts;
mod disk;
mod sessions;
mod tasks;
mod workflows;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::error::Error;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::future::{BoxFuture, LocalBoxFuture};
use indexmap::IndexMap;
use kangentic_accounts::moves::task_switch::{SwitchRefusal, TaskAccountSwitchResult};
use kangentic_agent_common::Platform;
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval, ProjectInQuestion};
use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_artifacts::listeners::Listening;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_config::config::{
    PriorityLevel, PriorityLevelLookup, PrunedReferences, board_priority_levels,
};
use kangentic_database::{Stamps, global_in_memory, project_in_memory_of_0_74_0};
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_dev_ports::{DevPortLedger, DevPortRange, PortProbe};
use kangentic_i18n::Locale;
use kangentic_remote_hosts::error::{HostError, Result as HostResult};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostCommandAccess};
use kangentic_remote_hosts::hosting::port_forward_plan::{
    PortForwardPlan, PortForwardPlanDeps, PortLease, ProjectHost,
};
use kangentic_remote_hosts::report::{ReportSource, Reporter};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, PathPresence, RemoteHostRequest, RemoveFilesResult,
};
use kangentic_retrieval_index::search::task_knowledge::{KnownCommit, TaskKnowledge, TaskSummary};
use kangentic_shared_content::artifacts::design_guide::DEFAULT_DESIGN_GUIDE_RULES;
use kangentic_shared_content::artifacts::design_guide_changes::apply_guide_changes;
use kangentic_shared_content::artifacts::design_guide_version::design_guide_version;
use kangentic_shared_content::board::profile_references::{
    DeletedColumn, prune_profile_references,
};
use kangentic_shared_content::board::prompts::{
    apply_board_prompt_change, normalize_board_prompt_entries,
};
use kangentic_shared_domain::issue_links::IssueLinkServers;

use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{
    AppConfigBacklogPriority, AutomationRunAgainResult, BoardProfile, BoardPromptChange,
    BoardPromptChangeResult, BoardPromptFiles, DevPortLease, Number, Project, ProjectRemote,
    Swimlane, SwimlaneRole, Task,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::app::{
    Accounts, App, Automations, BacklogDisplay, Columns, Knowledge, ProjectSettings, Prompts,
    RemoteProject, RunGroupOf, RunningWork, TaskAgents, TaskKnowledgeRead, TaskRemoval,
    TaskRunningWork, TaskWorktreeRead,
};
use crate::{
    AskedMove, Caller, CommandContext, CommandError, ProjectInMove, Values, describe_project_move,
    local_artifacts_move_refusal, move_task_to_project, run,
};

use artifacts::{IndexWrites, artifact_caller, artifact_tools};
use disk::Disk;
use sessions::host_presence;
use tasks::{ProjectTasks, host_read, staged_attachments};

const NOW: &str = "2026-12-24T09:08:07.654Z";

/// Ids that count up. The random bytes of the artifacts take their numbers from the same count.
#[derive(Clone, Default)]
struct TestStamps(Arc<AtomicU64>);

impl TestStamps {
    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }
}

impl Stamps for TestStamps {
    fn now(&self) -> String {
        NOW.to_owned()
    }

    fn new_id(&self) -> String {
        format!("00000000-0000-4000-8000-{:012}", self.next())
    }
}

/// What the world says, and what was asked of it. A step can change `state`.
#[derive(Clone, Default)]
pub(super) struct Said {
    state: Arc<Mutex<Map<String, Value>>>,
    log: Arc<Mutex<Vec<Value>>>,
    /// How many databases the commands hold now.
    holds: Arc<AtomicUsize>,
}

/// The world of one list of commands.
pub(super) struct World {
    said: Said,
    stamps: Rc<TestStamps>,
    databases: BTreeMap<String, Rc<Connection>>,
    forwards: PortForwardPlan,
    disk: Disk,
}

impl Deref for World {
    type Target = Said;

    fn deref(&self) -> &Said {
        &self.said
    }
}

/// A database that a command holds.
struct Hold(Rc<Connection>, Arc<AtomicUsize>);

impl Deref for Hold {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::Relaxed);
    }
}

fn hold(connection: &Rc<Connection>, holds: &Arc<AtomicUsize>) -> Database {
    holds.fetch_add(1, Ordering::Relaxed);
    let (connection, holds) = (connection.clone(), holds.clone());
    let held = Hold(connection.clone(), holds.clone());
    Database::new(held, move || Ok(hold(&connection, &holds)))
}

impl Said {
    /// A part of the world, or the default when it says nothing about it.
    pub(super) fn part<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let state = self.state.lock().unwrap();
        state.get(name).map_or_else(T::default, |value| {
            serde_json::from_value(value.clone())
                .unwrap_or_else(|error| panic!("{name}, {value}: {error}"))
        })
    }

    /// A part of the world as it is there.
    fn said_of(&self, name: &str) -> Option<Value> {
        self.state.lock().unwrap().get(name).cloned()
    }

    /// What the world says about one id.
    pub(super) fn entry(&self, name: &str, id: &str) -> Option<Value> {
        self.state.lock().unwrap().get(name)?.get(id).cloned()
    }

    /// Changes a part of the world, as the app does by itself.
    pub(super) fn set(&self, name: &str, value: Value) {
        self.state.lock().unwrap().insert(name.to_owned(), value);
    }

    pub(super) fn note(&self, event: Value) {
        self.log.lock().unwrap().push(event);
    }

    /// Notes a call that the command waits for. It may hold no database then.
    pub(super) async fn note_wait(&self, event: Value) {
        self.waits(&event.to_string());
        self.note(event);
        tokio::task::yield_now().await;
    }

    fn waits(&self, what: &str) {
        let holds = self.holds.load(Ordering::Relaxed);
        assert_eq!(holds, 0, "a database is held over {what}");
    }

    fn leases(&self) -> Vec<DevPortLease> {
        let leases = self.entry("ports", "leases");
        let leases = leases.map_or_else(Vec::new, |leases| leases.as_array().unwrap().clone());
        let lease = |mut lease: Value| {
            lease["allocatedAt"] = json!(NOW);
            serde_json::from_value(lease).unwrap()
        };
        leases.into_iter().map(lease).collect()
    }

    fn remote(&self) -> Option<ProjectRemote> {
        self.part("remote")
    }

    /// Why a board's file cannot be written.
    fn file_refusal(&self) -> Result<(), CommandError> {
        match self.part::<Option<String>>("fileRefusal") {
            Some(refusal) => Err(CommandError::Refused(refusal)),
            None => Ok(()),
        }
    }

    fn forward_plan(&self) -> PortForwardPlan {
        let (leases, projects, send, log) =
            (self.clone(), self.clone(), self.clone(), self.clone());
        PortForwardPlan::new(PortForwardPlanDeps {
            leases: Arc::new(move || {
                let leases = leases.leases().into_iter();
                Ok(leases
                    .map(|lease| PortLease {
                        port: u16::try_from(lease.port.as_i64().unwrap()).unwrap(),
                        project_id: lease.project_id,
                    })
                    .collect())
            }),
            projects: Arc::new(move || {
                let project = |id: &str, host_id| ProjectHost {
                    project_id: id.to_owned(),
                    host_id,
                };
                let host_id = projects.remote().map(|remote| remote.host_id);
                if projects.part::<bool>("noProjects") {
                    return Err(HostError::new("The projects were not read."));
                }
                Ok(vec![project("a", host_id), project("b", None)])
            }),
            send: Arc::new(move |request| {
                let said = send.clone();
                Box::pin(async move {
                    said.note_wait(json!(["link", request])).await;
                    if !matches!(request, RemoteHostRequest::ListForwards { .. }) {
                        return Ok(None);
                    }
                    match said.entry("host", "forwards") {
                        Some(Value::String(error)) => Err(HostError::new(error)),
                        forwards => Ok(Some(forwards.unwrap_or(json!([])))),
                    }
                })
            }),
            log: Arc::new(move |line| log.note(json!(["log", line]))),
            reporter: Arc::new(NoReports),
        })
    }
}

struct NoReports;

impl Reporter for NoReports {
    fn report(
        &self,
        _: ReportSource,
        error: &HostError,
        stage: &str,
        _: Option<RanForBucket>,
    ) -> bool {
        panic!("{stage}: {}", error.message())
    }
}

impl World {
    fn projects(&self) -> Vec<Project> {
        let project = |id: &str, name: &str| {
            let project = json!({
                "id": id, "name": name, "path": format!("/{id}"), "github_url": null,
                "default_agent": "claude", "default_model": null, "default_effort": null,
                "group_id": null, "position": 0, "last_opened": "t", "created_at": "t",
            });
            serde_json::from_value(project).unwrap()
        };
        let other = self.part::<Option<String>>("otherName");
        let other = other.as_deref().unwrap_or("Mobile");
        vec![project("a", "Shop"), project("b", other)]
    }

    fn tables(&self) -> BTreeMap<String, Tables> {
        let all = self.databases.iter();
        all.map(|(id, database)| (id.clone(), tables(database)))
            .collect()
    }
}

impl Databases for World {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        let database = self.existing(project_id)?;
        database.ok_or_else(|| WorkflowError::App("No database.".into()))
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        if self
            .part::<Vec<String>>("unopened")
            .iter()
            .any(|id| id == project_id)
        {
            return None;
        }
        let connection = self.databases.get(project_id)?;
        Some(hold(connection, &self.holds))
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        let connection = &self.databases[project_id];
        read(&hold(connection, &self.holds))
    }
}

impl FailureLog for World {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        self.note(json!(["report", stage, error.to_string()]));
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        self.report(error, "soft_read");
    }
}

struct TestHost(Said);

impl HostCommandAccess for TestHost {
    fn run_command(&self, request: HostCommandRequest) -> Later<HostResult<HostCommandResult>> {
        Box::pin(host_read(self.0.clone(), request))
    }
}

impl HostAccess for TestHost {
    fn host_id(&self) -> &str {
        panic!("not asked")
    }

    fn path_presence(&self, paths: Vec<String>) -> Later<HostResult<Vec<PathPresence>>> {
        Box::pin(host_presence(self.0.clone(), paths))
    }

    fn remove_files(&self, _: Vec<String>) -> Later<HostResult<RemoveFilesResult>> {
        panic!("not asked")
    }

    fn listening_ports(&self) -> Later<HostResult<Vec<u16>>> {
        let said = self.0.clone();
        Box::pin(async move {
            said.note_wait(json!(["listening-ports"])).await;
            match said.entry("host", "listening").unwrap() {
                Value::String(error) => Err(HostError::new(error)),
                ports => Ok(serde_json::from_value(ports).unwrap()),
            }
        })
    }
}

impl RemoteProject for World {
    fn host_access(&self) -> Option<Arc<dyn HostAccess>> {
        self.entry("host", "listening")?;
        Some(Arc::new(TestHost(self.said.clone())))
    }

    fn port_forwards(&self) -> Option<PortForwardPlan> {
        (!self.part::<bool>("noForwards")).then(|| self.forwards.clone())
    }
}

impl PortProbe for Said {
    fn is_free(&self, port: u16) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            self.waits("a probe");
            let busy = self.entry("ports", "busy").unwrap_or_default();
            !busy
                .as_array()
                .is_some_and(|busy| busy.contains(&json!(port)))
        })
    }
}

impl DevPortLedger for Said {
    fn list_for_task(&self, task_id: &str) -> Vec<DevPortLease> {
        let mut leases = self.leases();
        leases.retain(|lease| lease.task_id == task_id);
        leases.sort_by(|left, right| left.port.get().total_cmp(&right.port.get()));
        leases
    }

    fn get_by_port(&self, port: u16) -> Option<DevPortLease> {
        let port = Number::new(port.into());
        self.leases().into_iter().find(|lease| lease.port == port)
    }

    fn claim(&self, port: u16, project_id: &str, task_id: &str) -> bool {
        let mut ports: Map<String, Value> = self.part("ports");
        let leases = ports
            .entry("leases")
            .or_insert(json!([]))
            .as_array_mut()
            .unwrap();
        leases.push(json!({ "port": port, "projectId": project_id, "taskId": task_id }));
        self.set("ports", Value::Object(ports));
        true
    }

    fn release_by_task_id(&self, _: &str) {
        panic!("not asked")
    }
}

impl Prompts for World {
    fn files(&self) -> Result<BoardPromptFiles, CommandError> {
        let raw: Value = self.part("prompts");
        Ok(BoardPromptFiles {
            team: normalize_board_prompt_entries(&raw["team"]),
            local: normalize_board_prompt_entries(&raw["local"]),
        })
    }

    fn apply(&self, change: BoardPromptChange) -> Result<BoardPromptChangeResult, CommandError> {
        self.note(json!(["prompt", change]));
        // The menu changed since it was listed: the person removed the prompts.
        if self.part("promptsLeave") {
            self.set("prompts", json!({ "team": [], "local": [] }));
        }
        let result = apply_board_prompt_change(&self.files()?, &change, Locale::En);
        if let BoardPromptChangeResult::Ok { files, .. } = &result {
            self.file_refusal()?;
            self.set("prompts", json!(files));
        }
        Ok(result)
    }
}

impl Columns for World {
    fn updated(&self, column: &Swimlane, previous: Option<&Swimlane>) -> Option<String> {
        self.waits("a changed column");
        let previous = previous.map(|previous| [&previous.id, &previous.name]);
        self.note(json!(["column-updated", column, previous]));
        self.part("notSaved")
    }

    fn deleted(&self, column: &Swimlane) -> Option<String> {
        self.waits("a deleted column");
        self.note(json!(["column-deleted", [column.id, column.name]]));
        self.part("notSaved")
    }
}

impl Automations for World {
    fn run_again<'a>(
        &'a self,
        automation_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<AutomationRunAgainResult, CommandError>> {
        Box::pin(async move {
            self.note_wait(json!(["run-automation", automation_id, task_id]))
                .await;
            Ok(serde_json::from_value(self.part("run")).unwrap())
        })
    }
}

impl Accounts for World {
    fn switch_task<'a>(
        &'a self,
        task_id: &'a str,
        account: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskAccountSwitchResult, CommandError>> {
        Box::pin(async move {
            self.note_wait(json!(["switch-account", task_id, account]))
                .await;
            let result: Value = self.part("account");
            if result["ok"] == json!(true) {
                return Ok(TaskAccountSwitchResult::Switched {
                    account_name: result["accountName"].as_str().unwrap().to_owned(),
                    agent: "claude".to_owned(),
                });
            }
            Ok(TaskAccountSwitchResult::Refused {
                reason: match result["reason"].as_str().unwrap_or("unavailable") {
                    "unavailable" => SwitchRefusal::Unavailable,
                    "no-session" => SwitchRefusal::NoSession,
                    "no-accounts" => SwitchRefusal::NoAccounts,
                    "stays-on-account" => SwitchRefusal::StaysOnAccount,
                    "unknown-account" => SwitchRefusal::UnknownAccount,
                    "not-signed-in" => SwitchRefusal::NotSignedIn,
                    "no-subscription" => SwitchRefusal::NoSubscription,
                    "full" => SwitchRefusal::Full {
                        frees_at: result["freesAt"].as_f64().map(Number::new),
                    },
                    "already-on-account" => SwitchRefusal::AlreadyOnAccount,
                    other => panic!("no reason {other}"),
                },
                runnable: serde_json::from_value(result["runnable"].clone()).unwrap_or_default(),
                current: result["current"].as_str().map(str::to_owned),
            })
        })
    }
}

impl ProjectSettings for World {
    fn issue_link_servers(&self) -> IssueLinkServers {
        IssueLinkServers {
            gitlab: self.part("gitlab"),
        }
    }

    fn board_profiles(&self) -> Vec<Values> {
        self.part("profiles")
    }

    /// Not in the list of what was asked, because the recordings are of a version without it.
    fn catch_up_with_files(&self) -> LocalBoxFuture<'_, Result<(), CommandError>> {
        let failure: Option<String> = self.part("catchUpFails");
        let caught_up = failure.map_or(Ok(()), |why| Err(CommandError::App(why.into())));
        Box::pin(std::future::ready(caught_up))
    }

    fn set_board_profiles(&self, mut profiles: Vec<Values>) -> Result<(), CommandError> {
        self.file_refusal()?;
        self.note(json!(["profiles", profiles]));
        for profile in &mut profiles {
            if profile["id"] == json!("") {
                profile.insert("id".to_owned(), json!(self.stamps.new_id()));
            }
        }
        self.set("profiles", json!(profiles));
        Ok(())
    }

    fn priority_levels(&self) -> Vec<PriorityLevel> {
        let own: Vec<AppConfigBacklogPriority> = self.part("priorities");
        let names: Vec<String> = own.into_iter().map(|level| level.label).collect();
        let lookup: PriorityLevelLookup = Arc::new(move |_| Ok(Some(names.clone())));
        board_priority_levels(Some(&lookup), "a")
    }

    fn prune_deleted_column(&self, column: &DeletedColumn) -> PrunedReferences {
        self.waits("the board's file");
        let profiles: Vec<BoardProfile> = self.part("profiles");
        let pruned = prune_profile_references(&profiles, column);
        let Value::Array(profiles) = json!(pruned.profiles) else {
            unreachable!()
        };
        let profiles = profiles
            .iter()
            .map(|profile| profile.as_object().unwrap().clone());
        let counts = PrunedReferences {
            removed_entries: pruned.removed_entries,
            cleared_plan_exit_targets: pruned.cleared_plan_exit_targets,
        };
        if counts == PrunedReferences::default()
            || self.set_board_profiles(profiles.collect()).is_err()
        {
            return PrunedReferences::default();
        }
        counts
    }

    fn dev_port_range(&self) -> Result<DevPortRange, CommandError> {
        let range = self.entry("ports", "range").unwrap_or_default();
        let end = |name: &str| range[name].as_f64().map(Number::new);
        Ok(DevPortRange {
            start: end("rangeStart"),
            end: end("rangeEnd"),
        })
    }

    fn default_base_branch(&self) -> Option<String> {
        self.part("baseBranch")
    }

    fn backlog_display(&self) -> BacklogDisplay {
        BacklogDisplay {
            priorities: self.part("priorities"),
            label_colors: self.part("labelColors"),
        }
    }
}

pub(super) fn agent_state(name: &str) -> TaskAgentState {
    match name {
        "running" => TaskAgentState::Running,
        "starting" => TaskAgentState::Starting,
        "queued" => TaskAgentState::Queued,
        "suspended" => TaskAgentState::Suspended,
        "none" => TaskAgentState::None,
        other => panic!("no state {other}"),
    }
}

impl TaskAgents for World {
    fn run_groups(&self) -> RunGroupOf {
        let groups: IndexMap<String, RunGroup> = self.part("groups");
        Box::new(move |id| groups.get(id).copied().unwrap_or(RunGroup::Parked))
    }

    fn state(&self, task: &Task, _: Option<SwimlaneRole>) -> Result<TaskAgentState, CommandError> {
        let state = self.entry("states", &task.id);
        match state.as_ref().map(|state| state.as_str().unwrap()) {
            Some("unreadable") => Err(CommandError::App("The session cannot be read".into())),
            Some(state) => Ok(agent_state(state)),
            None => Ok(TaskAgentState::None),
        }
    }

    fn display_name(&self, agent: &str) -> Option<String> {
        let names = [("claude", "Claude Code"), ("codex", "Codex CLI")];
        let known = names.iter().find(|(id, _)| *id == agent);
        known.map(|(_, name)| (*name).to_owned())
    }

    fn note_edit(&self, task: &Task, note: &str) -> Result<TaskAgentState, CommandError> {
        self.waits("a note for an agent");
        self.note(json!(["edit-note", task.id, note]));
        match self.part::<String>("noteError") {
            error if error.is_empty() => self.state(task, None),
            error => Err(CommandError::App(error.into())),
        }
    }

    fn turn_started_at(&self, session_id: &str) -> Option<i64> {
        self.entry("turns", session_id)?.as_i64()
    }
}

pub(super) fn running_work(value: &Value) -> TaskRunningWork {
    let worktree = value["worktree"].as_object().map(|worktree| {
        if worktree["readable"] == json!(false) {
            return TaskWorktreeRead::Unreadable;
        }
        TaskWorktreeRead::Read {
            branch: worktree["branch"].as_str().map(str::to_owned),
            base_branch: worktree["baseBranch"].as_str().unwrap().to_owned(),
            commits_not_on_base: worktree["commitsNotOnBase"].as_u64(),
            uncommitted_files: worktree["uncommittedFiles"].as_u64().unwrap(),
        }
    });
    TaskRunningWork {
        live_agent: value["liveAgent"].as_bool().unwrap(),
        worktree,
    }
}

impl RunningWork for World {
    fn read<'a>(
        &'a self,
        task: &'a Task,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskRunningWork, CommandError>> {
        Box::pin(async move {
            self.note_wait(json!(["running-work", task.id, project_id]))
                .await;
            self.during();
            let work = self
                .entry("work", &task.id)
                .ok_or_else(|| CommandError::App("No running work.".into()))?;
            Ok(running_work(&work))
        })
    }

    fn is_live_or_starting(&self, task_id: &str) -> bool {
        let live: Vec<String> = self.part("live");
        live.iter().any(|live| live == task_id)
    }

    fn approval<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, Result<OwnerApproval, CommandError>> {
        Box::pin(async move {
            let asked = tasks.iter().map(|task| {
                json!({ "taskId": task.task_id, "displayId": task.display_id, "projectId": task.project_id })
            });
            let asked: Vec<Value> = asked.collect();
            self.note_wait(json!(["approval", caller_session_id, asked]))
                .await;
            let approval: Value = self.part("approval");
            Ok(
                match approval["kind"]
                    .as_str()
                    .ok_or_else(|| CommandError::App("No approval.".into()))?
                {
                    "approved" => OwnerApproval::Approved,
                    "refused" => OwnerApproval::Refused,
                    _ => OwnerApproval::Unapproved {
                        reply: approval["reply"].as_str().unwrap().to_owned(),
                    },
                },
            )
        })
    }
}

pub(super) fn task_knowledge(value: &Value) -> TaskKnowledge {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let count = |value: &Value| usize::try_from(value.as_u64().unwrap()).unwrap();
    TaskKnowledge {
        summary: value["summary"].as_object().map(|summary| TaskSummary {
            text: text(&summary["text"]),
            written_at: text(&summary["writtenAt"]),
        }),
        commits: value["commits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|commit| KnownCommit {
                sha: text(&commit["sha"]),
                subject: text(&commit["subject"]),
                committed_at: text(&commit["committedAt"]),
            })
            .collect(),
        commit_count: count(&value["commitCount"]),
        changed_files: value["changedFiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(text)
            .collect(),
        changed_file_count: count(&value["changedFileCount"]),
    }
}

/// What the index answers. It knows nothing unless the world says so.
pub(super) fn knowledge_read(known: &Value) -> TaskKnowledgeRead {
    if known["indexOn"] == json!(false) {
        return TaskKnowledgeRead::IndexOff;
    }
    let by_task = known["byTask"].as_object().into_iter().flatten();
    TaskKnowledgeRead::IndexOn {
        summaries_on: known["summariesOn"].as_bool().unwrap_or(true),
        by_task: by_task
            .map(|(id, value)| (id.clone(), task_knowledge(value)))
            .collect(),
    }
}

impl Knowledge for World {
    fn of_tasks<'a>(&'a self, task_ids: &'a [String]) -> LocalBoxFuture<'a, TaskKnowledgeRead> {
        Box::pin(async move {
            self.note_wait(json!(["knowledge", task_ids])).await;
            knowledge_read(&self.part::<Value>("knowledge"))
        })
    }
}

struct TestApp {
    world: Rc<World>,
    index_writes: Cell<Option<IndexWrites>>,
    /// Notes each change of an artifact.
    _listening: Listening,
    /// Around the project of the commands.
    app: Rc<App>,
    /// Around the other project, `b`.
    other: Rc<App>,
}

fn asked_move(params: &Map<String, Value>) -> AskedMove<'_> {
    let text = |name: &str| params.get(name).and_then(Value::as_str);
    AskedMove {
        task_id: text("taskId").unwrap_or_default(),
        column: text("column"),
        board: text("board"),
    }
}

impl TestApp {
    fn new(state: Map<String, Value>) -> Self {
        let stamps = Rc::new(TestStamps::default());
        let databases = ["a", "b"].map(|id| {
            let connection = project_in_memory_of_0_74_0(&*stamps).unwrap();
            for statement in state
                .get("rows")
                .and_then(|rows| rows.get(id)?.as_array())
                .into_iter()
                .flatten()
            {
                connection
                    .execute_batch(statement.as_str().unwrap())
                    .unwrap();
            }
            (id.to_owned(), Rc::new(connection))
        });
        let said = Said {
            state: Arc::new(Mutex::new(state)),
            ..Said::default()
        };
        let path = said
            .part::<Option<String>>("path")
            .unwrap_or_else(|| "/a".to_owned());
        let disk = Disk::new(said.part("disk"), said.part("noWrite"), said.part("noList"));
        let world = Rc::new(World {
            disk: disk.clone(),
            forwards: said.forward_plan(),
            said: said.clone(),
            stamps: stamps.clone(),
            databases: databases.into(),
        });
        let ([artifacts, other_artifacts], index_writes) = artifact_tools(&world, &disk, &path);
        let changed = said.clone();
        let listening = artifacts
            .actions
            .artifacts
            .changed()
            .listen(move |event| changed.note(json!(["artifacts-changed", event])));
        let removal = TaskRemoval {
            // The original makes this one as the first task is deleted. It takes ids of its own.
            global: Rc::new(global_in_memory(&TestStamps::default()).unwrap()),
            dev_ports: Arc::default(),
            home_links: Arc::default(),
        };
        let app = |project_id, path: &str, remote: Option<ProjectRemote>, artifacts| App {
            files: Rc::new(disk.clone()),
            task_changes: Rc::new(ProjectTasks(world.clone(), project_id)),
            task_removal: removal.clone(),
            workflows: world.clone(),
            workflow_calls: world.clone(),
            workflow_checks: world.clone(),
            branches: world.clone(),
            issue_links: world.clone(),
            pull_requests: world.clone(),
            reports: world.clone(),
            paths: AgentPaths::for_project(path, remote.as_ref(), Platform::Windows),
            remote: world.clone(),
            prompts: world.clone(),
            columns: world.clone(),
            automations: world.clone(),
            accounts: world.clone(),
            dev_ports: Rc::new(said.clone()),
            port_probe: Rc::new(said.clone()),
            platform: Platform::Windows,
            agent_registry: Arc::new(said.clone()),
            remote_agents: world.clone(),
            histories: world.clone(),
            session_files: Rc::new(disk.clone()),
            retrieval: Arc::new(said.clone()),
            usage: world.clone(),
            agent_slots: world.clone(),
            task_reports: world.clone(),
            artifacts,
            design_guide: world.clone(),
            stamps: stamps.clone(),
            failure_log: world.clone(),
            databases: world.clone(),
            projects: {
                let world = world.clone();
                Rc::new(move || {
                    if world.part("noProjects") {
                        return Err(WorkflowError::App("The projects were not read.".into()));
                    }
                    Ok(world.projects())
                })
            },
            settings: world.clone(),
            agents: world.clone(),
            running_work: world.clone(),
            knowledge: world.clone(),
        };
        let (app, other) = (
            app("a", &path, said.remote(), artifacts),
            app("b", "/b", None, other_artifacts),
        );
        let (app, other) = (Rc::new(app), Rc::new(other));
        Self {
            world,
            index_writes: Cell::new(Some(index_writes)),
            _listening: listening,
            app,
            other,
        }
    }

    /// Writes the indexes of the artifacts from now on.
    fn serve_index(&self) {
        let writes = self.index_writes.take().unwrap();
        tokio::task::spawn_local(writes.serve(self.world.clone()));
    }

    fn context(&self) -> CommandContext {
        let caller: Value = self.world.part("caller");
        let text = |name: &str| caller[name].as_str().map(str::to_owned);
        CommandContext {
            project_id: "a".to_owned(),
            app: self.app.clone(),
            caller: Caller {
                task_id: text("callerTaskId"),
                session_id: text("callerSessionId"),
                own_board_task_id: text("ownBoardTaskId"),
                is_agent: caller["callerKind"] == json!("agent"),
                is_phone: caller["via"] == json!("phone"),
                staged_attachments: staged_attachments(&self.world),
                ..artifact_caller(&self.world)
            },
        }
    }

    /// The other project.
    fn other_context(&self) -> CommandContext {
        CommandContext {
            project_id: "b".to_owned(),
            app: self.other.clone(),
            ..self.context()
        }
    }

    /// What the user is asked before a task goes, as the original writes it.
    async fn describe_move(&self, params: &Map<String, Value>) -> Result<Value, CommandError> {
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let shown = |name: &str, folder| ProjectInQuestion {
            name: name.to_owned(),
            folder_if_name_shared: text(folder).map(str::to_owned),
        };
        let (source, target) = (self.context(), self.other_context());
        let source = ProjectInMove {
            context: &source,
            shown: &shown("Shop", "sourceFolder"),
        };
        let target = ProjectInMove {
            context: &target,
            shown: &shown("Mobile", "targetFolder"),
        };
        match describe_project_move(asked_move(params), source, target).await {
            Ok(None) => Ok(json!({ "deed": null })),
            Ok(Some(deed)) => {
                let names = std::iter::once(&deed.done_to).chain(&deed.also_named);
                Ok(json!({ "deed": {
                    "verb": deed.verb, "subject": deed.subject, "key": deed.key,
                    "names": names.collect::<Vec<_>>(), "question": deed.question,
                } }))
            }
            Err(CommandError::Declined(error)) => Ok(json!({ "error": error })),
            Err(error) => Err(error),
        }
    }

    /// One command, and what it left behind.
    async fn step(&self, command: &str, params: &Map<String, Value>) -> Map<String, Value> {
        let mut entry = Map::new();
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let answer = if command == "local_artifacts_move_refusal" {
            let task = text("taskId").unwrap_or_default();
            let refusal = local_artifacts_move_refusal(task, &self.context()).await;
            refusal.map(|refusal| json!(refusal))
        } else if command == "move_task_to_project" {
            let (source, target) = (self.context(), self.other_context());
            let may_end_work = params.get("mayEndWork") == Some(&json!(true));
            move_task_to_project(asked_move(params), may_end_work, &source, &target)
                .map(|answer| json!(answer))
        } else if command == "describe_project_move" {
            self.describe_move(params).await
        } else {
            let mut params = params.clone();
            // The version that is in effect then, which a recording cannot write down ahead.
            if let Some(version) = params.get_mut("guideVersion").filter(|it| **it == "now") {
                let changes = crate::app::DesignGuide::changes(&*self.world);
                let guide = apply_guide_changes(&DEFAULT_DESIGN_GUIDE_RULES, &changes);
                *version = json!(design_guide_version(&guide));
            }
            let answer = run(command, &params, &self.context()).await;
            let answer = answer.unwrap_or_else(|| panic!("no command {command}"));
            answer.map(|answer| json!(answer))
        };
        match answer {
            Ok(mut answer) => {
                if let Some(artifacts) = answer.pointer_mut("/data/artifacts") {
                    *artifacts = in_name_order(artifacts);
                }
                entry.insert("answer".to_owned(), answer)
            }
            Err(error) => entry.insert("threw".to_owned(), json!(error.to_string())),
        };
        // What the command starts and does not wait for.
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            self.world.holds.load(Ordering::Relaxed),
            0,
            "{command} keeps a database"
        );
        let asked = std::mem::take(&mut *self.world.log.lock().unwrap());
        if !asked.is_empty() {
            entry.insert("asked".to_owned(), Value::Array(asked));
        }
        entry
    }
}

/// Runs a test the way the app runs commands: on one thread.
pub(super) fn on_one_thread<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// Whether no command has this name.
pub(super) fn is_unknown(name: &str) -> bool {
    let app = TestApp::new(Map::new());
    on_one_thread(async { run(name, &Map::new(), &app.context()).await.is_none() })
}

/// What the commands answer, one after the other, in a world that says nothing. Of one that failed, the error.
pub(super) fn answers(commands: &[(&str, Value)]) -> Vec<Value> {
    answers_in(Map::new(), commands)
}

/// The same in a world that says this.
pub(super) fn answers_in(state: Map<String, Value>, commands: &[(&str, Value)]) -> Vec<Value> {
    let steps = steps_in(state, commands).into_iter();
    steps.map(|(answer, _)| answer).collect()
}

/// The same, each with what it asked of the rest of the app.
pub(super) fn steps_in(
    state: Map<String, Value>,
    commands: &[(&str, Value)],
) -> Vec<(Value, Vec<Value>)> {
    let app = TestApp::new(state);
    on_one_thread(async {
        app.serve_index();
        let mut steps = Vec::new();
        for (command, params) in commands {
            let mut entry = app.step(command, params.as_object().unwrap()).await;
            let answer = entry.remove("answer").or_else(|| entry.remove("threw"));
            let asked = match entry.remove("asked") {
                Some(Value::Array(asked)) => asked,
                _ => Vec::new(),
            };
            steps.push((answer.unwrap(), asked));
        }
        steps
    })
}

/// Asks for the design kit while another task is at it, once with a page to take and once without. The call must not
/// end before that task is done. Whether each answer took a page.
pub(super) fn kits_taken_in_turn() -> [bool; 2] {
    let mut cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "artifacts-kit");
    // The one with a build that is served. Its first step takes a page, and the fifth has none.
    let case = cases.remove(1);
    let steps: Vec<Vec<Value>> = case.argument(1);
    let app = TestApp::new(case.argument(0));
    on_one_thread(async {
        app.serve_index();
        let mut answers = [false; 2];
        for (step, answer) in [&steps[0], &steps[4]].into_iter().zip(&mut answers) {
            let changes = step[2].as_object().cloned().unwrap();
            app.world.state.lock().unwrap().extend(changes);
            let params = step[1].as_object().cloned().unwrap();
            let context = app.context();
            let tools = &app.app.artifacts;
            let artifacts = &tools.actions.artifacts;
            let place =
                artifacts.place_with(&context.app.paths.shell_folder, app.app.paths.clone());
            let kit = artifacts.design_kit(&place).unwrap();
            let mut asked =
                tokio::task::spawn_local(
                    async move { run("artifact_kit", &params, &context).await },
                );
            let other_task = async {
                let wait = std::time::Duration::from_millis(100);
                let early = tokio::time::timeout(wait, &mut asked).await;
                assert!(early.is_err(), "the call did not wait for the other task");
            };
            tools.kit_locks.with(&*kit, other_task).await;
            let told = json!(asked.await.unwrap().unwrap().unwrap());
            *answer = told["data"]["captured"].as_bool().unwrap();
        }
        answers
    })
}

/// Repeats every list of commands of a recording.
pub(super) fn replay(fixture: &str) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let app = TestApp::new(case.argument(0));
        let steps: Vec<Vec<Value>> = case.argument(1);
        let left = on_one_thread(async {
            app.serve_index();
            let disk = &app.world.disk;
            let mut before = app.world.tables();
            let mut on_disk = disk.contents();
            let mut left = Vec::new();
            for step in steps {
                let command = step[0].as_str().unwrap();
                if command == "sql" {
                    for statement in &step[1..] {
                        let database = &app.world.databases["a"];
                        database.execute_batch(statement.as_str().unwrap()).unwrap();
                    }
                    before = app.world.tables();
                    continue;
                }
                if command == "files" {
                    disk.change(&step[1]);
                    on_disk = disk.contents();
                    continue;
                }
                let members = |index: usize| step.get(index).and_then(Value::as_object).cloned();
                app.world
                    .state
                    .lock()
                    .unwrap()
                    .extend(members(2).unwrap_or_default());
                let mut entry = app.step(command, &members(1).unwrap_or_default()).await;
                let after = app.world.tables();
                let changed: Map<String, Value> = after
                    .iter()
                    .map(|(id, is)| (id.clone(), changes(&before[id], is)))
                    .filter(|(_, changed)| !changed.is_empty())
                    .map(|(id, changed)| (id, Value::Object(changed)))
                    .collect();
                if !changed.is_empty() {
                    entry.insert("changed".to_owned(), Value::Object(changed));
                }
                before = after;
                let now_on_disk = disk.contents();
                if now_on_disk != on_disk {
                    entry.insert("disk".to_owned(), now_on_disk.clone());
                }
                on_disk = now_on_disk;
                left.push(entry);
            }
            left
        });
        case.assert_returns(&left);
    }
}

type Rows = BTreeMap<i64, Map<String, Value>>;
type Tables = BTreeMap<String, Rows>;

fn tables(connection: &Connection) -> Tables {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%'";
    let mut statement = connection.prepare(sql).unwrap();
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap();
    names
        .map(|name| {
            let name = name.unwrap();
            let rows = rows(connection, &name);
            (name, rows)
        })
        .collect()
}

/// An automation's settings and an artifact's members go by name, so their order shows nowhere.
fn in_name_order(value: &Value) -> Value {
    match value {
        Value::Object(members) => json!(members.iter().collect::<BTreeMap<_, _>>()),
        Value::Array(list) => list.iter().map(in_name_order).collect(),
        value => value.clone(),
    }
}

fn rows(connection: &Connection, table: &str) -> Rows {
    let sql = format!("SELECT rowid AS row_number, * FROM \"{table}\"");
    let mut statement = connection.prepare(&sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut values = Map::new();
        for (index, column) in columns.iter().enumerate().skip(1) {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            let value = match (table, column.as_str(), value) {
                ("column_automations", "config_json", Value::String(json))
                | ("tasks", "artifacts", Value::String(json)) => {
                    let read = in_name_order(&serde_json::from_str(&json).unwrap());
                    json!(read.to_string())
                }
                (.., value) => value,
            };
            values.insert(column.clone(), value);
        }
        Ok((row.get(0)?, values))
    });
    rows.unwrap().collect::<Result<_, _>>().unwrap()
}

/// Per table, the number of each row that changed with its new values.
fn changes(before: &Tables, after: &Tables) -> Map<String, Value> {
    let mut changed = Map::new();
    let none = Rows::new();
    for (table, rows) in after {
        let old = before.get(table).unwrap_or(&none);
        let mut numbers: Vec<i64> = old.keys().chain(rows.keys()).copied().collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut list = Vec::new();
        for number in numbers {
            let Some(row) = rows.get(&number) else {
                list.push(json!([number, null]));
                continue;
            };
            let was = |column: &String| old.get(&number).and_then(|row| row.get(column));
            let columns: Map<String, Value> = row
                .iter()
                .filter(|(column, value)| was(column).unwrap_or(&Value::Null) != *value)
                .map(|(column, value)| (column.clone(), value.clone()))
                .collect();
            if !columns.is_empty() {
                list.push(json!([number, columns]));
            }
        }
        if !list.is_empty() {
            changed.insert(table.clone(), Value::Array(list));
        }
    }
    changed
}
