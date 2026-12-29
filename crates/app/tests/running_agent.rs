//! One agent of the real core, from the move that starts it: what the Agent Monitor hears of it, a saved prompt and a
//! comment on a diff that are typed into it, and what it has used, which is written while it runs. The original's end to
//! end tests have no case for any of them, nor for the agent of a project that is not shown after a restart. The agent is
//! `tests/fixtures/mock-claude.js`.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers of a test fail with them"
)]

#[path = "running_agent/agents.rs"]
mod agents;
#[path = "running_agent/between_agents.rs"]
mod between_agents;
#[path = "running_agent/by_itself.rs"]
mod by_itself;
#[path = "running_agent/columns.rs"]
mod columns;
#[path = "running_agent/dictated.rs"]
mod dictated;
#[path = "running_agent/each_agent.rs"]
mod each_agent;
#[cfg(target_os = "linux")]
#[path = "running_agent/ending.rs"]
mod ending;
#[cfg(target_os = "linux")]
#[path = "running_agent/failures.rs"]
mod failures;
#[cfg(target_os = "linux")]
#[path = "../../main/error-sender/tests/stand_in.rs"]
#[expect(dead_code, reason = "the tests of the sender use all of it")]
mod stand_in;
#[path = "running_agent/task_window.rs"]
mod task_window;
#[path = "running_agent/tools.rs"]
mod tools;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kangentic_artifact_viewer::bridge::messages::{
    Push as _, board_config, config, monitor, projects, sessions, swimlanes, tasks,
};
use kangentic_core_link::{Request, Role, Topic, Update, Window};
use kangentic_run_guard::{RunGuard, TestBox};
use kangentic_shared_types::{
    BoardPromptSendResultOutcome, ChangesCommentResultOutcome, MonitorSessionRow, Number, Task,
    TaskReportSummaryState,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

const LIMIT: Duration = Duration::from_secs(30);

/// Longer than the 45 seconds between two writes of what the sessions have used.
const NEXT_WRITE: Duration = Duration::from_secs(60);

/// The arguments of each start of the agent.
const STARTS: &str = "starts.txt";

/// The number of the process of each start, one a line.
const PROCESSES: &str = "processes.txt";

/// `AppPushes` of the app, as JSON.
struct Pushes;

impl Topic for Pushes {
    const NAME: &'static str = "app.push";
    type State = Value;
    type Change = Value;
}

struct AgentRun {
    process: Child,
    window: Window,
    /// What the agent has read.
    read: PathBuf,
    log: PathBuf,
    folder: TempDir,
}

impl Drop for AgentRun {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("{}", fs::read_to_string(&self.log).unwrap_or_default());
        }
        // It has ended already when the test passed.
        let _ = self.process.kill();
    }
}

/// The mock lives for two minutes this way, plays a turn for each line it gets, keeps its conversation, and writes down
/// what it reads and how it is started.
fn write_agent(folder: &Path, read: &Path) -> PathBuf {
    let mock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/mock-claude.js");
    let (read, mock, starts) = (json!(read), json!(mock), json!(folder.join(STARTS)));
    let processes = json!(folder.join(PROCESSES));
    let text = format!(
        "#!/usr/bin/env node
process.env.MOCK_CLAUDE_TUI_REPAINT = '1';
process.env.MOCK_CLAUDE_TURN_END = '1';
process.env.MOCK_CLAUDE_TURN_ON_INPUT = '1';
process.env.MOCK_CLAUDE_TRANSCRIPT_FOLDER = 'w';
require('node:fs').appendFileSync({starts}, process.argv.slice(2).join(' ') + ' ');
require('node:fs').appendFileSync({processes}, process.pid + '\\n');
process.stdin.on('data', (data) => require('node:fs').appendFileSync({read}, data));
require({mock});
"
    );
    let agent = folder.join("claude.js");
    fs::write(&agent, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();
    }
    agent
}

impl AgentRun {
    async fn begin(test_box: TestBox) -> Self {
        Self::begin_as(test_box, "claude", write_agent).await
    }

    /// Starts the core with one agent, whose program `write` makes from the folder and the file for what it reads.
    async fn begin_as(
        test_box: TestBox,
        name: &str,
        write: impl FnOnce(&Path, &Path) -> PathBuf,
    ) -> Self {
        Self::begin_with(test_box, name, write, &[]).await
    }

