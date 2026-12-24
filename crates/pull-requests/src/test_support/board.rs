//! Plays a recording that `fixtures/linking-world.ts` made: a real board, a platform and a git that answer from
//! a script, and a time that only passes when a step says so.

use std::collections::HashMap;
use std::fmt::{Debug, Write as _};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use kangentic_agent_common::clock::Clock;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics_push::analytics::umami::UmamiProps;
use kangentic_analytics_push::analytics::usage::{FlagWriter, UsageAnalytics, UsageEvents};
use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;
use kangentic_analytics_push::outside::{self as analytics_outside, SystemFiles};
use kangentic_boards_github_linear::error::{BoardError, DefectKind};
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::TaskRepository;
use kangentic_diagnostics::artifacts::ArtifactError;
use kangentic_diagnostics::artifacts::outside::{
    Announcements, ProjectDatabases, Projects, Sessions, Settings,
};
use kangentic_diagnostics::project_log::current_project_log;
use kangentic_git_core::Git;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{
    AppConfig, ArtifactsConfig, Number, PRCheck, PRChecks, PRCreateBlock, Project, Session, Task,
};
use rusqlite::types::{Value as Cell, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::time::Instant;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber, span};

use super::play::failure_of;
use super::{Answer, ScriptedGit};
use crate::git_actions::action_target::GitActionError;
use crate::linking::{
    LinkPrOptions, OnLinked, PrLinkRequest, PrLinkResult, PrLinks, PrLinksParts, TaskLock, TaskLocks,
};
use crate::refresh_scheduler::PrRefreshScheduler;
use crate::registry::PullRequestRegistry;
use crate::report::PrReporter;
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrLookupCaller, PrResolveOptions, ResolvedPr,
    Supported,
};
use crate::shared::errors::PrError;
use crate::shared::remotes::{GitRemote, Remotes};

const START: i64 = 1_767_225_600_000;
const APP: &str = "https://git.test/team/app.git";

/// `Board`
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Board {
    tasks: Vec<Map<String, Value>>,
    /// The outer `None` is the app's own remote.
    #[serde(default, deserialize_with = "present")]
    remotes: Option<Option<Vec<String>>>,
    #[serde(default)]
    answers: Vec<Vec<Value>>,
    #[serde(default)]
    git: Map<String, Value>,
    board_base: Option<String>,
    #[serde(default)]
    lacks: Vec<String>,
}

fn present<'text, D: serde::Deserializer<'text>, T: Deserialize<'text>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Everything around the links, for one case.
pub(crate) struct BoardWorld {
    /// The repository, because git is asked nothing in a folder that is not there. It reads as `/repo`.
    _folder: TempDir,
    pub root: String,
    remotes: Option<Vec<String>>,
    answers: Mutex<Vec<(String, Vec<Value>)>>,
    settings: AppConfig,
    board_base: Option<String>,
    lacks: Vec<String>,
    /// The projects that have a database. One that was deleted has none.
    databases: Mutex<HashMap<String, Connection>>,
    before: Mutex<Vec<Map<String, Value>>>,
    pub current: Mutex<Option<String>>,
    asked: Mutex<Vec<String>>,
    features_used: Mutex<Vec<String>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    started: Instant,
}

