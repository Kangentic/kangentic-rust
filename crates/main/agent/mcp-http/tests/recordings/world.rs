//! The made-up app of `fixtures/record/world.ts`, built from the same data.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_launch::running_work::{
    ApprovalDeed, DeedVerb, NamedInQuestion, OwnerApproval, ProjectInQuestion,
};
use kangentic_agent_mcp_http::request::board_changes::BoardAsked;
use kangentic_agent_mcp_http::request::context::{
    Answering, Picture, ProjectMove, ProjectMoveAsker,
};
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_agent_mcp_http::tools::spawn_override_validation::AgentInventory;
use kangentic_agent_mcp_http::{
    CallFacts, CommandContext, CommandResponse, RequestResolver, ToolError, ToolReports,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{
    BoardRepository, RepositoryError, SwimlaneRepository, TaskRepository,
};
use kangentic_mcp_server::{Caller, McpServer, NetworkConfig, ToolHost, Tools};
use kangentic_project_boards::{NamedBoard, named_boards};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_domain::project_boards::board_with_name;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfig, Number, OrUnknown, Project, ProjectBoard, ProjectGroup,
    Swimlane, SwimlaneRole, Task,
};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::search::Model;

pub const OWN: &str = "aaaaaaaa-0000-4000-8000-000000000001";
pub const OTHER: &str = "bbbbbbbb-0000-4000-8000-000000000002";

/// Every command the original has.
static COMMANDS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let recorded = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/command-names.json"
    ));
    let recorded: Value = serde_json::from_str(&recorded.unwrap()).unwrap();
    serde_json::from_value(recorded["cases"][0]["output"].clone()).unwrap()
});

/// What `columnWithAgentState` puts after a column's name, for each state.
static AGENT_STATES: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "agent-state-columns");
    let recorded = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/agent-state-columns.json"
    ));
    let recorded: Value = serde_json::from_str(&recorded.unwrap()).unwrap();
    let words = |index: usize| {
        let printed = recorded["cases"][index]["output"].as_str().unwrap();
        printed.strip_prefix("Column").unwrap().to_owned()
    };
    let states = cases.iter().enumerate();
    states
        .map(|(index, case)| (case.argument(0), words(index)))
        .collect()
});

thread_local! {
    static HAS_DATABASE: Cell<bool> = const { Cell::new(false) };
}

/// The sessions live on the core's thread, which may wait for the database just then. Whoever asks for them
/// while it has the database waits for ever, and so does the core.
pub fn assert_no_database_is_held() {
    assert!(
        !HAS_DATABASE.get(),
        "asks the core while it has the database"
    );
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

/// What happened, in order.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Value>>>);

impl Log {
    pub fn push(&self, entry: Value) {
        lock(&self.0).push(entry);
    }

    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut lock(&self.0))
    }
}

