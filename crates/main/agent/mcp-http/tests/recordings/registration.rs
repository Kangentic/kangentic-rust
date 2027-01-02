//! The projects an agent sees, and the ones it adds.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, join_all};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::context::CommandContext;
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_agent_mcp_http::request::register_project::{
    RegistrationApp, RegistrationHosts, Registrations,
};
use kangentic_agent_mcp_http::tools::project_tools::{self, ProjectChanges};
use kangentic_agent_mcp_http::{ToolError, Toolbox};
use kangentic_config::config::{BoardApplied, BoardContentApplied, Values};
use kangentic_config::disk::{Disk, DiskError, FileStamp, Syscall};
use kangentic_port_fixtures::{Case, load};
use kangentic_project_boards::NamedBoard;
use kangentic_remote_link::protocol::messages::ReadFileResult;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_types::{
    AppConfig, Project, ProjectGroup, ProjectRemote, SshHost, SshRemoteFolderProbe,
};
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::memory::MemoryFiles;
use crate::project_deletes::Deleting;
use crate::world::{Agent, FakeApp, World, project_row};

const NEW: &str = "cccccccc-0000-4000-8000-000000000003";

/// The app of `fixtures/record/registration.ts`.
#[derive(Clone)]
struct Registering {
    app: FakeApp,
    files: Arc<MemoryFiles>,
}

/// The files of a case, as the board files are saved.
struct SavesTo {
    files: Arc<MemoryFiles>,
    refuses: bool,
}

fn refused() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}

impl Disk for SavesTo {
    fn exists(&self, path: &Path) -> bool {
        self.files.exists(&path.to_string_lossy())
    }

    fn is_link(&self, _: &Path) -> bool {
        false
    }

    fn create_folder(&self, _: &Path) -> io::Result<()> {
        Err(refused())
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files.read(&path.to_string_lossy())
    }

    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError> {
        let written = if self.refuses {
            Err(refused())
        } else {
            self.files.write(&path.to_string_lossy(), content)
        };
        written.map_err(|source| DiskError {
            syscall: Syscall::Open,
            path: PathBuf::from(path),
            target: None,
            source,
        })
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.files
            .rename(&from.to_string_lossy(), &to.to_string_lossy())
    }

    fn stamp(&self, _: &Path) -> io::Result<FileStamp> {
        Err(refused())
    }
}

impl ToolApp for Registering {
    fn projects(&self) -> Result<Vec<Project>, ToolError> {
        self.app.projects()
    }

    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError> {
        self.app.groups()
    }

    fn named_boards(&self, project_id: &str) -> Result<Vec<NamedBoard>, ToolError> {
        self.app.named_boards(project_id)
    }

    fn config(&self) -> Result<AppConfig, ToolError> {
        self.app.config()
    }

    fn command_context(
        &self,
        project_id: &str,
    ) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        self.app.command_context(project_id)
    }

    fn with_project_database(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError> {
        self.app.with_project_database(project_id, work)
    }

    fn default_base_branch(&self, project_path: &str) -> Result<String, ToolError> {
        self.app.default_base_branch(project_path)
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.app.embedder()
    }
}

impl Registering {
    fn create(&self, name: &str, path: &str, remote: Option<&ProjectRemote>) -> Project {
        self.app
            .log
            .push(json!({ "create": name, "path": path, "remote": remote }));
        let mut fields = json!({ "id": NEW, "name": name, "path": path });
        if let Some(remote) = remote {
            fields["remote"] = json!(remote);
        }
        let project = project_row(&fields);
        self.app.add(project.clone());
        project
    }

    fn hidden(&self) -> Vec<Project> {
        let hidden = self.app.world["hidden"].as_array();
        hidden.into_iter().flatten().map(project_row).collect()
    }

    fn board(&self) -> Result<(BoardApplied, Option<String>), ToolError> {
        let board = &self.app.world["board"];
        if let Some(message) = board["throws"].as_str() {
            return Err(ToolError::new(message));
        }
        let applied = BoardApplied {
            is_applied: board["applied"] != false,
            warnings: serde_json::from_value(board["warnings"].clone()).unwrap_or_default(),
        };
        Ok((
            applied,
            board["defaultBaseBranch"].as_str().map(str::to_owned),
        ))
    }
}

impl RegistrationApp for Registering {
    fn project(&self, project_id: &str) -> Result<Option<Project>, ToolError> {
        let mut projects = self.app.all_projects().into_iter();
        Ok(projects.find(|project| project.id == project_id))
    }

    fn projects_with_hidden(&self) -> Result<Vec<Project>, ToolError> {
        let mut projects = self.app.all_projects();
        projects.extend(self.hidden());
        Ok(projects)
    }

    fn projects_on_host(&self, host_id: &str) -> Result<Vec<Project>, ToolError> {
        let mut projects = self.projects_with_hidden()?;
        projects.retain(|project| {
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            remote.is_some_and(|remote| remote.host_id == host_id)
        });
        Ok(projects)
    }

    fn hosts(&self) -> Option<Arc<dyn RegistrationHosts>> {
        self.app.world.get("hosts")?;
        Some(Arc::new(self.clone()))
    }

