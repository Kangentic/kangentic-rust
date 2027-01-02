//! An app made of answers. It writes down what it is asked.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use indexmap::IndexMap;
use kangentic_agent_commands::app::MovedSettings;
use kangentic_agent_common::Platform;
use kangentic_agent_core::project_context::{
    AgentLinks, AgentMessages, AgentMove, AgentSlotSessions, Approvals, BoardRows, ContextApp,
    ContextError, ProjectContext, PrunedProfiles, PullRequestLinks, RunningAgents, SavedFiles,
    TaskWork, ToolCommands,
};
use kangentic_agent_launch::running_work::{ApprovalDeed, ApprovalTask, OwnerApproval};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::board_changes::BoardAsked;
use kangentic_agent_mcp_http::request::context::{
    CallFacts, CommandResponse, ProjectMove, ProjectMoveAsker,
};
use kangentic_app_traits::{Announcements, PartError, Projects, Settings};
use kangentic_artifacts::outside::TaskLocks;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_config::config::{BoardFileError, PrunedReferences, Values};
use kangentic_config::outside::Later;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_pr::linking::PrLinkRequest;
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostCommandAccess};
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, PathPresence, RemoveFilesResult,
};
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    AppConfig, ArtifactsConfig, BoardPromptChange, BoardPromptChangeResult, BoardPromptFiles,
    GitTaskChangesResult, PrLinkResult, Project, ProjectBoard, Swimlane, SwimlaneRole, Task,
    TaskSetRuntimeOverrideResult,
};
use kangentic_workflows::agent::agent_app::Background;
use serde_json::{Map, Value, json};

use super::bench::Log;
use super::rows::project;

#[derive(Clone)]
pub struct World {
    log: Log,
    answers: Value,
    settings: AppConfig,
    open: Option<String>,
    /// What project `p1` has besides its name and folder.
    project: Value,
    window_is_gone: bool,
}

pub fn failure(text: &str) -> ContextError {
    ContextError::App(text.into())
}

impl World {
    pub fn new(scene: &Value, log: Log) -> Self {
        let mut settings = json!(AppConfig::default());
        for (name, members) in scene["settings"].as_object().unwrap_or(&Map::new()) {
            // Not every section has defaults.
            if settings[name].is_null() {
                settings[name] = json!({});
            }
            let section = settings[name].as_object_mut().unwrap();
            section.extend(members.as_object().unwrap().clone());
        }
        let extra = &scene["project"];
        Self {
            log,
            answers: scene["answers"].clone(),
            settings: serde_json::from_value(settings).unwrap(),
            open: scene["open"].as_str().map(str::to_owned),
            project: if extra.is_null() {
                json!({})
            } else {
                extra.clone()
            },
            window_is_gone: scene["windowGone"] == json!(true),
        }
    }

    pub fn app(&self) -> ContextApp {
        let shared = Arc::new(self.clone());
        let own = Rc::new(self.clone());
        ContextApp {
            platform: Platform::Windows,
            projects: shared.clone(),
            settings: shared.clone(),
            files: own.clone(),
            announcements: shared.clone(),
            domains: own.clone(),
            sessions: own.clone(),
            rows: own.clone(),
            messages: own.clone(),
            approvals: own.clone(),
            running_agents: own.clone(),
            task_work: own.clone(),
            task_services: own.clone(),
            task_ends: own.clone(),
            task_artifacts: own.clone(),
            task_locks: shared.clone(),
            pull_requests: own.clone(),
            retrieval: shared,
            hosts: Arc::new(|host_id| {
                Some(Arc::new(OneHost(host_id.to_owned())) as Arc<dyn HostAccess>)
            }),
            background: own,
            commands: Rc::new(NoCommands),
            project_boards: Rc::new(|| panic!("no board is changed here")),
            priority_levels: None,
            issue_link_servers: Rc::new(IssueLinkServers::default),
            port_forwards: Rc::new(|| None),
        }
    }

    /// An answer, `null` when the scene has none.
    fn answer(&self, name: &str) -> Result<Value, String> {
        let told = &self.answers[name];
        if let Some(text) = told["$throws"].as_str() {
            return Err(text.to_owned());
        }
        if told["$after"].is_null() {
            return Ok(told.clone());
        }
        Ok(told["$value"].clone())
    }

    /// Writes a question down, and answers it.
    pub fn ask(&self, question: Value) -> Result<Value, String> {
        let name = question[0].as_str().unwrap().to_owned();
        self.log.add(question);
        self.answer(&name)
    }

    /// Writes a question down once it is polled, and answers it when the scene says.
    pub fn later(
        &self,
        question: Value,
    ) -> impl Future<Output = Result<Value, String>> + Send + use<> {
        let world = self.clone();
        async move {
            let name = question[0].as_str().unwrap().to_owned();
            world.log.add(question);
            if let Some(after) = world.answers[&name]["$after"].as_u64() {
                tokio::time::sleep(Duration::from_millis(after)).await;
                world.log.add(json!([format!("{name} settles")]));
            }
            world.answer(&name)
        }
    }