impl BoardWorld {
    /// A board in a folder of its own.
    pub fn open(board: &Value) -> Arc<Self> {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("wt")).unwrap();
        let root = folder.path().to_str().unwrap().replace('\\', "/");
        let board = read(in_place(board, &root));
        Arc::new(Self::new(folder, root, board))
    }

    fn new(folder: TempDir, root: String, board: Board) -> Self {
        let mut settings = serde_json::to_value(AppConfig::default()).unwrap();
        let git = settings["git"].as_object_mut().unwrap();
        git.insert("prAutoRefresh".to_owned(), false.into());
        git.insert("prBypassCountsAsReady".to_owned(), false.into());
        git.extend(board.git);
        let answers = board.answers.into_iter().map(|mut answers| {
            let part = answers.remove(0).as_str().unwrap().to_owned();
            (part, answers)
        });
        let databases = ["p", "q"].map(|id| (id.to_owned(), project_in_memory(&SystemStamps).unwrap()));
        let world = Self {
            _folder: folder,
            root,
            remotes: board.remotes.unwrap_or_else(|| Some(vec![APP.to_owned()])),
            answers: Mutex::new(answers.collect()),
            settings: serde_json::from_value(settings).unwrap(),
            board_base: board.board_base,
            lacks: board.lacks,
            databases: Mutex::new(HashMap::from(databases)),
            before: Mutex::default(),
            current: Mutex::new(Some("p".to_owned())),
            asked: Mutex::default(),
            features_used: Mutex::default(),
            locks: Mutex::default(),
            started: Instant::now(),
        };
        world.set_up(board.tasks);
        *world.before.lock().unwrap() = world.rows();
        world
    }

    /// `setUp`
    fn set_up(&self, tasks: Vec<Map<String, Value>>) {
        let databases = self.databases.lock().unwrap();
        let connection = &databases["p"];
        connection.execute_batch("DELETE FROM swimlanes").unwrap();
        for (position, (id, role)) in [("todo", Some("todo")), ("doing", None), ("done", Some("done"))]
            .into_iter()
            .enumerate()
        {
            let sql = "INSERT INTO swimlanes (id, name, role, position, created_at) VALUES (?, ?, ?, ?, 't')";
            connection
                .execute(sql, (id, id, role, i64::try_from(position).unwrap()))
                .unwrap();
        }
        for (position, task) in tasks.into_iter().enumerate() {
            let mut row = json!({
                "title": format!("Task {}", task["id"].as_str().unwrap()),
                "swimlane_id": "doing",
                "position": position,
                "display_id": position + 1,
                "created_at": "t",
                "updated_at": "t",
            });
            let row = row.as_object_mut().unwrap();
            row.extend(task);
            let columns: Vec<&str> = row.keys().map(String::as_str).collect();
            let marks = vec!["?"; columns.len()].join(", ");
            let sql = format!("INSERT INTO tasks ({}) VALUES ({marks})", columns.join(", "));
            let cells = row.values().map(|value| match value {
                Value::Null => Cell::Null,
                Value::String(text) => Cell::Text(text.clone()),
                number => Cell::Integer(number.as_i64().unwrap()),
            });
            connection.execute(&sql, params_from_iter(cells)).unwrap();
        }
    }

    fn rows(&self) -> Vec<Map<String, Value>> {
        let databases = self.databases.lock().unwrap();
        let Some(connection) = databases.get("p") else {
            return Vec::new();
        };
        let mut statement = connection.prepare("SELECT * FROM tasks ORDER BY rowid").unwrap();
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let rows = statement.query_map([], |row| {
            let cells = columns.iter().enumerate().map(|(index, column)| {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(number) => number.into(),
                    ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
                    other => panic!("{column} is {other:?}"),
                };
                Ok((column.clone(), value))
            });
            cells.collect()
        });
        rows.unwrap().collect::<Result<_, _>>().unwrap()
    }

    /// The columns that changed since the last step, by task.
    fn changes(&self) -> Value {
        let after = self.rows();
        let mut before = self.before.lock().unwrap();
        let mut changed = Map::new();
        for (index, row) in after.iter().enumerate() {
            let old = before.get(index);
            let columns: Map<String, Value> = row
                .iter()
                .filter(|(column, value)| {
                    *column != "updated_at" && old.map(|old| &old[column.as_str()]) != Some(*value)
                })
                .map(|(column, value)| (column.clone(), value.clone()))
                .collect();
            if !columns.is_empty() {
                changed.insert(row["id"].as_str().unwrap().to_owned(), columns.into());
            }
        }
        *before = after;
        changed.into()
    }

    fn note(&self, line: impl Into<String>) {
        self.asked.lock().unwrap().push(line.into());
    }

    fn reply_to(&self, line: String) -> Option<Value> {
        self.note(line.clone());
        let mut answers = self.answers.lock().unwrap();
        let (_, left) = answers
            .iter_mut()
            .find(|(part, _)| line.contains(part.as_str()))?;
        Some(if left.len() > 1 {
            left.remove(0)
        } else {
            left[0].clone()
        })
    }

    fn git_answer(&self, line: &str) -> Answer {
        match self.reply_to(line.to_owned()) {
            Some(Value::String(printed)) => Answer::printed(&printed),
            Some(failed) => Answer::failed(1, failed["stderr"].as_str().unwrap()),
            None => Answer::failed(1, "no"),
        }
    }

    /// What the platform answers, or how it fails.
    async fn answer(&self, line: String) -> Result<Value, PrError> {
        let reply = self.reply_to(line).unwrap_or_else(|| json!({}));
        if let Some(after) = reply["after"].as_u64() {
            tokio::time::sleep(Duration::from_millis(after)).await;
        }
        let Some(failure) = reply["fails"].as_str() else {
            return Ok(reply);
        };
        let text = reply["text"].as_str().unwrap().to_owned();
        Err(match failure {
            "transient" => PrError::Transient(text),
            "unavailable" => PrError::Unavailable(text),
            "sign-in" => PrError::SignInRequired { host: text },
            "refused" => PrError::CreateRefused { output: text },
            "panics" => panic!("{text}"),
            _ => PrError::Board(BoardError::Defect {
                kind: DefectKind::Type,
                message: text,
            }),
        })
    }

    fn has(&self, method: &str) -> bool {
        !self.lacks.iter().any(|lacking| lacking == method)
    }

    /// One of the lookups. `None` when the platform does not have it.
    fn lookup(
        &self,
        method: &str,
        line: String,
        options: PrResolveOptions,
    ) -> Supported<'_, Option<ResolvedPr>> {
        if !self.has(method) {
            return None;
        }
        Some(Box::pin(async move {
            let caller = options.lookup_caller.map_or("nobody", PrLookupCaller::as_str);
            let is_bypassing = options.bypass_counts_as_ready == Some(true);
            let bypassing = if is_bypassing { " bypassing" } else { "" };
            let reply = self.answer(format!("{line} for {caller}{bypassing}")).await?;
            let part = |name: &str| reply.get(name).cloned();
            let Some(number) = part("number") else {
                return Ok(None);
            };
            let repository = reply["repository"].as_str().unwrap_or("team/app");
            Ok(Some(ResolvedPr {
                url: format!("https://git.test/{repository}/pull/{number}"),
                number: read(number),
                state: read(part("state").unwrap_or_else(|| "open".into())),
                base_ref_name: None,
                updated_at: None,
                merge_readiness: part("ready").map(read),
                head: part("head").map(read),
            }))
        }))
    }
}