impl ErrorReports for Log {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        // The recorder notes the tags before the reporter joins them and adds what it reads off the error.
        let is_added = |name: &str| matches!(name, "source" | "error_name" | "errno" | "syscall");
        let is_detail = |name: &str| matches!(name, "caller" | "ran_for");
        let named = |details_only: bool| -> Map<String, Value> {
            let tags = details.tags.iter();
            tags.filter(|(name, _)| !is_added(name) && is_detail(name) == details_only)
                .map(|(name, value)| (name.clone(), json!(value)))
                .collect()
        };
        self.push(json!({
            "reporter": details.tags["source"],
            "error": error.error().name,
            "tags": named(false),
            "detailTags": named(true),
        }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

pub fn merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(base), Value::Object(over)) => {
            for (key, value) in over {
                merge(base.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (base, over) => *base = over.clone(),
    }
}

pub fn project_row(fields: &Value) -> Project {
    let mut row = json!({
        "id": "p", "name": "P", "path": "/repos/p", "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-01-01T00:00:00.000Z", "created_at": "2026-01-01T00:00:00.000Z",
    });
    merge(&mut row, fields);
    serde_json::from_value(row).unwrap()
}

#[derive(Clone)]
pub struct FakeApp(Arc<Facts>);

pub struct Facts {
    pub world: Value,
    projects: Mutex<Vec<Project>>,
    databases: Mutex<BTreeMap<String, Arc<Mutex<Connection>>>>,
    pub left_groups: Mutex<Vec<ProjectGroup>>,
    pub log: Log,
    /// What was asked about a move to another project, a delete or a board, in order. The recordings say nothing of it.
    pub move_log: Log,
    /// How many answers of each list the world has given.
    given: Mutex<BTreeMap<String, usize>>,
}

impl Deref for FakeApp {
    type Target = Facts;

    fn deref(&self) -> &Facts {
        &self.0
    }
}

impl FakeApp {
    fn new(world: Value) -> Self {
        let projects: Vec<Project> = match world.get("projects").and_then(Value::as_array) {
            Some(projects) => projects.iter().map(project_row).collect(),
            None => vec![
                project_row(&json!({ "id": OWN, "name": "Kangentic", "path": "/repos/kangentic" })),
                project_row(&json!({
                    "id": OTHER, "name": "Website", "path": "/repos/website", "default_agent": "codex",
                })),
            ],
        };
        let groups = world.get("groups").cloned().unwrap_or(json!([]));
        let app = Self(Arc::new(Facts {
            databases: Mutex::default(),
            left_groups: Mutex::new(serde_json::from_value(groups).unwrap()),
            projects: Mutex::default(),
            world,
            log: Log::default(),
            move_log: Log::default(),
            given: Mutex::default(),
        }));
        for project in projects {
            app.add(project);
        }
        app
    }

    /// From now on the app has this project too, with the rows the world has for it.
    pub fn add(&self, project: Project) {
        let connection = project_in_memory(&SystemStamps).unwrap();
        for statement in self.world["sql"][&project.id]
            .as_array()
            .into_iter()
            .flatten()
        {
            connection
                .execute_batch(statement.as_str().unwrap())
                .unwrap();
        }
        lock(&self.databases).insert(project.id.clone(), Arc::new(Mutex::new(connection)));
        lock(&self.projects).push(project);
    }

    pub fn remove(&self, project_id: &str) {
        lock(&self.projects).retain(|project| project.id != project_id);
    }

    /// Gives the projects with this id another name, group or place.
    pub fn change_projects(&self, change: impl FnOnce(&mut Vec<Project>)) {
        change(&mut lock(&self.projects));
    }

    pub fn all_projects(&self) -> Vec<Project> {
        lock(&self.projects).clone()
    }

    /// The next answer of a list of the world. Its last one stays.
    pub fn next_of(&self, name: &str) -> Value {
        let mut given = lock(&self.given);
        let given = given.entry(name.to_owned()).or_default();
        let answers = self.world[name].as_array();
        let answer = answers.and_then(|answers| answers.get(*given).or(answers.last()));
        *given += 1;
        answer.cloned().unwrap_or_default()
    }

    fn agents(&self) -> Vec<Value> {
        match self.world["agents"].as_array() {
            Some(agents) => agents.clone(),
            None => vec![
                json!({ "name": "claude", "capabilities": {
                    "models": ["claude-opus-4-8"], "effortLevels": ["low", "high", "max"],
                } }),
                json!({ "name": "codex", "capabilities": {
                    "models": ["gpt-5.2"], "effortLevels": ["low", "high", "xhigh"],
                } }),
            ],
        }
    }

    fn context_of(&self, project: &Project) -> Arc<dyn CommandContext> {
        Arc::new(FakeContext {
            app: self.clone(),
            project: project.clone(),
        })
    }
}

impl ToolApp for FakeApp {
    fn projects(&self) -> Result<Vec<Project>, ToolError> {
        self.log.push(json!({ "read": "projects" }));
        match self.world["projectsFail"].as_str() {
            Some(message) => Err(ToolError::new(message)),
            None => Ok(self.all_projects()),
        }
    }

    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError> {
        Ok(lock(&self.left_groups).clone())
    }

    fn named_boards(&self, project_id: &str) -> Result<Vec<NamedBoard>, ToolError> {
        let database = Arc::clone(&lock(&self.databases)[project_id]);
        let boards = named_boards(&lock(&database));
        Ok(boards.map_err(RepositoryError::from)?)
    }

    fn config(&self) -> Result<AppConfig, ToolError> {
        let mut config = json!(AppConfig::default());
        match self.world.get("config") {
            Some(Value::Null) => return Err(ToolError::new("settings are broken")),
            Some(changes) => merge(&mut config, changes),
            None => {}
        }
        Ok(serde_json::from_value(config).unwrap())
    }

    fn command_context(
        &self,
        project_id: &str,
    ) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        let gone = self.world["gone"].as_array().into_iter().flatten();
        if gone.into_iter().any(|gone| gone == project_id) {
            return Ok(None);
        }
        let mut projects = self.all_projects().into_iter();
        let project = projects.find(|project| project.id == project_id);
        Ok(project.map(|project| self.context_of(&project)))
    }

    fn with_project_database(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError> {
        let database = Arc::clone(&lock(&self.databases)[project_id]);
        let had = HAS_DATABASE.replace(true);
        work(&lock(&database));
        HAS_DATABASE.set(had);
        Ok(())
    }

    fn default_base_branch(&self, _: &str) -> Result<String, ToolError> {
        if let Some(branch) = self.world["baseBranch"]
            .as_str()
            .filter(|branch| !branch.is_empty())
        {
            return Ok(branch.to_owned());
        }
        Ok(self.config()?.git.default_base_branch)
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.log.push(json!({ "read": "embedder" }));
        let answers = self.world["embeds"].as_str()?.to_owned();
        let log = self.log.clone();
        Some(Arc::new(Model { answers, log }))
    }
}

impl AgentInventory for FakeApp {
    fn names(&self) -> Vec<String> {
        let agents = self.agents();
        let names = agents
            .iter()
            .map(|agent| agent["name"].as_str().unwrap().to_owned());
        names.collect()
    }

    fn list(
        &self,
        cli_path_overrides: &IndexMap<String, Option<String>>,
    ) -> BoxFuture<'static, Result<Vec<AgentDetectionInfo>, ToolError>> {
        for name in self.names() {
            let path = cli_path_overrides.get(&name).and_then(Option::as_ref);
            if let Some(path) = path.filter(|path| !path.is_empty()) {
                self.log.push(json!({ "detect": name, "path": path }));
            }
        }
        let detected = |agent: &Value| {
            let mut entry = json!({
                "displayName": "", "found": true, "path": null, "version": null, "permissions": [],
                "defaultPermission": "default",
            });
            merge(&mut entry, agent);
            serde_json::from_value(entry).unwrap()
        };
        let agents = self.agents().iter().map(detected).collect();
        match self.world["listing"].as_str() {
            Some("hangs") => std::future::pending().boxed(),
            Some("fails") => async { Err(ToolError::new("no such CLI")) }.boxed(),
            _ => async { Ok(agents) }.boxed(),
        }
    }
}

struct FakeContext {
    app: FakeApp,
    project: Project,
}

fn response(answer: &Value) -> CommandResponse {
    let text = |name: &str| answer[name].as_str().map(str::to_owned);
    CommandResponse {
        success: answer["success"] != false,
        data: answer["data"].clone(),
        error: text("error"),
        message: text("message"),
        picture: answer.get("picture").map(|picture| Picture {
            base64: picture["base64"].as_str().unwrap().to_owned(),
            mime_type: picture["mimeType"].as_str().unwrap().to_owned(),
        }),
    }
}

impl CommandContext for FakeContext {
    fn run(
        &self,
        command: &str,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> Option<Answering> {
        if !COMMANDS.iter().any(|known| known == command) {
            return None;
        }
        let mut given = json!({
            "callerKind": facts.is_agent.then_some("agent"),
            "callerTaskId": facts.task_id,
            "callerSessionId": facts.session_id,
            "designRole": facts.design_role,
        });
        if let Some(task_id) = &facts.own_board_task_id {
            given["ownBoardTaskId"] = json!(task_id);
        }
        if let Some(original) = &facts.captured_original {
            assert!(original.captured);
            given["original"] = json!([original.name, original.kind, original.url]);
        }
        if let Some(kit) = &facts.captured_kit {
            given["kit"] = match kit {
                Ok(kit) => json!({ "url": kit.url }),
                Err(detail) => json!({ "detail": detail }),
            };
        }
        if facts.save_picture.is_some() {
            given["savesPictures"] = json!(true);
        }
        self.app.log.push(json!({
            "command": command, "project": self.project.id, "params": params, "facts": given,
        }));
        let picture = self.app.world["savesPicture"].as_str().map(str::to_owned);
        let saves = facts.save_picture.zip(picture);
        let log = self.app.log.clone();
        let answer = match self.app.world["answers"].get(command) {
            Some(answer) => answer.clone(),
            None => json!({ "message": format!("{command} done") }),
        };
        let answer = match answer["throws"].as_str() {
            Some(message) => Err(ToolError::new(message)),
            None => Ok(response(&answer)),
        };
        let work = async move {
            if let Some((save, picture)) = saves {
                let saved = save(picture.into_bytes()).await?;
                log.push(json!({ "saved": {
                    "filePath": saved.file_path, "fileUri": saved.file_uri, "bytes": saved.bytes,
                    "location": saved.location,
                } }));
            }
            answer
        };
        Some(work.boxed())
    }

    fn with_database(&self, work: &mut dyn FnMut(&Connection)) -> Result<(), ToolError> {
        self.app.with_project_database(&self.project.id, work)
    }

    fn board(&self, asked: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>> {
        assert_eq!(asked.project_id, self.project.id);
        self.app.move_log.push(json!({
            "board": asked.board, "ownTask": asked.own_task_id, "consequence": asked.consequence,
        }));
        let refusal = self.app.world["boardRefusal"].as_str().map(str::to_owned);
        let wanted = asked.board.unwrap_or_default();
        let mut found = Ok(None);
        let read = self.with_database(&mut |connection| {
            let boards = BoardRepository::new(connection, &SystemStamps);
            found = boards.list().map(|boards| {
                let home = boards.first().cloned();
                if wanted.is_empty() {
                    return home;
                }
                let by_id = boards.iter().find(|board| board.id == wanted);
                by_id.or(board_with_name(&boards, &wanted, None)).cloned()
            });
        });
        if matches!(found, Ok(None)) {
            // It may be one of another project.
            self.app.log.push(json!({ "read": "projects" }));
        }
        async {
            read?;
            match refusal {
                Some(refusal) => Err(ToolError::refused(refusal)),
                None => Ok(found?.unwrap()),
            }
        }
        .boxed()
    }

    fn column(&self, board_id: &str, name: Option<&str>) -> Result<Option<Swimlane>, ToolError> {
        let mut columns = Ok(Vec::new());
        self.with_database(&mut |connection| {
            columns = SwimlaneRepository::new(connection, &SystemStamps).list_for_board(board_id);
        })?;
        let wanted = name.map(str::to_lowercase);
        let is_wanted = |column: &Swimlane| match &wanted {
            Some(name) => column.name.to_lowercase() == *name,
            None => column.role == Some(OrUnknown::Known(SwimlaneRole::Todo)),
        };
        let mut columns = columns?.into_iter().filter(|column| !column.is_archived);
        Ok(columns.find(is_wanted))
    }

    fn task(&self, reference: &str) -> Result<Option<Task>, ToolError> {
        let mut found = Ok(None);
        self.with_database(&mut |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            found = match reference.trim_start_matches('#').parse::<f64>() {
                Ok(number) => tasks.get_by_display_id(Number::new(number)),
                Err(_) => tasks.get_by_id(reference),
            };
        })?;
        Ok(found?)
    }

    fn column_with_agent_state(&self, column: &str, agent_state: Option<&str>) -> String {
        let words = agent_state.map_or("", |state| AGENT_STATES[state].as_str());
        format!("{column}{words}")
    }

    fn describe_project_move(
        &self,
        asked: &ProjectMove,
        asker: ProjectMoveAsker,
    ) -> BoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>> {
        let shown =
            |project: &ProjectInQuestion| json!([project.name, project.folder_if_name_shared]);
        self.app.move_log.push(json!({
            "describe": asked.task, "from": shown(&asker.source), "to": shown(&asker.target),
            "caller": asker.task_id,
        }));
        let found = self.app.next_of("described");
        let text = |name: &str| found[name].as_str();
        let answer = if let Some(message) = text("throws") {
            Err(ToolError::new(message))
        } else if let Some(message) = text("error") {
            Err(ToolError::refused(message.to_owned()))
        } else {
            Ok(text("deed").map(|key| ApprovalDeed {
                verb: DeedVerb::Move,
                subject: "the move".to_owned(),
                key: key.to_owned(),
                done_to: NamedInQuestion::Task {
                    display_id: Number::new(4.0),
                },
                also_named: Vec::new(),
                question: format!("Do you want {key}?"),
            }))
        };
        async { answer }.boxed()
    }

    fn move_task_to_project(&self, asked: &ProjectMove, may_end_work: bool) -> Answering {
        assert_ne!(asked.target_project_id, self.project.id);
        self.app.move_log.push(json!({
            "move": asked.task, "column": asked.column, "board": asked.board,
            "mayEndWork": may_end_work,
        }));
        let answer = response(&self.app.world["moved"]);
        async { Ok(answer) }.boxed()
    }

    fn deed_approval(
        &self,
        caller_session_id: &str,
        deed: &ApprovalDeed,
    ) -> BoxFuture<'static, Result<OwnerApproval, ToolError>> {
        let asked = json!({ "ask": deed.key, "session": caller_session_id });
        self.app.move_log.push(asked);
        let answer = match self.app.next_of("approvals").as_str() {
            Some("yes") => OwnerApproval::Approved,
            Some(reply) => OwnerApproval::Unapproved {
                reply: reply.to_owned(),
            },
            None => OwnerApproval::Refused,
        };
        async { Ok(answer) }.boxed()
    }

    fn agent_paths(&self) -> AgentPaths {
        let remote = self.project.remote.as_ref().and_then(Option::as_ref);
        AgentPaths::for_project(&self.project.path, remote, Platform::current())
    }
}

/// One made-up app, and the projects of one request in it.
pub struct World {
    pub app: FakeApp,
    pub resolver: Arc<RequestResolver>,
    pub reports: Arc<ToolReports>,
    pub log: Log,
}

impl World {
    pub fn new(world: Value) -> Self {
        let app = FakeApp::new(world);
        let log = app.log.clone();
        let sink: Arc<dyn ErrorReports> = Arc::new(log.clone());
        let reports = Arc::new(ToolReports::new(&sink));
        let nobody = project_row(&json!({ "id": OWN, "name": "Kangentic" }));
        let projects = app.all_projects();
        let own = projects.iter().find(|project| project.id == OWN);
        let own = own.or(projects.first()).unwrap_or(&nobody).clone();
        let resolver = RequestResolver::new(
            Arc::new(app.clone()),
            Arc::clone(&reports),
            app.context_of(&own),
            &own.id,
            &own.name,
        );
        Self {
            app,
            resolver: Arc::new(resolver),
            reports,
            log,
        }
    }

    /// As the server tells the resolver whose agent calls.
    pub fn know_caller(&self, task_id: Option<&str>) {
        self.resolver.set_caller_task(task_id);
    }
}

type MakeTools = Box<dyn Fn() -> Tools + Send + Sync>;

/// Hands out the tools of the case at hand.
struct Host(Arc<Mutex<Option<MakeTools>>>);

impl ToolHost for Host {
    fn tools(&self, _: &Caller) -> Option<Tools> {
        lock(&self.0).as_ref().map(|make| make())
    }
}

/// Calls tools the way an agent does, over HTTP.
pub struct Agent {
    server: McpServer,
    tools: Arc<Mutex<Option<MakeTools>>>,
}

impl Agent {
    pub async fn start() -> Self {
        let tools = Arc::new(Mutex::new(None));
        let host = Arc::new(Host(Arc::clone(&tools)));
        let server = McpServer::start(host, &NetworkConfig::default())
            .await
            .unwrap();
        Self { server, tools }
    }

    /// From now on the agent has these tools.
    pub fn give(&self, tools: impl Fn() -> Tools + Send + Sync + 'static) {
        *lock(&self.tools) = Some(Box::new(tools));
    }

    /// Sends a message, or a list of them. Its answer is still to be read.
    async fn send(&self, message: &Value) -> TcpStream {
        let body = message.to_string();
        let host = self.server.base_url().strip_prefix("http://").unwrap();
        let host = host.split_once('/').map_or(host, |(host, _)| host);
        let head = format!(
            "POST /mcp/project HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.server.token(),
            body.len()
        );
        let mut connection = TcpStream::connect(host).await.unwrap();
        connection
            .write_all((head + &body).as_bytes())
            .await
            .unwrap();
        connection
    }

    async fn ask(&self, method: &str, params: Value) -> Value {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let mut connection = self.send(&message).await;
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        let mut answer: Value =
            serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {answer}"));
        assert_eq!(answer.get("error"), None, "{method}");
        answer["result"].take()
    }

    /// What a tool answers.
    pub async fn call(&self, name: &str, arguments: &Value) -> Value {
        self.ask(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
        .await
    }

    /// Calls a tool and takes the call back with the same request. No answer comes on the connection.
    pub async fn call_and_take_back(&self, name: &str, arguments: &Value) -> TcpStream {
        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        });
        let cancel = json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 },
        });
        self.send(&json!([call, cancel])).await
    }

    /// The tools as the agent reads them.
    pub async fn list(&self) -> Vec<Value> {
        serde_json::from_value(self.ask("tools/list", json!({})).await["tools"].take()).unwrap()
    }
}

/// What a call answers when its tool threw.
pub fn threw(message: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": message }], "isError": true })
}
