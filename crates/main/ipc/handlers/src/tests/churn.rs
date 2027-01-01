//! `fixtures/record/churn.ts`

use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure};
use kangentic_git_core::GitError;
use kangentic_git_core::diff::diff_service::ChurnSummary;
use kangentic_git_core::error::{GitDirectoryMissingError, PlainError};
use kangentic_git_core::process::git_client::GitRunError;
use kangentic_git_core::process::git_command_error::GitCommandError;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::OpenBoard;
use kangentic_shared_types::{AppConfig, Number};
use kangentic_workflows::agent::agent_app::Settings;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::metrics::Closing;
use super::world::{FakeApp, World};
use crate::tasks::git_stats_capture::{
    CHURN_READ_WAIT, ChurnGit, GitStatsCapture, GitStatsParts, resolve_default_base_branch,
};

impl OpenBoard for FakeApp {
    fn default_base_branch(&self) -> Option<String> {
        self.quiet("board-branch", "")
    }
}

impl Settings for FakeApp {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        self.tell::<()>("effective-config", json!([project_path]));
        self.config()
    }

    fn global(&self) -> Rc<AppConfig> {
        self.tell::<()>("effective-config", json!([null]));
        self.config()
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

impl FakeApp {
    fn config(&self) -> Rc<AppConfig> {
        let mut config = AppConfig::default();
        let named: Option<String> = self.quiet("config-branch", "");
        config.git.default_base_branch = named.unwrap_or_else(|| "main".to_owned());
        if let Some(priorities) = self.quiet("priorities", "") {
            config.backlog.priorities = priorities;
        }
        Rc::new(config)
    }
}

/// Git and the disk of one system.
pub(super) struct FakeGit {
    pub fake: Rc<FakeApp>,
    pub platform: Platform,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lines {
    lines_added: Number,
    lines_removed: Number,
    files_changed: usize,
}

/// `failedGit` of the recording.
fn failed_git(message: String) -> GitError {
    if message == "no folder" {
        return GitDirectoryMissingError::default().into();
    }
    if message.starts_with("spawn") {
        let code = message.rsplit(' ').next().map(str::to_owned);
        let failure = ExecFailure {
            message,
            code,
            exit_code: None,
            killed: false,
            signal: None,
            stdout: String::new(),
            stderr: String::new(),
            cmd: None,
        };
        let error = ExecError::Failed(Box::new(failure));
        return GitRunError {
            error,
            git_binary: None,
        }
        .into();
    }
    if message.contains("fatal: ") {
        return GitCommandError::new("text of a file\n", message, 128, &["diff"], None).into();
    }
    PlainError::new(message).into()
}

impl ChurnGit for FakeGit {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn is_remote(&self, folder: &str) -> bool {
        let folders: Vec<String> = self.fake.quiet("remote-folders", "").unwrap_or_default();
        folders.iter().any(|remote| remote == folder)
    }

    /// As the recorder's disk in memory has it: a folder is there too when something below it is.
    fn exists(&self, path: &str) -> bool {
        let path = path.replace('\\', "/");
        let below = format!("{path}/");
        let paths: Vec<String> = self.fake.quiet("paths", "").unwrap_or_default();
        let mut paths = paths.iter().map(|here| here.replace('\\', "/"));
        paths.any(|here| here == path || here.starts_with(&below))
    }

    fn churn(
        &self,
        folder: &str,
        base_branch: &str,
    ) -> LocalBoxFuture<'static, Result<ChurnSummary, GitError>> {
        let counting = self.fake.later("churn", json!([folder, base_branch]));
        Box::pin(async move {
            let lines = counting
                .await
                .map_err(|error| failed_git(error.to_string()))?;
            let lines: Lines = serde_json::from_value(lines).unwrap();
            Ok(ChurnSummary {
                lines_added: lines.lines_added,
                lines_removed: lines.lines_removed,
                files_changed: lines.files_changed,
            })
        })
    }
}

/// The counts of an app, as the ones that use them have them.
pub(super) fn churn_of(fake: &Rc<FakeApp>, platform: Platform) -> GitStatsParts {
    GitStatsParts {
        git: Rc::new(FakeGit {
            fake: fake.clone(),
            platform,
        }),
        repos: fake.repos(),
        reports: fake.clone(),
        background: fake.bench.clone(),
        timers: fake.bench.timers.clone(),
    }
}

struct App {
    fake: Rc<FakeApp>,
    databases: Rc<Closing>,
    churn: Rc<GitStatsCapture>,
}

fn app_on(platform: Platform) -> impl Fn(&Rc<Bench>, World) -> App {
    move |bench, world| {
        let fake = FakeApp::new(bench, world);
        let databases = Closing::new(&fake);
        let mut parts = churn_of(&fake, platform);
        parts.repos.databases = databases.clone();
        App {
            churn: GitStatsCapture::new(parts),
            databases,
            fake,
        }
    }
}

const ROWS: &str = "SELECT s.id, s.lines_added, s.lines_removed, s.files_changed, h.lines_added AS added, h.lines_removed AS removed, h.files_changed AS files FROM sessions s LEFT JOIN usage_history h ON h.session_record_id = s.id ORDER BY s.id";

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let App { fake, churn, .. } = app;
    let optional = |index: usize| values.get::<Option<String>>(index);
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute("p", &values.text(0)),
        "rows" => return Answer::Now(Ok(fake.rows("p", ROWS))),
        "close" => app.databases.close(),
        "capture" => churn.capture_git_churn(
            &values.get(0),
            "p",
            &values.text(1),
            optional(2).as_deref(),
            optional(3).as_deref(),
        ),
        "wait" => {
            let (churn, folder) = (churn.clone(), values.text(0));
            let limit = values.get::<Option<u64>>(1).map(Duration::from_millis);
            return Answer::later(async move {
                churn
                    .wait_for_churn_read(&folder, limit.unwrap_or(CHURN_READ_WAIT))
                    .await;
                Ok(Value::Null)
            });
        }
        "branch" => {
            let named = resolve_default_base_branch(&**fake, &**fake, optional(0).as_deref());
            return Answer::Now(Ok(json!(named)));
        }
        _ => unreachable!("{method}"),
    }
    Answer::Nothing
}

#[test]
fn the_lines_of_a_task_are_counted_when_its_agent_ends() {
    replay("churn-counts", app_on(Platform::Linux), call);
}

#[test]
fn a_folder_is_one_whatever_its_case_on_windows() {
    replay("churn-of-any-case", app_on(Platform::Windows), call);
}

#[test]
fn a_removal_waits_for_the_counts_in_its_folder() {
    replay("churn-waits", app_on(Platform::Linux), call);
}

#[test]
fn a_project_has_a_default_base_branch() {
    replay("default-base-branches", app_on(Platform::Linux), call);
}
