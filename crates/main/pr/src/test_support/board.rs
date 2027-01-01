//! Plays a recording that `fixtures/linking-world.ts` made: a real board, a platform and a git that answer from
//! a script, and a time that only passes when a step says so.

use std::collections::HashMap;
use std::fmt::{Debug, Write as _};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform as System;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles as SystemDisk;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{FlagWriter, UsageAnalytics, UsageEvents};
use kangentic_analytics::outside::{self as analytics_outside, SystemFiles};
use kangentic_app_traits::{
    Announcements, PartError, ProjectDatabases, Projects, Sessions, Settings,
};
use kangentic_boards_shared::error::{BoardError, DefectKind};
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::TaskRepository;
use kangentic_diagnostics::logs::project_log::current_project_log;
use kangentic_git_core::Git;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_worktrees::disk::DiskError;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_port_fixtures::load;
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::{
    ActivityState, AppConfig, ArtifactsConfig, Number, PRCheck, PRChecks, PRCreateBlock,
    PrLinkResult, Project, Session, SessionStatus, Task,
};
use parking_lot::ReentrantMutex;
use rusqlite::types::{Value as Cell, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::time::Instant;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber, span};

use super::agents::{delivery_of, drafts_of};
use super::play::failure_of;
use super::{Answer, NoTelemetry, ScriptedGit};
use crate::agent_delivery::AgentDelivery;
use crate::git_actions::action_target::{
    GitActionError, GitActionSessions, GitActions, GitActionsParts,
};
use crate::git_actions::actions::GitActionsReporter;
use crate::git_actions::draft_text::DraftWriter;
use crate::linking::{
    LinkPrOptions, OnLinked, PrLinkRequest, PrLinks, PrLinksParts, ProjectContext, TaskLock,
    TaskLocks,
};
use crate::refresh_scheduler::PrRefreshScheduler;
use crate::registry::{PullRequestRegistry, WorktreePullRequests};
use crate::report::PrReporter;
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrLookupCaller, PrResolveOptions,
    ResolvedPr, Supported,
};
use crate::shared::errors::PrError;
use crate::shared::remotes::{GitRemote, Remotes};

const START: i64 = 1_767_225_600_000;
const APP: &str = "https://git.test/team/app.git";
/// What the work state of a checkout is read with. The crate git-worktrees proves which reads those are, so a step
/// on a checkout does not note them.
const WORK_STATE: [&str; 8] = [
    "git --no-optional-locks status",
    "git rev-list --count",
    "git for-each-ref",
    "git rev-parse --verify --quiet",
    "git merge-tree",
    "git merge-base",
    "git diff-tree",
    "git cat-file",
];

/// A project's database, which one thread may hold twice, as in the app.
type SharedDatabase = Arc<ReentrantMutex<Connection>>;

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
    /// Its columns are on a second board of the project. No recording has this.
    #[serde(default)]
    is_second_board: bool,
    #[serde(default)]
    sessions: Vec<Value>,
    paste_fails: Option<String>,
    #[serde(default)]
    helper: Value,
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
    sessions: Mutex<Vec<Value>>,
    pub paste_fails: Option<String>,
    /// The Automation agent, or null.
    pub helper: Value,
    /// The projects that have a database. One that was deleted has none.
    databases: Mutex<HashMap<String, SharedDatabase>>,
    before: Mutex<Vec<Map<String, Value>>>,
    pub current: Mutex<Option<String>>,
    asked: Mutex<Vec<String>>,
    /// A step on a checkout runs.
    is_on_checkout: AtomicBool,
    features_used: Mutex<Vec<String>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The task locks a step holds.
    held: Mutex<Vec<tokio::sync::OwnedMutexGuard<()>>>,
    started: Instant,
}