    fn is_git_repo<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, bool> {
        let folder = folder.trim_end_matches(['/', '\\']);
        let found = self.files.exists(&format!("{folder}/.git"));
        async move { found }.boxed()
    }

    fn git_output<'a>(
        &'a self,
        folder: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> BoxFuture<'a, Option<String>> {
        async move {
            // The original waits here for the program, so a request beside this one goes on.
            tokio::task::yield_now().await;
            let timeout = u64::try_from(timeout.as_millis()).unwrap();
            let entry = json!({ "git": arguments, "folder": folder, "timeoutMs": timeout });
            self.app.log.push(entry);
            let printed = self.app.world["git"][arguments[0]].as_str();
            printed.map(str::to_owned)
        }
        .boxed()
    }

    fn create_here<'a>(
        &'a self,
        folder: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Project, ToolError>> {
        async move {
            tokio::task::yield_now().await;
            Ok(self.create(name, folder, None))
        }
        .boxed()
    }

    fn create_on_host<'a>(
        &'a self,
        name: &'a str,
        remote: ProjectRemote,
    ) -> BoxFuture<'a, Result<Project, ToolError>> {
        async move { Ok(self.create(name, "/shell/app", Some(&remote))) }.boxed()
    }

    fn ensure_local_ignores<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        async {}.boxed()
    }

    fn apply_board(&self, project_id: &str, folder: &str) -> Result<BoardApplied, ToolError> {
        self.app
            .log
            .push(json!({ "apply": project_id, "folder": folder }));
        Ok(self.board()?.0)
    }

    fn apply_board_content(
        &self,
        project_id: &str,
        content: &str,
    ) -> Result<BoardContentApplied, ToolError> {
        self.app
            .log
            .push(json!({ "apply": project_id, "content": content }));
        let (applied, default_base_branch) = self.board()?;
        Ok(BoardContentApplied {
            applied,
            default_base_branch,
        })
    }

    fn board_base_branch(&self, _: &str) -> Option<String> {
        self.app.world["baseBranch"].as_str().map(str::to_owned)
    }

    fn remember_host_team_file(&self, folder: &str, content: Option<String>) {
        self.app
            .log
            .push(json!({ "remember": content, "folder": folder }));
    }

    fn project_overrides(&self, _: &str) -> Option<Values> {
        self.app.world["overrides"].as_object().cloned()
    }

    fn save_project_overrides(&self, folder: &str, overrides: Values) {
        self.app
            .log
            .push(json!({ "save": overrides, "folder": folder }));
    }

    fn project_overrides_written<'a>(&'a self, _: &'a str) -> BoxFuture<'a, bool> {
        let is_written = self.app.world["overridesFail"] != true;
        async move { is_written }.boxed()
    }

    fn sync_mcp_config(&self, project_id: &str, _: &str) {
        self.app.log.push(json!({ "sync": project_id }));
    }

    fn project_list_changed(&self) {
        self.app.log.push(json!({ "listChanged": true }));
    }
}

fn host_row(fields: &Value) -> SshHost {
    let mut row = json!({
        "id": "", "name": "", "destination": "dev@box", "key_path": null, "key_created": false,
        "created_at": "", "removed_at": null, "reveal_pending": false,
    });
    for (name, value) in fields.as_object().unwrap() {
        row[name] = value.clone();
    }
    serde_json::from_value(row).unwrap()
}

impl RegistrationHosts for Registering {
    fn list(&self) -> Result<Vec<SshHost>, ToolError> {
        let hosts = self.app.world["hosts"].as_array().unwrap();
        Ok(hosts.iter().map(host_row).collect())
    }

    fn by_id(&self, host_id: &str) -> Result<Option<SshHost>, ToolError> {
        Ok(self.list()?.into_iter().find(|host| host.id == host_id))
    }

    fn probe<'a>(
        &'a self,
        host_id: &'a str,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<SshRemoteFolderProbe, ToolError>> {
        self.app
            .log
            .push(json!({ "probe": folder, "hostId": host_id }));
        let probe = serde_json::from_value(self.app.world["probe"].clone()).unwrap();
        async move { Ok(probe) }.boxed()
    }

    fn read_file<'a>(
        &'a self,
        host_id: &'a str,
        path: &'a str,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<ReadFileResult, ToolError>> {
        self.app
            .log
            .push(json!({ "readFile": path, "hostId": host_id, "most": max_bytes }));
        let file = match self.app.world.get("hostFile") {
            Some(file) => file.clone(),
            None => json!({ "exists": false }),
        };
        let answer = match file["throws"].as_str() {
            Some(message) => Err(ToolError::new(message)),
            None => Ok(serde_json::from_value(file).unwrap()),
        };
        async move { answer }.boxed()
    }
}