    fn state(&self, question: Value) -> Result<TaskAgentState, ContextError> {
        let state = self.ask(question).map_err(|text| failure(&text))?;
        Ok(match state.as_str().unwrap() {
            "running" => TaskAgentState::Running,
            "queued" => TaskAgentState::Queued,
            other => panic!("no state {other}"),
        })
    }
}

impl Projects for World {
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError> {
        Ok(match project_id {
            "p1" => Some(project("p1", &self.project)),
            "p2" => Some(project("p2", &json!({}))),
            _ => None,
        })
    }

    fn has_any(&self) -> Result<bool, PartError> {
        Ok(true)
    }

    fn current(&self) -> Option<String> {
        self.open.clone()
    }
}

impl Settings for World {
    fn load(&self) -> AppConfig {
        self.log.add(json!(["settings"]));
        self.settings.clone()
    }

    fn effective(&self, project_path: Option<&str>) -> AppConfig {
        self.log.add(json!(["effective settings", project_path]));
        self.settings.clone()
    }

    fn save_artifacts(&self, _artifacts: ArtifactsConfig) -> bool {
        panic!("no tool saves these")
    }
}

impl Announcements for World {
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]) {
        if self.window_is_gone {
            return;
        }
        let mut event = vec![json!("push"), json!(channel)];
        event.extend_from_slice(arguments);
        self.log.add(Value::Array(event));
    }

    fn broadcast(&self, channel: &str, _: &[Value]) {
        panic!("{channel} is not told this way")
    }

    fn board_changed(&self, event: BoardChanged) {
        let BoardChanged {
            project_id,
            change,
            ids,
        } = event;
        let event = json!({ "projectId": project_id, "change": change, "ids": ids });
        self.log.add(json!(["board event", event]));
    }
}

impl SavedFiles for World {
    fn board_base_branch(&self, project_path: &str) -> Option<String> {
        let branch = self
            .ask(json!(["board base branch", project_path]))
            .unwrap();
        branch.as_str().map(str::to_owned)
    }

    fn board_profiles(&self, project_path: &str) -> Vec<Values> {
        let profiles = self.ask(json!(["profiles", project_path])).unwrap();
        serde_json::from_value(profiles).unwrap_or_default()
    }

    fn catch_up<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), ContextError>> {
        unreachable!("the commands ask for it, and none runs here")
    }

    fn set_board_profiles(
        &self,
        profiles: Vec<Values>,
        project_path: &str,
    ) -> Result<(), BoardFileError> {
        let saved = self.ask(json!(["save profiles", profiles, project_path]));
        saved
            .map(drop)
            .map_err(|text| BoardFileError::Unreadable(RefusalError::new(text)))
    }

    /// The real one is `config`'s, and proven there. This one takes out what the scene's only deleted column
    /// has in its only profile: an entry, and the target of another.
    fn prune_deleted_column(&self, column: &DeletedColumn, project_path: &str) -> PrunedProfiles {
        let before = self.board_profiles(project_path);
        let mut after = before.clone();
        let columns = after[0]["columns"].as_object_mut().unwrap();
        if columns.shift_remove(&column.id).is_none() {
            return PrunedProfiles::default();
        }
        let other = columns["c2"].as_object_mut().unwrap();
        other.shift_remove("planExitTarget");
        // The original's context reads the profiles again before it saves.
        self.board_profiles(project_path);
        if let Err(error) = self.set_board_profiles(after.clone(), project_path) {
            // `config` writes this line.
            let line = format!("[BOARD_CONFIG] Deleted column left in Board Profiles: {error}");
            self.log.add(json!(["warn", line]));
            return PrunedProfiles::default();
        }
        let taken_out = PrunedReferences {
            removed_entries: 1,
            cleared_plan_exit_targets: 1,
        };
        PrunedProfiles {
            taken_out,
            before,
            after,
        }
    }

    fn prompts(&self, project_path: &str) -> BoardPromptFiles {
        serde_json::from_value(self.ask(json!(["prompts", project_path])).unwrap()).unwrap()
    }

    fn change_prompts(
        &self,
        project_path: &str,
        change: &BoardPromptChange,
    ) -> Result<BoardPromptChangeResult, BoardFileError> {
        let result = self
            .ask(json!(["change prompts", project_path, change]))
            .unwrap();
        Ok(serde_json::from_value(result).unwrap())
    }

    fn write_board(&self, project_id: &str, project_path: &str) -> Option<String> {
        let reason = self
            .ask(json!(["write board file", project_id, project_path]))
            .unwrap();
        reason.as_str().map(str::to_owned)
    }

    fn remove_local_column(&self, project_id: &str, project_path: &str, column_id: &str) {
        let event = json!(["remove local column", project_id, project_path, column_id]);
        self.ask(event).unwrap();
    }

    fn save_label_colors(&self, colors: &IndexMap<String, String>) {
        let changes = json!({ "backlog": { "labelColors": colors } });
        self.ask(json!(["save settings", changes])).unwrap();
    }
}