impl BoardWorld {
    /// A board in a folder of its own.
    pub fn open(board: &Value) -> Arc<Self> {
        let folder = tempfile::tempdir().unwrap();
        for name in ["wt", "temp"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        let root = folder.path().to_str().unwrap().replace('\\', "/");
        let board = read(in_place(board, &root));
        Arc::new(Self::new(folder, root, board))
    }

    fn temp_directory(&self) -> String {
        format!("{}/temp", self.root)
    }

    fn new(folder: TempDir, root: String, board: Board) -> Self {
        let mut settings = serde_json::to_value(AppConfig::default()).unwrap();
        let git = settings["git"].as_object_mut().unwrap();
        git.insert("prAutoRefresh".to_owned(), false.into());
        git.insert("prBypassCountsAsReady".to_owned(), false.into());
        git.extend(board.git);
        if !board.helper.is_null() {
            let model = (board.helper["lacks"] != "model").then_some("small");
            settings["automation"] = json!({ "agent": "helper", "model": model, "effort": "low" });
        }
        let answers = board.answers.into_iter().map(|mut answers| {
            let part = answers.remove(0).as_str().unwrap().to_owned();
            (part, answers)
        });
        let databases = ["p", "q"].map(|id| {
            let connection = project_in_memory(&SystemStamps).unwrap();
            (id.to_owned(), Arc::new(ReentrantMutex::new(connection)))
        });
        let world = Self {
            _folder: folder,
            root,
            remotes: board.remotes.unwrap_or_else(|| Some(vec![APP.to_owned()])),
            answers: Mutex::new(answers.collect()),
            settings: serde_json::from_value(settings).unwrap(),
            board_base: board.board_base,
            lacks: board.lacks,
            sessions: Mutex::new(board.sessions),
            paste_fails: board.paste_fails,
            helper: board.helper,
            databases: Mutex::new(HashMap::from(databases)),
            before: Mutex::default(),
            current: Mutex::new(Some("p".to_owned())),
            asked: Mutex::default(),
            is_on_checkout: AtomicBool::default(),
            features_used: Mutex::default(),
            locks: Mutex::default(),
            held: Mutex::default(),
            started: Instant::now(),
        };
        world.set_up(board.tasks);
        if board.is_second_board {
            world.run_sql(
                "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't'); \
                UPDATE swimlanes SET board_id = 'bugs'",
            );
        }
        *world.before.lock().unwrap() = world.rows();
        world
    }

    /// The database of a project, unless that was deleted.
    pub fn database(&self, project_id: &str) -> Option<SharedDatabase> {
        self.databases.lock().unwrap().get(project_id).cloned()
    }

    /// What a recording says of a session.
    pub fn session(&self, session_id: &str) -> Value {
        let sessions = self.sessions.lock().unwrap();
        let mut sessions = sessions.iter();
        sessions
            .find(|session| session["id"] == session_id)
            .unwrap()
            .clone()
    }

    /// Reads rows of the project `p` as JSON. None when it was deleted.
    fn query(&self, sql: &str) -> Vec<Map<String, Value>> {
        let Some(database) = self.database("p") else {
            return Vec::new();
        };
        let connection = database.lock();
        let mut statement = connection.prepare(sql).unwrap();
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

    /// The rows of a table as lists, which are gone from it then.
    fn take_rows(&self, columns: &str, table: &str) -> Vec<Value> {
        let rows = self.query(&format!("SELECT {columns} FROM {table}"));
        if !rows.is_empty() {
            self.run_sql(&format!("DELETE FROM {table}"));
        }
        rows.into_iter()
            .map(|row| row.into_values().collect())
            .collect()
    }

    fn run_sql(&self, sql: &str) {
        let database = self.database("p").unwrap();
        database.lock().execute_batch(sql).unwrap();
    }

    /// `setUp`
    fn set_up(&self, tasks: Vec<Map<String, Value>>) {
        let database = self.database("p").unwrap();
        let connection = database.lock();
        connection.execute_batch("DELETE FROM swimlanes").unwrap();
        for (position, (id, role)) in [
            ("todo", Some("todo")),
            ("doing", None),
            ("done", Some("done")),
        ]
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
            let sql = format!(
                "INSERT INTO tasks ({}) VALUES ({marks})",
                columns.join(", ")
            );
            let cells = row.values().map(|value| match value {
                Value::Null => Cell::Null,
                Value::String(text) => Cell::Text(text.clone()),
                number => Cell::Integer(number.as_i64().unwrap()),
            });
            connection.execute(&sql, params_from_iter(cells)).unwrap();
        }
    }

    fn rows(&self) -> Vec<Map<String, Value>> {
        self.query("SELECT * FROM tasks ORDER BY rowid")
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

    pub fn note(&self, line: impl Into<String>) {
        self.asked.lock().unwrap().push(line.into());
    }

    fn reply_to(&self, folder: Option<&str>, line: &str) -> Option<Value> {
        let is_on_checkout = self.is_on_checkout.load(Ordering::Relaxed);
        if !is_on_checkout || !WORK_STATE.iter().any(|read| line.starts_with(read)) {
            self.note(match folder {
                Some(folder) => format!("{}> {line}", folder.replace('\\', "/")),
                None => line.to_owned(),
            });
        }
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

    /// What git does. While it runs, a session may start or the board may change.
    fn git_answer(&self, folder: Option<&str>, line: &str) -> Answer {
        if line == "git rev-parse HEAD --abbrev-ref HEAD" {
            return self.commit_and_branch(folder);
        }
        if line.split(' ').any(|argument| argument == "remote") {
            let Some(remotes) = &self.remotes else {
                return Answer::failed(128, "no");
            };
            let listed = super::remotes_of(remotes);
            let lines = listed
                .iter()
                .map(|GitRemote { name, url }| format!("{name}\t{url} (fetch)\n"));
            return Answer::printed(&lines.collect::<String>());
        }
        let line = match line.split_once(" -F ") {
            Some((command, file)) => {
                format!("{command} -F <{}>", fs::read_to_string(file).unwrap())
            }
            None => line.to_owned(),
        };
        let reply = match self.reply_to(folder, &line) {
            Some(Value::String(printed)) => return Answer::printed(&printed),
            Some(reply) => reply,
            None => return Answer::failed(1, "no"),
        };
        if let Some(sql) = reply["sql"].as_str() {
            self.run_sql(sql);
        }
        for session in self.sessions.lock().unwrap().iter_mut() {
            if session["id"] == reply["starts"] {
                session["status"] = "running".into();
            }
        }
        if let Some(printed) = reply["prints"].as_str() {
            return Answer::printed(printed);
        }
        Answer::Ends {
            code: reply["exitCode"].as_i64().unwrap_or(1),
            stdout: reply["stdout"].as_str().unwrap_or_default().to_owned(),
            stderr: reply["stderr"].as_str().unwrap().to_owned(),
        }
    }

    /// The port asks for both at once. The recordings have the two questions of the original.
    fn commit_and_branch(&self, folder: Option<&str>) -> Answer {
        let mut printed = Vec::new();
        for line in ["git rev-parse --abbrev-ref HEAD", "git rev-parse HEAD"] {
            match self.git_answer(folder, line) {
                Answer::Ends {
                    code: 0, stdout, ..
                } => printed.push(stdout.trim().to_owned()),
                failed => return failed,
            }
        }
        printed.reverse();
        Answer::printed(&printed.join("\n"))
    }

    /// What the platform answers, or how it fails.
    pub async fn answer(&self, line: String) -> Result<Value, PrError> {
        let reply = self.reply_to(None, &line).unwrap_or_else(|| json!({}));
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
            let caller = options
                .lookup_caller
                .map_or("nobody", PrLookupCaller::as_str);
            let is_bypassing = options.bypass_counts_as_ready == Some(true);
            let bypassing = if is_bypassing { " bypassing" } else { "" };
            let reply = self
                .answer(format!("{line} for {caller}{bypassing}"))
                .await?;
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
        // Without the control codes, as the real platforms do.
        let scrollback = strip_ansi_control_codes(scrollback);
        let starts = scrollback.match_indices("https://git.test/");
        let found = starts.filter_map(|(start, _)| {
            let text = &scrollback[start..];
            let after = text.find("/pull/")? + "/pull/".len();
            let digits = text[after..].bytes().take_while(u8::is_ascii_digit).count();
            let url = &text[..after + digits];
            let (repository, number) = pull_of(url)?;
            let is_name =
                |character: char| character.is_ascii_alphanumeric() || "_/-".contains(character);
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
        let lacks = self
            .0
            .lacks
            .iter()
            .any(|lacking| lacking == "remoteRepository");
        (!lacks).then(|| repository_before(remote_url, ".git").map(str::to_owned))
    }

    fn head_repository_url(&self, _remote_url: &str, repository: &str) -> Option<String> {
        Some(format!("https://git.test/{repository}.git"))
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
        let line = format!(
            "{repo_cwd}> log of {} of {pr_number} up to {max_units}",
            check.id
        );
        Some(Box::pin(async move {
            Ok(self.0.answer(line).await?["log"]
                .as_str()
                .map(str::to_owned))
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
        let input =
            json!({ "head": head, "base": base, "title": title, "body": body, "draft": draft });
        self.0
            .has("createPullRequest")
            .then(|| -> BoxFuture<'call, _> {
                Box::pin(async move {
                    let number =
                        self.0.answer(format!("{repo_cwd}> create {input}")).await?["number"]
                            .clone();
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
    fn read_remotes<'call>(
        &'call self,
        _repo_cwd: &'call str,
    ) -> BoxFuture<'call, Option<Arc<[GitRemote]>>> {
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
    ) -> Result<(), PartError> {
        if let Some(database) = self.database(project_id) {
            work(&database.lock());
        }
        Ok(())
    }

    fn with_project(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), PartError> {
        if project_id == "broken" {
            return Err(Caught::named("Error", "no database").into());
        }
        self.with_existing(project_id, work)
    }
}

impl Projects for BoardWorld {
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError> {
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

    fn has_any(&self) -> Result<bool, PartError> {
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

impl SessionTurns for BoardWorld {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        let activity = self.session(session_id)["activity"].take();
        activity.is_string().then(|| read(activity))
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.session(session_id)["held"] == true
    }
}

impl GitActionSessions for BoardWorld {
    fn list(&self) -> Vec<Session> {
        let whole = |session: &Value| {
            let mut whole = json!({ "pid": null, "shell": "", "startedAt": "", "exitCode": null, "resuming": false, "agentSessionId": null });
            let columns = session.as_object().unwrap().clone();
            whole.as_object_mut().unwrap().extend(columns);
            read(whole)
        };
        self.sessions.lock().unwrap().iter().map(whole).collect()
    }

    fn command_cwd(&self, session_id: &str) -> Option<String> {
        self.session(session_id)["commandCwd"]
            .as_str()
            .map(str::to_owned)
    }

    fn live_session_of_task(&self, task_id: &str) -> Option<String> {
        let sessions = self.sessions.lock().unwrap();
        let is_live =
            |session: &&Value| session["status"] == "running" || session["status"] == "queued";
        let mut live = sessions.iter().filter(is_live);
        let session = live.find(|session| session["taskId"] == task_id)?;
        Some(session["id"].as_str().unwrap().to_owned())
    }

    fn has_live_session_in(&self, directory: &str) -> bool {
        let is_occupant = |session: Session| {
            let is_of_workflow = session.workflow_id.as_ref().and_then(Option::as_deref);
            matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            ) && is_of_workflow.is_none_or(str::is_empty)
                && !is_shell_pane_session(&session)
                && !session.cwd.is_empty()
                && System::current()
                    .relative(&session.cwd, directory)
                    .is_empty()
        };
        self.list().into_iter().any(is_occupant)
    }
}

/// The parts of the worktrees that no git action reaches.
struct Unreached;

impl DirectoryMoves for Unreached {
    fn rename_with_retry<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>> {
        panic!("nothing here moves a folder")
    }

    fn is_transient(&self, _code: &str) -> bool {
        panic!("nothing here moves a folder")
    }
}

impl AppFiles for Unreached {
    fn read_file_tracked<'a>(&'a self, _path: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        panic!("nothing here reads a file of the app")
    }

    fn open_read_blocking_rename<'a>(&'a self, _path: &'a str) -> BoxFuture<'a, ()> {
        panic!("nothing here reads a file of the app")
    }

    fn safe_write_json(&self, _path: &str, _value: &Value, _source: &'static str) -> bool {
        panic!("nothing here writes a file of the app")
    }
}

impl WorktreeProcesses for Unreached {
    fn reap<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        panic!("nothing here ends a program")
    }

    fn holders<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        panic!("nothing here looks for programs")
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
    ) -> Result<String, PartError> {
        panic!("nothing here reads a terminal")
    }
}

impl Announcements for BoardWorld {
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]) {
        let sent = [&[json!(channel)], arguments].concat();
        self.note(format!("send {}", Value::from(sent)));
    }

    fn broadcast(&self, _channel: &str, _arguments: &[Value]) {
        panic!("nothing here tells every window")
    }

    fn board_changed(&self, event: BoardChanged) {
        let event =
            json!({ "projectId": event.project_id, "change": event.change, "ids": event.ids });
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
        metadata.target().starts_with("kangentic_pr")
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
        self.0.note(format!(
            "{level}{}: {}",
            project.unwrap_or_default(),
            message.0
        ));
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
    actions: GitActions,
    delivery: AgentDelivery,
    drafts: Rc<DraftWriter>,
}

impl BoardWorld {
    /// `resolveProjectContext`
    fn project_context(&self, project_id: Option<&str>) -> Result<ProjectContext, PartError> {
        let current = Projects::current(self);
        let project_id = project_id.map(str::to_owned).or_else(|| current.clone());
        let Some(project_id) = project_id.filter(|project_id| !project_id.is_empty()) else {
            return Ok(ProjectContext::default());
        };
        let project_path = if current.as_ref() == Some(&project_id) {
            Some(self.root.clone())
        } else {
            Projects::get(self, &project_id)?.map(|project| project.path)
        };
        Ok(ProjectContext {
            project_id: Some(project_id),
            project_path,
        })
    }

    /// `resolveProjectDefaultBaseBranch`
    fn default_base_branch(&self) -> String {
        let candidates = [
            self.board_base.clone().unwrap_or_default(),
            self.settings.git.default_base_branch.clone(),
        ];
        let base = candidates.into_iter().find(|base| !base.is_empty());
        base.unwrap_or_else(|| "main".to_owned())
    }
}

/// The links of a board, with this git.
pub(crate) fn links_of(world: &Arc<BoardWorld>, git: Git) -> PrLinks {
    let reports = Arc::new(PrReporter::new(world.clone()));
    let platform: Arc<dyn PrConnector> = Arc::new(Platform(Arc::clone(world)));
    let registry = PullRequestRegistry::of(vec![platform], world.clone(), Arc::clone(&reports));
    let board_base = world.board_base.clone();
    let context_of = Arc::clone(world);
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
        project_context: Arc::new(move |project_id| context_of.project_context(project_id)),
        settings: world.clone(),
        board_default_base_branch: Arc::new(move |_path| board_base.clone()),
        sessions: world.clone(),
        announcements: world.clone(),
        locks: world.clone(),
        usage: Arc::new(usage),
        reports,
    })
}

/// The git actions of a board, with this git.
pub(crate) fn actions_of(world: &Arc<BoardWorld>, git: Git) -> GitActions {
    let links = links_of(world, git.clone());
    let pull_requests = Arc::new(WorktreePullRequests::default());
    pull_requests.bind(&links.parts().registry);
    let policy = UtilityRestartPolicy::new(
        worktree_copy_policy_options(),
        Arc::new(NoTelemetry),
        Arc::default(),
    );
    let copy_client = WorktreeCopyClient::new(
        Arc::new(|| Err(PlainError::new("the test has no worker"))),
        policy,
        Arc::new(SystemDisk),
        git.parts().platform,
    );
    let worktrees = Worktrees::new(WorktreesParts {
        git,
        disk: Arc::new(SystemDisk),
        pull_requests,
        directory_moves: Arc::new(Unreached),
        app_files: Arc::new(Unreached),
        processes: Arc::new(Unreached),
        telemetry: Arc::new(NoTelemetry),
        copy_client: Arc::new(copy_client),
        worktree_folders_of: |_tasks| panic!("nothing here names a folder"),
    });
    let base_of = Arc::clone(world);
    GitActions::new(GitActionsParts {
        links,
        sessions: world.clone(),
        default_base_branch: Arc::new(move |_path| base_of.default_base_branch()),
        worktrees,
        temp_directory: world.temp_directory(),
        reports: Arc::new(GitActionsReporter::new(world.clone())),
        longest_message: 20_000,
    })
}

impl Player {
    fn new(world: Arc<BoardWorld>) -> Self {
        let script = Arc::clone(&world);
        let git = ScriptedGit::local_in(move |folder, line| script.git_answer(folder, line)).git;
        let actions = actions_of(&world, git);
        let links = actions.parts().links.clone();
        Self {
            delivery: delivery_of(&world),
            drafts: Rc::new(drafts_of(&world, actions.clone())),
            world,
            scheduler: PrRefreshScheduler::new(links.clone()),
            links,
            actions,
        }
    }

    fn noting(&self, what: &'static str) -> OnLinked {
        let world = Arc::clone(&self.world);
        Arc::new(move |task| world.note(format!("{what} {}", task.id)))
    }

    /// The steps on a checkout.
    async fn act(&self, step: &str, given: &[Value]) -> Result<Value, GitActionError> {
        let (actions, agents) = (&self.actions, &self.delivery);
        let resolved = actions.resolve_git_target(read(given[0].clone()), None)?;
        let input = given.get(1).cloned().unwrap_or_default();
        Ok(json!(match step {
            "commit" =>
                actions
                    .commit_target(agents, &resolved, &read(input))
                    .await?,
            "push" => actions.push_target(agents, &resolved).await?,
            "pull" =>
                actions
                    .pull_pull_request_for_target(agents, &resolved)
                    .await?,
            "create" => {
                let input = read(input);
                let creating = actions.create_pull_request_for_target(agents, &resolved, &input);
                creating.await?
            }
            _ =>
                return Ok(json!(
                    self.drafts.draft_git_text(&resolved, &read(input)).await?
                )),
        }))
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
                let database = world.database("p").unwrap();
                let connection = database.lock();
                let tasks = TaskRepository::new(&connection, &SystemStamps);
                let mut snapshot =
                    serde_json::to_value(tasks.get_by_id(first).unwrap().unwrap()).unwrap();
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
            "send checks" => {
                let sending = self
                    .delivery
                    .send_failed_pr_checks(links, first, text(1), 20_000);
                json!(sending.await?)
            }
            "commit" | "push" | "pull" | "create" | "draft" => return self.act(step, given).await,
            "eligible" => {
                let tasks = links.list_refresh_eligible_tasks(first);
                tasks
                    .into_iter()
                    .map(|task| task.id)
                    .collect::<Vec<_>>()
                    .into()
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
                world.run_sql(first);
                Value::Null
            }
            "delete project" => {
                world.databases.lock().unwrap().remove("p");
                Value::Null
            }
            "hold" => {
                let lock = Arc::clone(
                    world
                        .locks
                        .lock()
                        .unwrap()
                        .entry(first.to_owned())
                        .or_default(),
                );
                let guard = lock.lock_owned().await;
                world.held.lock().unwrap().push(guard);
                Value::Null
            }
            "release" => {
                world.held.lock().unwrap().clear();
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
        GitActionError::Git(_) | GitActionError::Disk(_) => "Error",
        GitActionError::QueueCleared(_) => "GitQueueClearedError",
        GitActionError::Agents(error) => error.error().name.as_deref().unwrap(),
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
    let task = task.map(|task| {
        json!([
            task.id,
            task.pr_number,
            task.pr_state,
            task.pr_merge_readiness
        ])
    });
    json!([result.status, task, result.message])
}

/// Plays one case, and tells what each step asked, answered and changed.
async fn play(board: Value, steps: Value) -> Vec<Value> {
    let world = BoardWorld::open(&board);
    let root = world.root.clone();
    let steps: Vec<Vec<Value>> = read(in_place(&steps, &root));
    kangentic_port_fixtures::keep_every_line();
    let _logging = tracing::subscriber::set_default(Log(Arc::clone(&world)));
    let player = Player::new(Arc::clone(&world));
    let mut told = Vec::new();
    // The steps that end later. They are told after what was asked, because how the two mix is chance.
    let ends: Arc<Mutex<Vec<String>>> = Arc::default();
    for (index, step) in steps.into_iter().enumerate() {
        world.asked.lock().unwrap().clear();
        let name = step[0].as_str().unwrap().to_owned();
        let is_on_checkout = ["commit", "push", "pull", "create", "draft"].contains(&name.as_str());
        world
            .is_on_checkout
            .store(is_on_checkout, Ordering::Relaxed);
        let mut told_here = Map::new();
        if name == "wait" {
            let milliseconds = step[1].as_u64().unwrap();
            tokio::time::sleep(Duration::from_millis(milliseconds)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
        } else {
            // `None` once the next step may come, and then an outcome is noted.
            let outcome = Arc::new(Mutex::new(Some(Value::Null)));
            let (ending, playing, ends) = (Arc::clone(&outcome), player.clone(), Arc::clone(&ends));
            tokio::task::spawn_local(async move {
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
        let held = world.take_rows("task_id, message", "session_messages_sent");
        let columns = "job, task_id, swimlane_id, agent, requested_model, model, effort, input_tokens, outcome, detail";
        let calls = world.take_rows(columns, "background_calls");
        for (name, rows) in [("held", held), ("calls", calls)] {
            if !rows.is_empty() {
                told_step.insert(name.to_owned(), rows.into());
            }
        }
        told.push(told_step);
    }
    player.scheduler.stop(None);
    let left = fs::read_dir(world.temp_directory()).unwrap().count();
    assert_eq!(left, 0, "a message is left in the temp folder");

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
        .replace(
            "The database connection is not open",
            "database is not open",
        )
        .replace(
            r#""name\":\"TypeError\",\"message\":\"database"#,
            r#""name\":\"Error\",\"message\":\"database"#,
        );
    serde_json::from_str(&told).unwrap()
}

/// The agents live on one thread, and what they do goes on there.
async fn on_one_thread<Told>(playing: impl Future<Output = Told>) -> Told {
    tokio::task::LocalSet::new().run_until(playing).await
}

/// Plays every case of a recording.
pub(crate) async fn replay_board(recording: &str) {
    tokio::time::pause();
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        case.assert_returns(&on_one_thread(play(case.argument(0), case.argument(1))).await);
    }
}

/// Plays every case of a recording with the columns on a second board, where nothing may be different.
pub(crate) async fn replay_second_board(recording: &str) {
    tokio::time::pause();
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let mut board: Value = case.argument(0);
        board["isSecondBoard"] = true.into();
        case.assert_returns(&on_one_thread(play(board, case.argument(1))).await);
    }
}

/// Plays a board that is in no recording, for what the original cannot do.
pub(crate) async fn play_board(board: Value, steps: Value) -> Vec<Value> {
    tokio::time::pause();
    on_one_thread(play(board, steps)).await
}
