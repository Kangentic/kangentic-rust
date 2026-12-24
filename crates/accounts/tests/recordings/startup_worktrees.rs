//! The app of `fixtures/record/startup.ts` as far as its worktrees go: its facts, its disk, its git and its host.

use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_accounts::startup::can_recreate_worktree;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteGitUnavailableError, RemoteLineCount,
    RemoteWorkingFile,
};
use kangentic_git_core::spawn_with_abort::ShellLaunch;
use kangentic_git_core::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::disk::{DiskError, LinkKind, WorktreeDisk};
use kangentic_git_worktrees::local_only_commits::PullRequests;
use kangentic_git_worktrees::remote_worktree::{
    RemotePendingChanges, RemoteWorktreeAnswer, RemoteWorktreeBackend, RemoteWorktreeOwnership,
    RemoteWorktreeRemoval, WorktreeOwner,
};
use kangentic_git_worktrees::work_state::{CreatePullRequestAvailability, PullRequestHeadLocation};
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktree_manager::{CreationOptions, EnsureWorktreeResult, WorktreeGitConfig};
use kangentic_git_worktrees::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::worktrees::{AppFiles, DirectoryMoves};
use kangentic_git_worktrees::{WorktreeError, Worktrees, WorktreesParts};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{AppConfig, PRState, Swimlane, Task};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::fake_disk::FakeDisk;
use crate::script::{Outside, Sent, assign, replay};
use crate::{each_case, lock};

pub const NOW: &str = "2026-02-03T04:05:06.007Z";

pub fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

pub fn plain<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

/// Lays the members of `over` on `base`, objects into objects.
pub fn laid(base: Value, over: &Value) -> Value {
    match (base, over) {
        (Value::Object(mut all), Value::Object(over)) => {
            for (name, value) in over {
                let under = all.get(name).cloned().unwrap_or_default();
                all.insert(name.clone(), laid(under, value));
            }
            Value::Object(all)
        }
        (_, over) => over.clone(),
    }
}

/// What the rest of the app is and answers.
pub struct World {
    pub outside: Arc<Outside>,
    pub facts: Mutex<Value>,
    pub disk: Arc<FakeDisk>,
}

impl World {
    pub fn of(case: &Case) -> Arc<Self> {
        let mut facts = world();
        assign(&mut facts, &case.argument::<Value>(1));
        Arc::new(Self {
            outside: Arc::default(),
            facts: Mutex::new(facts),
            disk: Arc::new(FakeDisk::of(case)),
        })
    }

    pub fn fact(&self, name: &str) -> Value {
        lock(&self.facts)[name].clone()
    }

    pub fn text(&self, name: &str) -> Option<String> {
        self.fact(name).as_str().map(str::to_owned)
    }

    pub fn config(&self) -> AppConfig {
        read(laid(plain(&AppConfig::default()), &self.fact("config")))
    }
}

fn world() -> Value {
    json!({
        "agents": [
            {
                "name": "claude", "displayName": "Claude Code", "createsId": true,
                "resumePromptDelivery": "command-line", "restoresMode": true, "approvesPlans": true,
                "remoteCliName": "claude", "readsStatus": true, "gone": false,
                "exitSequence": ["\u{3}", "/exit\r"], "env": { "AGENT": "claude" }, "typesFirstPrompt": true,
            },
            {
                "name": "codex", "displayName": "Codex", "createsId": true, "freshPromptDelivery": "typed",
                "resumePromptDelivery": "typed", "readsStatus": true, "gone": true,
                "launchOptions": [
                    { "id": "screen", "label": "Screen", "description": "A screen.", "default": true },
                ],
            },
            { "name": "gemini", "displayName": "Gemini", "resumePromptDelivery": "no-resume" },
        ],
        "config": {},
        "defaults": { "agent": null, "model": null, "effort": null },
        "profiles": [],
        "mcp": { "url": "http://127.0.0.1:4100/mcp", "token": "secret" },
        "shell": "/bin/bash",
        "cliPaths": { "claude": "/bin/claude", "codex": "/bin/codex", "gemini": "/bin/gemini" },
        "sessions": [],
        "moving": [],
        "resuming": [],
        "spawned": "running",
        "account": null,
        "host": null,
        "hostOwner": "ours",
        "branchSha": null,
        "alive": [],
        "adopts": true,
        "planMode": null,
        "recap": { "summary": null, "tail": null, "git": null },
        "startsFirstAgents": true,
    })
}

pub struct FakeClock;

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        NOW.parse::<jiff::Timestamp>().unwrap().as_millisecond()
    }
}

/// A start only asks about worktrees, so nothing here changes one.
impl WorktreeDisk for FakeDisk {
    fn read_link(&self, _path: &str) -> io::Result<String> {
        unreachable!("no worktree is made")
    }

    fn make_link(&self, _target: &str, _link: &str, _kind: LinkKind) -> io::Result<()> {
        unreachable!("no worktree is made")
    }