impl AgentLinks for World {
    fn report_domains(&self, urls: &[&str]) {
        self.ask(json!(["report domains", urls, "agent"])).unwrap();
    }
}

impl AgentSlotSessions for World {
    fn slots_in_use(&self) -> usize {
        3
    }

    fn queued(&self) -> usize {
        2
    }

    fn work_turn_started_at(&self, session_id: &str) -> Option<i64> {
        self.ask(json!(["turn started", session_id]))
            .unwrap()
            .as_i64()
    }

    fn drain_queue(&self) {
        self.ask(json!(["drain queue"])).unwrap();
    }
}

impl BoardRows for World {
    fn column_of_task(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<String>, ContextError> {
        let row = self.ask(json!(["task row", project_id, task_id])).unwrap();
        Ok(row["swimlane_id"].as_str().map(str::to_owned))
    }

    fn column_name(
        &self,
        project_id: &str,
        column_id: &str,
    ) -> Result<Option<String>, ContextError> {
        let row = self
            .ask(json!(["column row", project_id, column_id]))
            .unwrap();
        Ok(row["name"].as_str().map(str::to_owned))
    }
}

impl AgentMessages for World {
    fn agent_state(
        &self,
        project_id: &str,
        task: &Task,
        role: Option<SwimlaneRole>,
    ) -> Result<TaskAgentState, ContextError> {
        self.state(json!(["agent state", project_id, task.id, role]))
    }

    fn note_edit(
        &self,
        project_id: &str,
        task: &Task,
        note: &str,
    ) -> Result<TaskAgentState, ContextError> {
        self.state(json!(["edit note", project_id, task.id, note]))
    }

    fn deliver_after_move(
        &self,
        project_id: &str,
        task_id: &str,
        column_name: &str,
        message: &str,
    ) {
        let event = json!(["deliver message", project_id, task_id, column_name, message]);
        let delivering = self.later(event);
        tokio::task::spawn_local(async move { delivering.await.unwrap() });
    }

    fn is_owners_call(&self, session_id: Option<String>) -> LocalBoxFuture<'static, bool> {
        let asked = self.later(json!(["owner asked", session_id]));
        Box::pin(async move { asked.await.unwrap() == json!(true) })
    }
}

impl PullRequestLinks for World {
    fn link<'a>(
        &'a self,
        _task_id: &'a str,
        _request: &'a PrLinkRequest,
    ) -> LocalBoxFuture<'a, Result<PrLinkResult, PartError>> {
        panic!("no recording links one")
    }

    fn link_promoted<'a>(
        &'a self,
        _project_id: &'a str,
        _task_id: &'a str,
        _external_url: &'a str,
        _project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, PartError>> {
        panic!("no recording links one")
    }

    fn is_pull_request_url(&self, _url: &str) -> bool {
        panic!("no recording links one")
    }
}

/// No recording gets to the commands.
struct NoCommands;

impl ToolCommands for NoCommands {
    fn run(
        &self,
        _project: ProjectContext,
        command: String,
        _params: Map<String, Value>,
        _facts: CallFacts,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        panic!("{command} is not run here")
    }

    fn describe_project_move(
        &self,
        _source: ProjectContext,
        _target: ProjectContext,
        _asked: ProjectMove,
        _asker: ProjectMoveAsker,
    ) -> LocalBoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>> {
        panic!("no task moves here")
    }

    fn move_task_to_project(
        &self,
        _source: ProjectContext,
        _target: ProjectContext,
        _asked: ProjectMove,
        _may_end_work: bool,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        panic!("no task moves here")
    }

    fn find_board(
        &self,
        _project: ProjectContext,
        _asked: BoardAsked,
    ) -> LocalBoxFuture<'static, Result<ProjectBoard, ToolError>> {
        panic!("no board is looked for here")
    }
}

impl Approvals for World {
    fn resolve<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        let approval = self.later(json!(["approval", caller_session_id, tasks]));
        Box::pin(async move {
            let approval = approval.await.unwrap();
            assert_eq!(approval["kind"], json!("unapproved"));
            let reply = approval["reply"].as_str().unwrap().to_owned();
            OwnerApproval::Unapproved { reply }
        })
    }

    /// No recording gets here. It says what it was asked.
    fn resolve_deed<'a>(
        &'a self,
        caller_session_id: &'a str,
        deed: &'a ApprovalDeed,
    ) -> LocalBoxFuture<'a, OwnerApproval> {
        let reply = format!("{caller_session_id}: {}", deed.question);
        Box::pin(async { OwnerApproval::Unapproved { reply } })
    }
}