    /// The same, and the core has these variables too.
    async fn begin_with(
        test_box: TestBox,
        name: &str,
        write: impl FnOnce(&Path, &Path) -> PathBuf,
        variables: &[(&str, &std::ffi::OsStr)],
    ) -> Self {
        // `failures.rs` looks for this name in all that is reported.
        let folder = tempfile::Builder::new().prefix("zebra-marker-").tempdir();
        let folder = folder.unwrap();
        let (home, data) = (folder.path().join("home"), folder.path().join("data"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&data).unwrap();
        let read = folder.path().join("read.txt");
        let agent = write(folder.path(), &read);
        let settings = json!({ "agent": { "cliPaths": { name: agent } }, "git": { "worktreesEnabled": false } });
        fs::write(data.join("config.json"), settings.to_string()).unwrap();
        let (process, window) = Self::start_with(test_box, folder.path(), variables).await;
        Self {
            process,
            window,
            read,
            log: folder.path().join("core.log"),
            folder,
        }
    }

    /// Starts the core on what is in `folder`.
    async fn start(test_box: TestBox, folder: &Path) -> (Child, Window) {
        Self::start_with(test_box, folder, &[]).await
    }

    async fn start_with(
        _: TestBox,
        folder: &Path,
        variables: &[(&str, &std::ffi::OsStr)],
    ) -> (Child, Window) {
        let (home, data) = (folder.join("home"), folder.join("data"));
        let guard = RunGuard::new(&data).unwrap();
        let output = File::create(folder.join("core.log")).unwrap();
        // A test can put programs of its own before those of the computer.
        let path = std::env::var_os("PATH").unwrap_or_default();
        let programs = std::iter::once(folder.join("bin")).chain(std::env::split_paths(&path));
        let process = Command::new(env!("CARGO_BIN_EXE_kangentic-app"))
            .args(["core", "running-agent"])
            .current_dir(&data)
            .env("KANGENTIC_DATA_DIR", &data)
            .env("HOME", &home)
            .env("PATH", std::env::join_paths(programs).unwrap())
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .spawn()
            .unwrap();
        let connecting = async {
            loop {
                match Window::connect(&guard, Role::Core).await {
                    Ok(window) => break window,
                    Err(_) => sleep(Duration::from_millis(100)).await,
                }
            }
        };
        let window = timeout(LIMIT, connecting).await.unwrap();
        // As the page says it. No agent starts before the services.
        let nothing = serde_json::value::to_raw_value(&json!({})).unwrap();
        let told = window.ask_by_name("firstApp.boardCanBeUsed", nothing).await;
        told.unwrap().await.unwrap();
        (process, window)
    }

    async fn send<R: Request>(&self, fields: Value) -> R::Answer {
        let asked: R = serde_json::from_value(fields).unwrap();
        self.window.request(&asked).await.unwrap()
    }

    async fn column(&self, name: &str) -> String {
        let columns = self
            .send::<swimlanes::List>(json!({ "projectId": null }))
            .await;
        columns
            .into_iter()
            .find(|column| column.name == name)
            .unwrap()
            .id
    }

    fn has_read(&self, text: &str) -> bool {
        fs::read_to_string(&self.read).is_ok_and(|read| read.contains(text))
    }

    fn written_cost(&self, project_id: &str) -> Option<f64> {
        let file = self
            .folder
            .path()
            .join(format!("data/projects/{project_id}.db"));
        let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let sql = "SELECT total_cost_usd FROM sessions WHERE status = 'running'";
        database.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// How many times of work and of waiting are written for a project's sessions.
    fn written_intervals(&self, project_id: &str) -> u32 {
        let file = self
            .folder
            .path()
            .join(format!("data/projects/{project_id}.db"));
        let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let sql = "SELECT COUNT(*) FROM session_activity_intervals";
        database.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// How the only session of a project was left: its record's status, who paused it, and the session its task names.
    fn left_as(&self, project_id: &str) -> (String, Option<String>, Option<String>) {
        let file = self
            .folder
            .path()
            .join(format!("data/projects/{project_id}.db"));
        let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let sql = "SELECT s.status, s.suspended_by, t.session_id FROM sessions s JOIN tasks t ON t.id = s.task_id";
        let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
        database.query_row(sql, [], read).unwrap()
    }

    /// A task whose agent starts, because it moves to Executing.
    async fn working_task(&self) -> Task {
        let input = json!({ "title": "Fix the door", "description": "", "swimlane_id": self.column("To Do").await });
        let asked = json!({ "input": input, "projectId": null });
        let task = self.send::<tasks::Create>(asked).await;
        let input =
            json!({ "taskId": task.id, "targetSwimlaneId": self.column("Executing").await });
        self.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
            .await;
        task
    }

    async fn finish_run(&mut self) {
        let stop = serde_json::value::to_raw_value(&json!({})).unwrap();
        // The core can be gone before its answer is here.
        if let Ok(answer) = self.window.ask_by_name("firstApp.stop", stop).await {
            let _ = answer.await;
        }
        until("the core has ended", LIMIT, || {
            self.process.try_wait().unwrap().is_some()
        })
        .await;
    }
}

fn start_repository(folder: &str) {
    let git = |words: &[&str]| {
        let mut command = Command::new("git");
        command.arg("-C").arg(folder);
        command.args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ]);
        assert!(command.args(words).status().unwrap().success(), "{words:?}");
    };
    git(&["init", "--quiet", "--initial-branch=main"]);
    git(&["commit", "--quiet", "--allow-empty", "--message=start"]);
}

async fn until(what: &str, limit: Duration, mut is_so: impl FnMut() -> bool) {
    let waiting = async {
        while !is_so() {
            sleep(Duration::from_millis(200)).await;
        }
    };
    assert!(timeout(limit, waiting).await.is_ok(), "never: {what}");
}

/// The next report of the agent's status line. It keeps the conversation of the first one: the core holds a report about
/// another until a hook tells of the change.
fn report_usage(project: &Path) {
    let sessions: Vec<_> = fs::read_dir(project.join(".kangentic/sessions"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    assert_eq!(sessions.len(), 1);
    let file = sessions[0].path().join("status.json");
    let first: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let status = json!({
        "session_id": first["session_id"],
        "model": { "id": "claude-sonnet-5-5", "display_name": "Sonnet 5.5" },
        "cost": { "total_cost_usd": 0.25, "total_duration_ms": 5000 },
        "context_window": {
            "total_input_tokens": 1500,
            "total_output_tokens": 100,
            "context_window_size": 200_000,
            "used_percentage": 1,
        },
    });
    fs::write(file, status.to_string()).unwrap();
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_monitor_hears_of_an_agent_that_gets_a_prompt_and_its_usage_is_written_while_it_runs() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let shown = core.send::<monitor::Subscribe>(json!({})).await;
    assert!(shown.rows.is_empty());

    let task = core.working_task().await;

    // Nobody asks for it: the core tells.
    let hearing = async {
        loop {
            let Update::Change { change, .. } = pushes.next().await.unwrap() else {
                continue;
            };
            if change["method"] != json!(monitor::OnChanged::METHOD) {
                continue;
            }
            let rows = change["params"]["snapshot"]["rows"].clone();
            let rows: Vec<MonitorSessionRow> = serde_json::from_value(rows).unwrap();
            if let Some(row) = rows.into_iter().next() {
                break row;
            }
        }
    };
    let row = timeout(LIMIT, hearing).await.unwrap();
    assert_eq!((row.task_id, row.task_title), (task.id.clone(), task.title));
    assert_eq!(row.column_name, "Executing");
    // The last lines above the cursor, which the mock leaves in row 12.
    let peeking = async {
        loop {
            let shown = core.send::<monitor::GetSnapshot>(json!({})).await;
            let peek = shown.rows.iter().flat_map(|row| &row.output_peek);
            if peek
                .into_iter()
                .any(|line| line.starts_with("line 11 at width"))
            {
                break;
            }
            sleep(Duration::from_millis(200)).await;
        }
    };
    timeout(LIMIT, peeking).await.unwrap();

    let prompt =
        json!({ "id": "p", "name": "Say it", "body": "Look at {{title}}.", "icon": "code" });
    let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
    core.send::<board_config::ApplyPromptChange>(
        json!({ "projectPath": project.path, "change": change }),
    )
    .await;
    let saved = core
        .send::<board_config::GetPrompts>(json!({ "projectPath": project.path }))
        .await;
    let saved = serde_json::to_value(saved).unwrap()["team"][0]["id"].clone();
    let sent = core
        .send::<tasks::SendBoardPrompt>(
            json!({ "taskId": task.id, "promptId": saved, "projectId": null }),
        )
        .await;
    assert_eq!(sent.outcome, BoardPromptSendResultOutcome::Sent);
    assert!(core.has_read("Look at Fix the door."));
    let input = json!({ "file": "a.txt", "lines": "1-2", "view": "working", "diff": "+one", "comment": "Why two?" });
    let sent = core
        .send::<tasks::SendChangesComment>(
            json!({ "taskId": task.id, "input": input, "projectId": null }),
        )
        .await;
    assert_eq!(sent.outcome, ChangesCommentResultOutcome::Sent);
    assert!(core.has_read("Why two?"));

    assert_eq!(core.written_cost(&project.id), None);
    report_usage(Path::new(&project.path));
    until("the usage is written", NEXT_WRITE, || {
        core.written_cost(&project.id) == Some(0.25)
    })
    .await;
    assert!(core.written_intervals(&project.id) > 0);
    core.finish_run().await;
}

/// What the window of a finished task shows. Outside the container the core has no sessions and answers none of it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_finished_task_tells_of_its_route_and_of_what_its_agent_did() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    until("the agent has reported", LIMIT, || {
        fs::read_dir(Path::new(&project.path).join(".kangentic/sessions")).is_ok_and(
            |mut entries| {
                entries.any(|entry| {
                    let status = fs::read_to_string(entry.unwrap().path().join("status.json"));
                    status.is_ok_and(|status| serde_json::from_str::<Value>(&status).is_ok())
                })
            },
        )
    })
    .await;
    report_usage(Path::new(&project.path));
    until("the usage is written", NEXT_WRITE, || {
        core.written_cost(&project.id) == Some(0.25)
    })
    .await;