/// A value with the folder of the repository in the place of `/repo`.
pub(crate) fn in_place(value: &Value, root: &str) -> Value {
    let text = value.to_string().replace("\"/repo", &format!("\"{root}"));
    serde_json::from_str(&text).unwrap()
}

pub(crate) fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{value}: {error}"))
}

/// What is between `https://git.test/` and `end`.
fn repository_before<'text>(url: &'text str, end: &str) -> Option<&'text str> {
    url.strip_prefix("https://git.test/")?.strip_suffix(end)
}

fn pull_of(url: &str) -> Option<(&str, i64)> {
    let (repository, number) = repository_before(url, "")?.rsplit_once("/pull/")?;
    Some((repository, number.parse().ok()?))
}

/// The platform of the recording.
struct Platform(Arc<BoardWorld>);

impl PrConnector for Platform {
    fn name(&self) -> &'static str {
        "Git"
    }

    fn matches_remote(&self, remote_urls: &[String]) -> bool {
        remote_urls.iter().any(|url| url.contains("git.test"))
    }

    fn matches_command(&self, command_detail: &str) -> bool {
        command_detail.contains("open-pull")
    }

    fn extract(&self, scrollback: &str) -> Option<DetectedPr> {
        let starts = scrollback.match_indices("https://git.test/");
        let found = starts.filter_map(|(start, _)| {
            let text = &scrollback[start..];
            let after = text.find("/pull/")? + "/pull/".len();
            let digits = text[after..].bytes().take_while(u8::is_ascii_digit).count();
            let url = &text[..after + digits];
            let (repository, number) = pull_of(url)?;
            let is_name = |character: char| character.is_ascii_alphanumeric() || "_/-".contains(character);
            repository.chars().all(is_name).then(|| DetectedPr {
                url: url.to_owned(),
                number: Number::from(number),
            })
        });
        found.last()
    }

    fn pull_request_repository(&self, url: &str) -> Option<Option<String>> {
        Some(pull_of(url).map(|(repository, _)| repository.to_owned()))
    }

    fn remote_repository(&self, remote_url: &str) -> Option<Option<String>> {
        let lacks = self.0.lacks.iter().any(|lacking| lacking == "remoteRepository");
        (!lacks).then(|| repository_before(remote_url, ".git").map(str::to_owned))
    }

    fn commit_web_url(&self, remote_urls: &[String], sha: &str) -> Option<String> {
        let lacks = self.0.lacks.iter().any(|lacking| lacking == "commitWebUrl");
        let url = remote_urls[0].trim_end_matches(".git");
        (!lacks).then(|| format!("{url}/commit/{sha}"))
    }

    fn verifies_commit_ownership(&self) -> bool {
        let lacks = |lacking: &String| lacking == "verifiesCommitOwnership";
        !self.0.lacks.iter().any(lacks)
    }

    fn resolve_for_branch<'call>(
        &'call self,
        repo_cwd: &'call str,
        branch_name: &'call str,
        base_branch: Option<&'call str>,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        let base = base_branch.unwrap_or("any");
        let line = format!("{repo_cwd}> branch {branch_name} into {base}");
        self.0.lookup("resolveForBranch", line, options)
    }

    fn resolve_by_number<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        let line = format!("{repo_cwd}> number {pr_number}");
        self.0.lookup("resolveByNumber", line, options)
    }

    fn resolve_by_commit<'call>(
        &'call self,
        repo_cwd: &'call str,
        commit_sha: &'call str,
        branch_hint: Option<&'call str>,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        let hint = branch_hint.unwrap_or("any");
        let line = format!("{repo_cwd}> commit {commit_sha} of {hint}");
        self.0.lookup("resolveByCommit", line, options)
    }

    fn resolve_by_url<'call>(
        &'call self,
        url: &'call str,
        repo_cwd: &'call str,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        self.0
            .lookup("resolveByUrl", format!("{repo_cwd}> url {url}"), options)
    }

    fn list_checks<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
    ) -> Supported<'call, Option<PRChecks>> {
        self.0.has("listChecks").then(|| -> BoxFuture<'call, _> {
            Box::pin(async move {
                let reply = self
                    .0
                    .answer(format!("{repo_cwd}> checks of {pr_number}"))
                    .await?;
                Ok(reply.get("list").cloned().map(read))
            })
        })
    }

    fn fetch_check_log<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
        check: &'call PRCheck,
        max_units: usize,
    ) -> Supported<'call, Option<String>> {
        let line = format!("{repo_cwd}> log of {} of {pr_number} up to {max_units}", check.id);
        Some(Box::pin(async move {
            Ok(self.0.answer(line).await?["log"].as_str().map(str::to_owned))
        }))
    }

    fn create_pull_request<'call>(
        &'call self,
        repo_cwd: &'call str,
        input: &'call PrCreateInput,
    ) -> Supported<'call, PrCreated> {
        let PrCreateInput {
            head,
            base,
            title,
            body,
            draft,
        } = input;
        let input = json!({ "head": head, "base": base, "title": title, "body": body, "draft": draft });
        self.0.has("createPullRequest").then(|| -> BoxFuture<'call, _> {
            Box::pin(async move {
                let number = self.0.answer(format!("{repo_cwd}> create {input}")).await?["number"].clone();
                Ok(PrCreated {
                    url: format!("https://git.test/team/app/pull/{number}"),
                    number: read(number),
                })
            })
        })
    }

    fn create_blocked_reason<'call>(
        &'call self,
        repo_cwd: &'call str,
    ) -> Supported<'call, Option<PRCreateBlock>> {
        Some(Box::pin(async move {
            let reply = self.0.answer(format!("{repo_cwd}> blocked")).await?;
            Ok(reply.get("blocked").cloned().map(read))
        }))
    }
}