impl RunningAgents for World {
    fn profiles_changed(&self, previous: &[Values], profiles: &[Values], project_id: &str) {
        self.ask(json!(["spread profiles", previous, profiles, project_id]))
            .unwrap();
    }

    /// The columns are written down by what a recording says of them.
    fn column_changed(&self, project_id: &str, before: &Swimlane, after: &Swimlane) {
        let named = |column: &Swimlane| json!({ "id": column.id, "name": column.name });
        let changes = self.ask(json!([
            "column changes",
            project_id,
            named(before),
            named(after)
        ]));
        let spread = json!([
            "spread column",
            "MCP_UPDATE_COLUMN",
            changes.unwrap(),
            project_id
        ]);
        self.ask(spread).unwrap();
    }

    fn apply_task_settings<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
        task_id: &'a str,
        moved: MovedSettings,
    ) -> LocalBoxFuture<'a, Result<TaskSetRuntimeOverrideResult, ContextError>> {
        let moved = json!({ "model": moved.model, "effort": moved.effort });
        let applied = self.later(json!([
            "apply settings",
            project_id,
            project_path,
            task_id,
            moved
        ]));
        Box::pin(async move {
            let result = applied.await.map_err(|text| failure(&text))?;
            Ok(serde_json::from_value(result).unwrap())
        })
    }
}

impl TaskWork for World {
    fn move_task(&self, asked: AgentMove) -> LocalBoxFuture<'static, Result<(), ContextError>> {
        let world = self.clone();
        Box::pin(async move {
            let mut options = Map::new();
            if asked.mover_is_task_agent {
                options.insert("moverIsTaskAgent".to_owned(), json!(true));
            }
            if let Some(session_id) = asked.mover_session_id {
                options.insert("moverSessionId".to_owned(), json!(session_id));
            }
            if asked.carries_message {
                options.insert("carriesMessage".to_owned(), json!(true));
            }
            let (project_id, project_path) = (asked.project_id, asked.project_path);
            let question = json!([
                "move",
                asked.input,
                "agent",
                project_id,
                project_path,
                options
            ]);
            world.ask(question).map_err(|text| failure(&text))?;
            let learned = asked.owner_requested.await;
            world.log.add(json!(["move learns", learned]));
            let ended = world.later(json!(["move ends"])).await;
            ended.map(drop).map_err(|text| failure(&text))
        })
    }

    fn changes<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<GitTaskChangesResult, ContextError>> {
        let task = json!({ "projectId": project_id, "taskId": task_id });
        let changes = self.later(json!(["task changes", task, { "commitWebLinks": false }]));
        Box::pin(async move {
            let changes = changes.await.map_err(|text| failure(&text))?;
            Ok(serde_json::from_value(changes).unwrap())
        })
    }
}

struct HeldLock(Log, String);

impl Drop for HeldLock {
    fn drop(&mut self) {
        self.0.add(json!(["unlock", self.1]));
    }
}

impl TaskLocks for World {
    fn lock(&self, task_id: &str) -> BoxFuture<'static, Box<dyn Send>> {
        let (log, task_id) = (self.log.clone(), task_id.to_owned());
        Box::pin(async move {
            log.add(json!(["lock", task_id]));
            Box::new(HeldLock(log, task_id)) as Box<dyn Send>
        })
    }
}

impl RetrievalCalls for World {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        assert_eq!(timeout, CallTimeout::Interactive);
        let asked = self.later(json!(["ask index", method, params]));
        Box::pin(async move { asked.await.map_err(CallError::Unavailable) })
    }

    fn notify_running(&self, method: &'static str, _params: Value) {
        panic!("{method} wants an answer")
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

impl Background for World {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(work);
    }
}

struct OneHost(String);

type HostAnswer<T> = kangentic_remote_link::Later<kangentic_remote_hosts::error::Result<T>>;

impl HostCommandAccess for OneHost {
    fn run_command(&self, _request: HostCommandRequest) -> HostAnswer<HostCommandResult> {
        panic!("only its name is asked for")
    }
}

impl HostAccess for OneHost {
    fn host_id(&self) -> &str {
        &self.0
    }

    fn path_presence(&self, _paths: Vec<String>) -> HostAnswer<Vec<PathPresence>> {
        panic!("only its name is asked for")
    }

    fn remove_files(&self, _paths: Vec<String>) -> HostAnswer<RemoveFilesResult> {
        panic!("only its name is asked for")
    }

    fn listening_ports(&self) -> HostAnswer<Vec<u16>> {
        panic!("only its name is asked for")
    }
}