    fn unlink(&self, _path: &str) -> io::Result<()> {
        unreachable!("no worktree is removed")
    }

    fn set_mode(&self, _path: &str, _mode: u32) -> io::Result<()> {
        unreachable!("no worktree is made")
    }

    fn is_read_only(&self, _path: &str) -> io::Result<bool> {
        unreachable!("no worktree is removed")
    }

    fn accessed_ns(&self, _path: &str) -> io::Result<i128> {
        unreachable!("no worktree is made")
    }

    fn set_times(&self, _path: &str, _modified_ns: i128, _accessed_ns: Option<i128>) -> io::Result<()> {
        unreachable!("no worktree is made")
    }

    fn make_directory(&self, _path: &str) -> io::Result<()> {
        unreachable!("no worktree is made")
    }
}

/// What a start never asks of the rest.
pub struct NotAsked;

impl Processes for NotAsked {
    fn spawn(&self, _command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("no program is started")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("no program is ended")
    }
}

impl Telemetry for NotAsked {
    fn track_event(&self, _name: &str, _properties: Map<String, Value>) {
        unreachable!("nothing is counted here")
    }

    fn report_handled_error(&self, _report: HandledError) {
        unreachable!("nothing is reported here")
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl PullRequests for NotAsked {
    fn state_by_number<'a>(
        &'a self,
        _repo_cwd: &'a str,
        _number: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>> {
        unreachable!("no pull request is read")
    }

    fn is_foreign_to<'a>(&'a self, _url: &'a str, _repo_cwd: &'a str) -> BoxFuture<'a, bool> {
        unreachable!("no pull request is read")
    }

    fn create_availability<'a>(&'a self, _repo_cwd: &'a str) -> BoxFuture<'a, CreatePullRequestAvailability> {
        unreachable!("no pull request is read")
    }

    fn head_location<'a>(
        &'a self,
        _repo_cwd: &'a str,
        _repository: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        unreachable!("no pull request is read")
    }
}

impl DirectoryMoves for NotAsked {
    fn rename_with_retry<'a>(&'a self, _from: &'a str, _to: &'a str) -> BoxFuture<'a, Result<(), DiskError>> {
        unreachable!("no folder is moved")
    }

    fn is_transient(&self, _code: &str) -> bool {
        unreachable!("no folder is moved")
    }
}

impl AppFiles for NotAsked {
    fn read_file_tracked<'a>(&'a self, _path: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        unreachable!("no worktree is made")
    }

    fn open_read_blocking_rename<'a>(&'a self, _path: &'a str) -> BoxFuture<'a, ()> {
        unreachable!("no worktree is made")
    }

    fn safe_write_json(&self, _path: &str, _value: &Value, _source: &'static str) -> bool {
        unreachable!("no worktree is made")
    }
}

impl WorktreeProcesses for NotAsked {
    fn reap<'a>(&'a self, _path: &'a str, _timeout: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        unreachable!("no program is ended")
    }

    fn holders<'a>(&'a self, _path: &'a str, _timeout: Duration) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        unreachable!("no program is looked for")
    }
}

/// The worktrees of the project's host.
struct WorktreesOnHost {
    world: Arc<World>,
    project_path: String,
}

impl RemoteWorktreeBackend for WorktreesOnHost {
    fn ensure_worktree<'a>(
        &'a self,
        _task: &'a Task,
        _git_config: &'a WorktreeGitConfig,
        _options: CreationOptions<'a>,
    ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult> {
        unreachable!("no worktree is made")
    }

    fn remove_worktree<'a>(
        &'a self,
        _worktree_path: &'a str,
        _owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval> {
        unreachable!("no worktree is removed")
    }

    fn worktree_ownership<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership> {
        let owner = json!({ "id": owner.id, "branch": owner.branch });
        let told = json!(["ownership", self.project_path, worktree_path, owner]);
        let world = Arc::clone(&self.world);
        let asked = self
            .world
            .outside
            .later(told, move || match world.text("hostOwner").unwrap().as_str() {
                "ours" => RemoteWorktreeOwnership::Ours,
                "not-ours" => RemoteWorktreeOwnership::NotOurs,
                _ => RemoteWorktreeOwnership::Gone,
            });
        Box::pin(async move {
            asked
                .await
                .map_err(|error| WorktreeError::Outside(Arc::new(PlainError::new(error.to_string()))))
        })
    }

    fn pending_changes<'a>(
        &'a self,
        _worktree_path: &'a str,
        _owner: Option<&'a WorktreeOwner>,
    ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges> {
        unreachable!("no worktree is removed")
    }
}

/// The commit of a branch is all that is asked of git.
struct GitOfWorld {
    world: Arc<World>,
    directory: String,
}