/// What adds and deletes projects, on the disk of a case.
pub fn project_changes(
    world: &World,
    case: Option<(Arc<MemoryFiles>, Platform)>,
) -> ProjectChanges {
    let (files, platform) = case.unwrap_or_else(|| {
        (
            Arc::new(MemoryFiles::new(&BTreeMap::new())),
            Platform::Linux,
        )
    });
    let app = Registering {
        app: world.app.clone(),
        files: Arc::clone(&files),
    };
    let disk = SavesTo {
        files: Arc::clone(&files),
        refuses: world.app.world["writeFails"] == true,
    };
    ProjectChanges {
        registrations: Arc::new(Registrations::new(
            Arc::new(app),
            files,
            Arc::new(disk),
            platform,
        )),
        deletes: Arc::new(Deleting(world.app.clone())),
    }
}

async fn registered(agent: &Agent, case: &Case, platform: Platform) -> Value {
    let mut setup: Value = case.argument(0);
    // A key without a value is no key.
    setup
        .as_object_mut()
        .unwrap()
        .retain(|_, value: &mut Value| !value.is_null());
    let world = World::new(setup);
    let (app, log) = (world.app.clone(), world.log.clone());
    let files = Arc::new(MemoryFiles::new(case.files()));
    let changes = project_changes(&world, Some((Arc::clone(&files), platform)));
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        project_tools::register(&mut tools, &world.resolver, &changes, None);
        tools.finish().unwrap()
    });
    let before = agent.call("kangentic_list_projects", &json!({})).await;
    let requests: Vec<Map<String, Value>> = case.argument(1);
    let requests: Vec<Value> = requests
        .into_iter()
        .map(|mut request| {
            request.retain(|_, value| !value.is_null());
            json!(request)
        })
        .collect();
    let answers = requests
        .iter()
        .map(|request| agent.call("kangentic_register_project", request));
    let mut results = join_all(answers).await;
    // Equal calls that go out together arrive in any order. The one that added the project was recorded first.
    if requests.windows(2).all(|pair| pair[0] == pair[1]) {
        results.sort_by_key(|result| result["isError"] == true);
    }
    let after = agent.call("kangentic_list_projects", &json!({})).await;
    let mut log = log.take();
    log.retain(|entry| entry.get("read").is_none());
    let projects = app.all_projects().into_iter();
    let mut local = projects.map(|project| format!("{}/kangentic.local.json", project.path));
    let local = local.find_map(|file| files.read(&file).ok());
    let local = local.map(|text| String::from_utf8(text).unwrap());
    json!({ "before": before, "results": results, "after": after, "log": log, "local": local })
}

#[tokio::test]
async fn adds_a_project_as_the_original_does() {
    let agent = Agent::start().await;
    for case in load(env!("CARGO_MANIFEST_DIR"), "registrations") {
        case.assert_returns(&registered(&agent, &case, Platform::Linux).await);
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "registrations-windows") {
        case.assert_returns(&registered(&agent, &case, Platform::Windows).await);
    }
}

#[tokio::test]
async fn shows_the_projects_there_are() {
    let agent = Agent::start().await;
    for case in load(env!("CARGO_MANIFEST_DIR"), "listed-projects") {
        let world = World::new(case.argument(0));
        let changes = project_changes(&world, None);
        agent.give(move || {
            let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
            project_tools::register(&mut tools, &world.resolver, &changes, None);
            tools.finish().unwrap()
        });
        let result = agent.call("kangentic_list_projects", &json!({})).await;
        case.assert_returns(&result);
    }
}

/// Each project with its group and, when it has several, its boards. A project that cannot be read is listed without them.
#[tokio::test]
async fn shows_the_groups_and_the_boards() {
    let agent = Agent::start().await;
    for case in load(env!("CARGO_MANIFEST_DIR"), "newer/places-listed") {
        let world = World::new(case.argument(0));
        let (changes, log) = (project_changes(&world, None), world.log.clone());
        agent.give(move || {
            let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
            project_tools::register(&mut tools, &world.resolver, &changes, None);
            tools.finish().unwrap()
        });
        let result = agent.call("kangentic_list_projects", &json!({})).await;
        case.assert_returns(&json!({ "result": result, "log": log.take() }));
    }
}

/// A file over what is read from a host is cut, so it is not applied, and the agent is told why.
#[tokio::test]
async fn keeps_the_default_columns_when_the_file_of_the_host_is_too_large() {
    let agent = Agent::start().await;
    let cases = load(env!("CARGO_MANIFEST_DIR"), "registrations");
    let case = cases
        .into_iter()
        .find(|case| case.argument::<Value>(0)["hostFile"]["content"] == "x")
        .unwrap();
    let mut setup: Value = case.argument(0);
    setup["hostFile"]["content"] = json!("x".repeat(1_000_000));
    let world = World::new(setup);
    let files = Arc::new(MemoryFiles::new(case.files()));
    let changes = project_changes(&world, Some((files, Platform::Linux)));
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        project_tools::register(&mut tools, &world.resolver, &changes, None);
        tools.finish().unwrap()
    });
    let request = json!({ "path": "~/app", "host": "build box" });
    let result = agent.call("kangentic_register_project", &request).await;
    let warning = "kangentic.json is 1 MB or larger, more than Kangentic reads from a host. The default columns were kept.";
    let board = &result["structuredContent"]["board"];
    assert_eq!(board["warnings"], json!([warning]), "{result}");
    assert_eq!(board["source"], json!("default columns"));
}