impl Remotes for BoardWorld {
    fn read_remotes<'call>(&'call self, _repo_cwd: &'call str) -> BoxFuture<'call, Option<Vec<GitRemote>>> {
        Box::pin(async { Some(super::remotes_of(self.remotes.as_ref()?)) })
    }
}

impl Clock for BoardWorld {
    fn now_ms(&self) -> i64 {
        START + i64::try_from(self.started.elapsed().as_millis()).unwrap()
    }
}

impl analytics_outside::Clock for BoardWorld {
    fn now(&self) -> i64 {
        self.now_ms()
    }
}

impl ProjectDatabases for BoardWorld {
    fn with_existing(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ArtifactError> {
        if let Some(connection) = self.databases.lock().unwrap().get(project_id) {
            work(connection);
        }
        Ok(())
    }

    fn with_project(&self, project_id: &str, work: &mut dyn FnMut(&Connection)) -> Result<(), ArtifactError> {
        if project_id == "broken" {
            return Err(Caught::named("Error", "no database").into());
        }
        self.with_existing(project_id, work)
    }
}

impl Projects for BoardWorld {
    fn get(&self, project_id: &str) -> Result<Option<Project>, ArtifactError> {
        let name = match project_id {
            "p" => "App",
            "q" => "Other",
            _ => return Ok(None),
        };
        Ok(Some(Project {
            id: project_id.to_owned(),
            name: name.to_owned(),
            path: self.root.clone(),
            github_url: None,
            default_agent: "claude".to_owned(),
            default_model: None,
            default_effort: None,
            group_id: None,
            position: Number::from(0),
            remote: None,
            last_opened: String::new(),
            created_at: String::new(),
        }))
    }