impl RemoteGitRunner for GitOfWorld {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        _timeout: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        let branch = args.last().unwrap().replacen("refs/heads/", "", 1);
        let world = Arc::clone(&self.world);
        let told = json!(["branchSha", self.directory, branch]);
        let asked = self.world.outside.later(told, move || {
            let sha = world.text("branchSha");
            RemoteGitResult {
                code: i64::from(sha.is_none()),
                stdout: sha.map_or_else(Vec::new, |sha| format!("{sha}\n").into_bytes()),
                stderr: String::new(),
            }
        });
        Box::pin(async move {
            asked
                .await
                .map_err(|error| RemoteGitUnavailableError::new(error.to_string(), None).into())
        })
    }

    fn read_object<'a>(
        &'a self,
        _object_name: &'a str,
        _options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        unreachable!("only a commit is read")
    }

    fn read_working_file<'a>(
        &'a self,
        _relative_path: &'a str,
        _max_bytes: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        unreachable!("only a commit is read")
    }

    fn count_untracked<'a>(
        &'a self,
        _relative_paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        unreachable!("only a commit is read")
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        unreachable!("only a commit is read")
    }
}

fn no_worker<Worker>() -> Result<Worker, PlainError> {
    Err(PlainError::new("the test has no worker"))
}

/// The app's own worktrees, over the disk, the git and the host of the case.
pub fn worktrees_of(world: &Arc<World>, off_main: &Arc<OffMain>) -> Worktrees {
    let policy = |options| UtilityRestartPolicy::new(options, Arc::new(NotAsked), Arc::default());
    let git = Git::new(GitParts {
        off_main: Arc::clone(off_main),
        files: Arc::clone(&world.disk) as _,
        platform: Platform::Linux,
        environment: Arc::new(Environment::default),
        current_directory: Arc::new(|| None),
        look_up: Arc::new(|_| Box::pin(async { Vec::new() })),
        clock: Arc::new(FakeClock),
        reports: Arc::new(Sent::default()),
        start_line_count_worker: Arc::new(no_worker),
        line_count_policy: policy(line_count_policy_options()),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    });
    let of_git = Arc::clone(world);
    git.set_remote_git_resolver(Some(Arc::new(move |directory: &str| {
        Some(Arc::new(GitOfWorld {
            world: Arc::clone(&of_git),
            directory: directory.to_owned(),
        }) as Arc<dyn RemoteGitRunner>)
    })));
    let disk: Arc<dyn WorktreeDisk> = Arc::<FakeDisk>::clone(&world.disk);
    let copy_policy = policy(worktree_copy_policy_options());
    let copy_client = WorktreeCopyClient::new(
        Arc::new(no_worker),
        copy_policy,
        Arc::clone(&disk),
        Platform::Linux,
    );
    let worktrees = Worktrees::new(WorktreesParts {
        git,
        disk,
        pull_requests: Arc::new(NotAsked),
        directory_moves: Arc::new(NotAsked),
        app_files: Arc::new(NotAsked),
        processes: Arc::new(NotAsked),
        telemetry: Arc::new(NotAsked),
        copy_client: Arc::new(copy_client),
        worktree_folders_of: |_| HashSet::new(),
    });
    let of_host = Arc::clone(world);
    worktrees.set_remote_worktree_resolver(Some(Arc::new(move |project_path: &str| {
        of_host.text("host").map(|_| {
            Arc::new(WorktreesOnHost {
                world: Arc::clone(&of_host),
                project_path: project_path.to_owned(),
            }) as Arc<dyn RemoteWorktreeBackend>
        })
    })));
    worktrees
}

/// A case gives the members that are asked about. The rest are those of a task on the board.
#[test]
fn says_whether_a_worktree_can_be_made_again_as_the_original() {
    each_case("startup-can-recreate", |case| {
        let world = World::of(case);
        let connection = project_in_memory(&SystemStamps).unwrap();
        connection.execute_batch(&case.argument::<String>(0)).unwrap();
        let tasks = TaskRepository::new(&connection, &SystemStamps);
        let lanes = SwimlaneRepository::new(&connection, &SystemStamps);
        let (on_board, lane) = (tasks.get_by_id("a").unwrap(), lanes.get_by_id("doing").unwrap());
        let off_main = Arc::new(OffMain::new(Arc::new(NotAsked), Platform::Linux, None));
        let worktrees = worktrees_of(&world, &off_main);
        let defaults = world.fact("defaults");
        let answers = case.argument::<Vec<Value>>(2).into_iter().map(|step| {
            let task: Task = read(laid(plain(&on_board), &step["values"][0]));
            let given = &step["values"][1];
            let lane: Option<Swimlane> = (!given.is_null()).then(|| read(laid(plain(&lane), given)));
            let answer = replay(can_recreate_worktree(
                &worktrees,
                &task,
                lane.as_ref(),
                defaults["agent"].as_str(),
                step["values"][2].as_str().unwrap(),
                &world.config(),
            ));
            let mut taken = world.outside.take();
            taken.insert("answers".to_owned(), json!([[0, answer]]));
            taken.insert("rows".to_owned(), json!([]));
            Value::Object(taken)
        });
        case.assert_returns(&answers.collect::<Value>());
        case.assert_files(&world.disk.files());
    });
}
