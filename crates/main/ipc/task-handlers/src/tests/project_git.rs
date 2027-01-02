//! What the app's own git does for a project that is deleted: its spare worktrees and its folder, on the real
//! disk in a temp folder.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, Processes, Signal, SignalError, SignalTarget,
    SpawnOptions, SystemProcesses,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_git_core::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteLineCount, RemoteWorkingFile,
};
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::create::spare_worktree::{ReferencedFolders, SpareInputs};
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_ipc_task_lifecycle::app::{FixedTags, Reports};
use kangentic_ipc_task_lifecycle::worktrees::spare_worktrees::{SparePool, SpareSweeps};
use kangentic_workflows::agent::agent_app::Background;

use super::folders::{FaultyDisk, TempFolder, worktrees_on, worktrees_starting};
use crate::projects::{AppProjectGit, ProjectGit};

/// What the pool of spare worktrees was asked.
#[derive(Default)]
struct Pool(RefCell<Vec<String>>);

impl SparePool for Pool {
    fn stop(&self, project_path: &str) -> LocalBoxFuture<'static, ()> {
        self.0.borrow_mut().push(format!("stop {project_path}"));
        Box::pin(async {})
    }

    fn sweep(
        &self,
        project_path: &str,
        inputs: Option<SpareInputs>,
        referenced: ReferencedFolders,
    ) -> LocalBoxFuture<'static, Result<(), WorktreeError>> {
        let kept = referenced().map(|folders| folders.len()).ok();
        let is_wanted = inputs.is_some();
        self.0.borrow_mut().push(format!(
            "sweep {project_path}, wanted: {is_wanted}, kept: {kept:?}"
        ));
        Box::pin(async { Ok(()) })
    }
}

struct Nothing;

impl Background for Nothing {
    fn spawn(&self, _: LocalBoxFuture<'static, ()>) {
        unreachable!("a removal is waited for")
    }
}

impl Reports for Nothing {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{source}: {error}")
    }
}

fn project_git(pool: Rc<Pool>) -> AppProjectGit {
    let platform = Platform::current();
    AppProjectGit {
        worktrees: worktrees_on(&FaultyDisk::default()),
        spares: SpareSweeps {
            pool,
            background: Rc::new(Nothing),
            reports: Rc::new(Nothing),
        },
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: Arc::new(SystemFiles),
        platform,
    }
}

/// A git that runs nothing until somebody accepts the license of Xcode.
struct Unlicensed;

impl Processes for Unlicensed {
    fn spawn(&self, _: &str, _: &[String], _: &SpawnOptions) -> Child {
        let (tells, events) = tokio::sync::mpsc::unbounded_channel();
        let words = "You have not agreed to the Xcode license agreements.\n";
        let ended = ExitStatus {
            code: Some(69),
            signal: None,
        };
        for event in [
            ChildEvent::Spawned,
            ChildEvent::Stderr(words.as_bytes().to_vec()),
            ChildEvent::Exit(ended.clone()),
            ChildEvent::Close(ended),
        ] {
            tells.send(event).unwrap();
        }
        Child {
            handle: Arc::new(Ended),
            events,
        }
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        unreachable!()
    }
}

struct Ended;

impl ChildHandle for Ended {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, _: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _: Signal) -> bool {
        false
    }
}

/// So that the folder can be opened. The start of a task then says what is wrong.
#[tokio::test]
async fn a_folder_whose_git_cannot_run_is_told_as_one_without_commits() {
    let git = AppProjectGit {
        worktrees: worktrees_starting(&FaultyDisk::default(), Arc::new(Unlicensed)),
        ..project_git(Rc::default())
    };
    let asked = git.worktrees.git().has_commits("/a folder").await;
    assert!(asked.is_err());
    assert!(!git.has_commits("/a folder").await);
}

/// The git of a folder on another computer: a repository's own checkout on `main`.
struct FarGit;

impl RemoteGitRunner for FarGit {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        _: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        let asked: Vec<&str> = args.iter().map(String::as_str).collect();
        let printed = match asked.as_slice() {
            ["rev-parse", "--is-inside-work-tree"] => "true",
            ["rev-parse", "--show-prefix"] => "",
            ["rev-parse", "--git-dir" | "--git-common-dir"] => ".git",
            ["symbolic-ref", ..] => "main",
            _ => "0123456789012345678901234567890123456789",
        };
        let result = RemoteGitResult {
            code: 0,
            stdout: printed.as_bytes().to_vec(),
            stderr: String::new(),
        };
        Box::pin(async move { Ok(result) })
    }

    fn read_object<'a>(
        &'a self,
        _: &'a str,
        _: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        unreachable!()
    }

    fn read_working_file<'a>(&'a self, _: &'a str, _: u64) -> RemoteAnswer<'a, RemoteWorkingFile> {
        unreachable!()
    }

    fn count_untracked<'a>(&'a self, _: &'a [String]) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        unreachable!()
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        unreachable!()
    }
}

#[tokio::test]
async fn only_a_folder_on_another_computer_is_probed_there() {
    let git = project_git(Rc::default());
    git.worktrees
        .git()
        .set_remote_git_resolver(Some(Arc::new(|folder| {
            (folder == "/far/project").then(|| Arc::new(FarGit) as Arc<dyn RemoteGitRunner>)
        })));

    assert!(git.probe_on_host("/near/project").is_none());
    let probe = git.probe_on_host("/far/project").unwrap().await.unwrap();

    assert!(probe.is_git_repo);
    assert!(probe.has_commits);
    assert!(!probe.is_inside_worktree);
    assert_eq!(probe.current_branch.as_deref(), Some("main"));
}

#[tokio::test]
async fn a_deleted_projects_spare_worktrees_are_stopped_and_none_is_kept_or_made() {
    let pool = Rc::new(Pool::default());
    let git = project_git(pool.clone());

    git.discard_spares("a project").await.unwrap();

    assert_eq!(
        *pool.0.borrow(),
        [
            "stop a project",
            "sweep a project, wanted: false, kept: Some(0)",
        ]
    );
}

#[tokio::test]
async fn the_folder_of_a_deleted_project_goes_with_all_in_it_and_a_refusal_is_told() {
    let folder = TempFolder::new();
    folder.write("gone/deep/er/a.txt", "x");
    folder.write("kept/a.txt", "x");
    let git = project_git(Rc::default());
    let options = RemoveWithRetryOptions {
        delays: vec![Duration::ZERO],
        inner_max_retries: 0,
        inner_retry_delay: Duration::ZERO,
        budget: None,
    };

    git.remove_folder(&folder.at("gone"), &options)
        .await
        .unwrap();

    assert!(!folder.exists("gone"));
    assert!(folder.exists("kept/a.txt"));
    // What the disk refuses is told.
    let refused = format!("{}\0", folder.at("kept"));
    git.remove_folder(&refused, &options).await.unwrap_err();
    assert!(folder.exists("kept/a.txt"));
}