    fn has_any(&self) -> Result<bool, ArtifactError> {
        Ok(true)
    }

    fn current(&self) -> Option<String> {
        self.current.lock().unwrap().clone()
    }
}

impl Settings for BoardWorld {
    fn load(&self) -> AppConfig {
        self.settings.clone()
    }

    fn effective(&self, project_path: Option<&str>) -> AppConfig {
        assert_eq!(project_path, Some(self.root.as_str()));
        self.load()
    }

    fn save_artifacts(&self, _artifacts: ArtifactsConfig) -> bool {
        panic!("nothing here saves a setting")
    }
}

#[async_trait]
impl Sessions for BoardWorld {
    fn get(&self, _session_id: &str) -> Option<Session> {
        None
    }

    fn agent_name(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn project_id(&self, session_id: &str) -> Option<String> {
        session_id.starts_with("session").then(|| "p".to_owned())
    }

    fn task_id(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn design_agent_for(&self, _session_id: &str) -> Option<String> {
        None
    }

    async fn raw_scrollback(
        &self,
        _session_id: &str,
        _tail_characters: Option<usize>,
    ) -> Result<String, ArtifactError> {
        panic!("nothing here reads a terminal")
    }
}

impl Announcements for BoardWorld {
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]) {
        let sent = [&[json!(channel)], arguments].concat();
        self.note(format!("send {}", Value::from(sent)));
    }

    fn broadcast(&self, _channel: &str) {
        panic!("nothing here tells every window")
    }

