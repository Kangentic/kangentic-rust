//! The checkout of a new Command Terminal on a real repository in a temp folder. What the start does with the answers
//! is in `command_terminals.rs`.

use std::process::Command;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::{Git, GitParts};
use serde_json::{Map, Value};

use crate::command_terminals::{AppGit, StartGit as _};

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_766_480_887_654
    }
}

struct NoReports;

impl Telemetry for NoReports {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}
    fn report_handled_error(&self, _: HandledError) {}
    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for NoReports {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        unreachable!("{error}")
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn app_git() -> AppGit {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    AppGit(Arc::new(Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| None),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock: Arc::new(FixedClock),
        reports: Arc::new(NoReports),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
        line_count_policy: UtilityRestartPolicy::new(
            line_count_policy_options(),
            Arc::new(NoReports),
            Arc::default(),
        ),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    })))
}

/// A start stays on the branch the folder is on when tracked files are changed, and also when git cannot tell.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_changed_files_of_a_folder_are_listed_and_a_failed_look_is_no_clean_one() {
    let folder = tempfile::tempdir().unwrap();
    let output = Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .current_dir(folder.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let checkout = app_git().at(folder.path().to_str().unwrap()).await.unwrap();
    assert!(checkout.status().await.unwrap().is_empty());

    std::fs::write(folder.path().join("new file.txt"), "x").unwrap();
    let changed = checkout.status().await.unwrap();
    let paths: Vec<&str> = changed.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["new file.txt"]);
    assert_eq!(
        changed[0].working_dir, '?',
        "git does not know it, so it holds no switch back"
    );

    let added = Command::new("git")
        .args(["add", "new file.txt"])
        .current_dir(folder.path())
        .output()
        .unwrap();
    assert!(added.status.success(), "{added:?}");
    let changed = checkout.status().await.unwrap();
    assert_eq!(
        (changed[0].index, changed[0].working_dir == '?'),
        ('A', false),
        "a tracked change holds the switch back"
    );

    std::fs::rename(folder.path().join(".git"), folder.path().join("moved")).unwrap();
    assert!(checkout.status().await.is_err());
}

/// The commit a shell that is ready is compared with. It is never the one from before a step that may have moved the folder.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_commit_of_a_folder_is_forgotten_before_it_may_move() {
    let folder = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(folder.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.email", "dev@example.com"),
        ("user.name", "Dev"),
        ("commit.gpgsign", "false"),
    ] {
        git(&["config", key, value]);
    }
    let checkout = app_git().at(folder.path().to_str().unwrap()).await.unwrap();
    assert!(checkout.head().await.is_err(), "it has no commit yet");
    assert_eq!(checkout.commit(), None);

    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let first = git(&["rev-parse", "HEAD"]);
    assert_eq!(checkout.head().await.unwrap(), "main");
    assert_eq!(checkout.commit().as_ref(), Some(&first));
    let asked = "origin/main";
    assert!(
        checkout.fast_forward(asked).await.is_err(),
        "origin has no main"
    );
    assert_eq!(checkout.commit(), None);

    git(&["checkout", "-q", "-b", "other"]);
    git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    let second = git(&["rev-parse", "HEAD"]);
    git(&["update-ref", "refs/remotes/origin/main", &second]);
    assert_eq!(checkout.head().await.unwrap(), "other");
    assert_eq!(checkout.commit().as_ref(), Some(&second));
    checkout.check_out("main").await.unwrap();
    assert_eq!(checkout.commit(), None);
    assert_eq!(checkout.head().await.unwrap(), "main");
    assert_eq!(checkout.commit().as_ref(), Some(&first));
    checkout.fast_forward(asked).await.unwrap();
    assert_eq!(checkout.commit(), None);
    assert_eq!(git(&["rev-parse", "main"]), second);

    git(&["checkout", "-q", "--detach"]);
    assert_eq!(checkout.head().await.unwrap(), "HEAD");
    assert_eq!(checkout.commit().as_ref(), Some(&second));
}