    let input = json!({ "taskId": task.id, "targetSwimlaneId": core.column("Done").await });
    core.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
        .await;
    let asked = json!({ "projectId": project.id, "taskId": task.id });
    let report = core.send::<sessions::GetTaskReport>(asked.clone()).await;
    assert!(report.started_at.is_some() && report.ended_at.is_some());
    assert_eq!(report.summary_state, TaskReportSummaryState::Off);
    // To Do and Done are not on a route.
    let route: Vec<_> = report
        .route
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(route, ["Executing"]);
    assert_eq!(
        core.send::<sessions::GetTaskRoute>(asked.clone())
            .await
            .len(),
        1
    );
    let runs: Vec<_> = report
        .conversations
        .iter()
        .flat_map(|conversation| &conversation.runs)
        .collect();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].agent, "claude_agent");
    assert_eq!(runs[0].model.as_deref(), Some("Sonnet 5.5"));
    assert_eq!(runs[0].cost_usd, Some(Number::new(0.25)));
    assert_eq!(report.totals.runs.cost_usd, Some(Number::new(0.25)));
    // The conversation of the mock has no message of an agent.
    assert_eq!(core.send::<sessions::GetTaskLastMessage>(asked).await, None);
    core.finish_run().await;
}

/// The post-worktree script starts a shell, so only this container runs it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_new_worktree_runs_the_projects_script_and_then_has_its_agent() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    start_repository(&project.path);
    let git_settings =
        json!({ "worktreesEnabled": true, "initScript": "echo made > by-the-script.txt" });
    let asked = json!({ "projectPath": project.path, "overrides": { "git": git_settings } });
    core.send::<config::SetProjectOverridesByPath>(asked).await;
    let input = json!({
        "title": "Paint the door",
        "description": "",
        "swimlane_id": core.column("Executing").await,
        "useWorktree": true,
        "baseBranch": "main",
    });
    let task = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;

    let worktrees = Path::new(&project.path).join(".kangentic/worktrees");
    until("the script has run in the worktree", LIMIT, || {
        fs::read_dir(&worktrees).is_ok_and(|mut entries| {
            entries.any(|entry| entry.unwrap().path().join("by-the-script.txt").exists())
        })
    })
    .await;
    let starts = core.folder.path().join(STARTS);
    until("its agent has started", LIMIT, || starts.exists()).await;

    // Claude is told to trust the folder, and to forget it with the task (`setWorktreeRemovedListener`).
    let folder = fs::read_dir(&worktrees).unwrap().next().unwrap().unwrap();
    let folder = folder.file_name().into_string().unwrap();
    let settings = core.folder.path().join("home/.claude.json");
    // The end of its key. The repository itself stays known, and its random name can hold the same number.
    let key = format!("/.kangentic/worktrees/{folder}\"");
    let trusts = || fs::read_to_string(&settings).is_ok_and(|known| known.contains(&key));
    until("Claude trusts the worktree", LIMIT, trusts).await;
    core.send::<tasks::Delete>(json!({ "id": task.id, "projectId": null }))
        .await;
    until("Claude has forgotten the worktree", LIMIT, || !trusts()).await;
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn after_a_restart_the_agent_of_a_project_that_is_not_shown_comes_back() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let first = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    core.working_task().await;
    let folder = core.folder.path().to_owned();
    let conversations = folder.join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    let resumes = || {
        let starts = fs::read_to_string(folder.join(STARTS)).unwrap();
        starts.matches("--resume").count()
    };

    let guard = RunGuard::new(&folder.join("data")).unwrap();
    let path = guard.test_projects_dir().join("other");
    fs::create_dir_all(&path).unwrap();
    let input = json!({ "name": "other", "path": path });
    let other = core
        .send::<projects::Create>(json!({ "input": input }))
        .await;
    core.send::<projects::Open>(json!({ "id": other.id })).await;
    core.finish_run().await;
    assert_eq!(resumes(), 0);
    let by_the_app = Some("system".to_owned());
    assert_eq!(
        core.left_as(&first.id),
        ("suspended".to_owned(), by_the_app, None)
    );

    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    let shown = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    assert_eq!(shown.id, other.id);
    until("the agent is back", LIMIT, || resumes() > 0).await;
    core.finish_run().await;
    assert_eq!(resumes(), 1);
}