    fn board_changed(&self, event: BoardChanged) {
        let event = json!({ "projectId": event.project_id, "change": event.change, "ids": event.ids });
        self.note(format!("changed {event}"));
    }
}

impl TaskLocks for BoardWorld {
    fn lock<'call>(&'call self, task_id: &'call str) -> BoxFuture<'call, TaskLock> {
        let mut locks = self.locks.lock().unwrap();
        let lock = Arc::clone(locks.entry(task_id.to_owned()).or_default());
        Box::pin(async { Box::new(lock.lock_owned().await) as TaskLock })
    }
}

impl UsageEvents for BoardWorld {
    fn track_event(&self, name: &str, _props: Option<UmamiProps>) {
        self.features_used.lock().unwrap().push(name.to_owned());
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl ErrorReports for BoardWorld {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        // The recorder's SQLite has another name for a database that was closed. The error's text is gone here.
        let is_closed = !self.databases.lock().unwrap().contains_key("p");
        let name = if is_closed {
            Some("Error".to_owned())
        } else {
            error.error().name.clone()
        };
        let name = name.unwrap_or_default();
        self.note(format!("report {} {name}", details.tags["stage"]));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct NoFlags;

impl FlagWriter for NoFlags {
    fn write(&self, _path: PathBuf, _text: String) {}
}

/// Notes what the crate logs, with the project the line is about.
struct Log(Arc<BoardWorld>);

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("kangentic_pull_requests")
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}

    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        let level = match *event.metadata().level() {
            Level::ERROR => "error",
            Level::WARN => "warn",
            _ => "info",
        };
        let project = current_project_log().map(|project| format!(" {}", project.name));
        self.0
            .note(format!("{level}{}: {}", project.unwrap_or_default(), message.0));
    }

    fn enter(&self, _span: &span::Id) {}

    fn exit(&self, _span: &span::Id) {}
}

/// The links of a case, and what plays its steps.
#[derive(Clone)]
struct Player {
    world: Arc<BoardWorld>,
    links: PrLinks,
    scheduler: PrRefreshScheduler,
}

/// The links of a board, with this git.
pub(crate) fn links_of(world: &Arc<BoardWorld>, git: Git) -> PrLinks {
    let reports = Arc::new(PrReporter::new(world.clone()));
    let platform: Arc<dyn PrConnector> = Arc::new(Platform(Arc::clone(world)));
    let registry = PullRequestRegistry::of(vec![platform], world.clone(), Arc::clone(&reports));
    let board_base = world.board_base.clone();
    let usage = UsageAnalytics::new(
        world.clone(),
        world.clone(),
        Arc::new(SystemFiles),
        Box::new(NoFlags),
    );
    PrLinks::new(PrLinksParts {
        registry: Arc::new(registry),
        remotes: world.clone(),
        git,
        clock: world.clone(),
        databases: world.clone(),
        projects: world.clone(),
        settings: world.clone(),
        board_default_base_branch: Arc::new(move |_path| board_base.clone()),
        sessions: world.clone(),
        announcements: world.clone(),
        locks: world.clone(),
        usage: Arc::new(usage),
        reports,
    })
}

impl Player {
    fn new(world: Arc<BoardWorld>) -> Self {
        let script = Arc::clone(&world);
        let git = ScriptedGit::local(move |line| script.git_answer(line)).git;
        let links = links_of(&world, git);
        Self {
            world,
            scheduler: PrRefreshScheduler::new(links.clone()),
            links,
        }
    }

    fn noting(&self, what: &'static str) -> OnLinked {
        let world = Arc::clone(&self.world);
        Arc::new(move |task| world.note(format!("{what} {}", task.id)))
    }

    /// `run` of `playBoard`.
    async fn run(&self, step: &str, given: &[Value]) -> Result<Value, GitActionError> {
        let (world, links) = (&self.world, &self.links);
        let text = |index: usize| given.get(index).and_then(Value::as_str);
        let first = text(0).unwrap_or_default();
        Ok(match step {
            "link" => result_json(&links.link_pr(options_of(&given[0])).await?),
            "link with" => {
                let more = &given[1];
                let path = more
                    .get("projectPath")
                    .map_or(Some(world.root.as_str()), Value::as_str);
                let mut request = PrLinkRequest::new("p", path, self.noting("linked"));
                request.force = more["force"] == true;
                request.repoll_in_flight_verdict = more["repollInFlightVerdict"] == true;
                request.on_repoll_linked = more
                    .get("onRepollLinked")
                    .is_none()
                    .then(|| self.noting("linked later"));
                result_json(&links.link_pr_for_task(first, &request).await?)
            }
            "auto" => {
                links.auto_link_pr_for_task(first, text(1));
                Value::Null
            }
            "pushed" => {
                links
                    .record_pushed_branch_for_session(first, text(1).unwrap())
                    .await?;
                Value::Null
            }
            "forget" => {
                let databases = world.databases.lock().unwrap();
                let tasks = TaskRepository::new(&databases["p"], &SystemStamps);
                let mut snapshot = serde_json::to_value(tasks.get_by_id(first).unwrap().unwrap()).unwrap();
                if let Some(Value::Object(changes)) = given.get(1) {
                    snapshot.as_object_mut().unwrap().extend(changes.clone());
                }
                let snapshot: Task = read(snapshot);
                links
                    .forget_pr_link_on_todo_reset(&tasks, &snapshot, "p")
                    .unwrap()
                    .into()
            }
            "promote" => {
                let linking = links.link_promoted_pull_request("p", first, text(1), text(2));
                json!(linking.await?.and_then(|task| task.pr_url))
            }
            "checks" => json!(links.list_task_pr_checks(first, text(1)).await?),
            "checks message" => {
                let sent = links.failed_checks_message(first, text(1), 20_000).await?;
                json!([sent.count, sent.message])
            }
            "eligible" => {
                let tasks = links.list_refresh_eligible_tasks(first);
                tasks.into_iter().map(|task| task.id).collect::<Vec<_>>().into()
            }
            "checked" => json!(links.last_pr_check_at(first).map(|at| at - START)),
            "cancel" => {
                match text(0) {
                    Some(task_id) => links.cancel_verdict_repolls_for_task(task_id),
                    None => links.cancel_pending_verdict_repolls(),
                }
                Value::Null
            }
            "start" => {
                let project = Projects::get(&**world, first)?;
                self.scheduler.start_for_project(&project.unwrap());
                Value::Null
            }
            "stop" => {
                self.scheduler.stop(text(0));
                Value::Null
            }
            "open" => {
                *world.current.lock().unwrap() = text(0).map(str::to_owned);
                Value::Null
            }
            "sql" => {
                world.databases.lock().unwrap()["p"].execute_batch(first).unwrap();
                Value::Null
            }
            "delete project" => {
                world.databases.lock().unwrap().remove("p");
                Value::Null
            }
            other => panic!("{other}"),
        })
    }

    /// `outcomeOf`
    async fn outcome(&self, step: &str, given: &[Value]) -> Value {
        match self.run(step, given).await {
            Ok(answer) => json!({ "answer": answer }),
            Err(error) => json!({ "failure": told(&error) }),
        }
    }
}

/// An error as `outcomeOf` tells it.
pub(crate) fn told(error: &GitActionError) -> Value {
    let name = match error {
        GitActionError::Board(error) => {
            let error = error.caught();
            let name = error.error().name.clone();
            return json!({ "name": name, "message": error.to_string(), "output": null });
        }
        GitActionError::Platform(error) => return failure_of(error),
        GitActionError::Refused(_) => "RefusalError",
        GitActionError::Git(error) => panic!("{error:?}"),
    };
    json!({ "name": name, "message": error.to_string(), "output": null })
}

fn options_of(given: &Value) -> LinkPrOptions {
    let text = |name: &str| given[name].as_str().map(str::to_owned);
    let caller = match given["caller"].as_str() {
        None => PrLookupCaller::Person,
        Some("agent") => PrLookupCaller::Agent,
        Some(other) => panic!("{other}"),
    };
    LinkPrOptions {
        project_id: text("projectId"),
        task_id: text("taskId"),
        session_id: text("sessionId"),
        branch_name: text("branchName"),
        scrollback: text("scrollback"),
        force: given["force"] == true,
        bypass_throttle: given["bypassThrottle"] == true,
        preserve_link_on_not_found: given["preserveLinkOnNotFound"] == true,
        ..LinkPrOptions::new(caller)
    }
}

/// `resultOf`
fn result_json(result: &PrLinkResult) -> Value {
    let task = result.task.as_ref();
    let task = task.map(|task| json!([task.id, task.pr_number, task.pr_state, task.pr_merge_readiness]));
    json!([result.status, task, result.message])
}

/// Plays one case, and tells what each step asked, answered and changed.
async fn play(board: Value, steps: Value) -> Vec<Value> {
    let world = BoardWorld::open(&board);
    let root = world.root.clone();
    let steps: Vec<Vec<Value>> = read(in_place(&steps, &root));
    let _logging = tracing::subscriber::set_default(Log(Arc::clone(&world)));
    let player = Player::new(Arc::clone(&world));
    let mut told = Vec::new();
    // The steps that end later. They are told after what was asked, because how the two mix is chance.
    let ends: Arc<Mutex<Vec<String>>> = Arc::default();
    for (index, step) in steps.into_iter().enumerate() {
        world.asked.lock().unwrap().clear();
        let name = step[0].as_str().unwrap().to_owned();
        let mut told_here = Map::new();
        if name == "wait" {
            let milliseconds = step[1].as_u64().unwrap();
            tokio::time::sleep(Duration::from_millis(milliseconds)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
        } else {
            // `None` once the next step may come, and then an outcome is noted.
            let outcome = Arc::new(Mutex::new(Some(Value::Null)));
            let (ending, playing, ends) = (Arc::clone(&outcome), player.clone(), Arc::clone(&ends));
            tokio::spawn(async move {
                let ended = playing.outcome(&name, &step[1..]).await;
                match &mut *ending.lock().unwrap() {
                    Some(outcome) => *outcome = ended,
                    None => ends.lock().unwrap().push(format!("ended {index} {ended}")),
                }
            });
            tokio::time::sleep(Duration::from_millis(1)).await;
            let ended = outcome.lock().unwrap().take().unwrap();
            told_here = match ended {
                Value::Object(ended) => ended,
                _ => Map::from_iter([("goesOn".to_owned(), true.into())]),
            };
        }
        let mut told_step = Map::new();
        let mut asked = std::mem::take(&mut *world.asked.lock().unwrap());
        asked.append(&mut ends.lock().unwrap());
        told_step.insert("asked".to_owned(), asked.into());
        told_step.extend(told_here);
        told_step.insert("changes".to_owned(), world.changes());
        told.push(told_step);
    }
    player.scheduler.stop(None);

    let told = json!(told).to_string();
    // It counts the feature when it links one, and at no other time.
    let has_linked = told.contains("Linked PR #");
    assert_eq!(!world.features_used.lock().unwrap().is_empty(), has_linked);
    // The app's SQLite and the recorder's have words of their own for a database that was closed.
    let told = told
        .replace(&root, "/repo")
        .replace(
            "TypeError: The database connection is not open",
            "Error: database is not open",
        )
        .replace("The database connection is not open", "database is not open")
        .replace(
            r#""name\":\"TypeError\",\"message\":\"database"#,
            r#""name\":\"Error\",\"message\":\"database"#,
        );
    serde_json::from_str(&told).unwrap()
}

/// Plays every case of a recording.
pub(crate) async fn replay_board(recording: &str) {
    tokio::time::pause();
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        case.assert_returns(&play(case.argument(0), case.argument(1)).await);
    }
}

/// Plays a board that is in no recording, for what the original cannot do.
pub(crate) async fn play_board(board: Value, steps: Value) -> Vec<Value> {
    tokio::time::pause();
    play(board, steps).await
}
