//! The checkout of a new Command Terminal on a real repository in a temp folder. What the start does with the answers
//! is in `command_terminals.rs`.

use std::process::Command;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::error::PlainError;
use kangentic_git_core::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::spawn_with_abort::ShellLaunch;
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

/// Looking at the branch and at the start point at once changes neither what is said nor where the folder ends.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_folder_goes_on_to_its_start_point_as_with_two_questions() {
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
    let asked = "origin/main";
    assert!(checkout.head_beside(asked).await.is_err(), "it has no commit yet");

    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    assert_eq!(
        checkout.head_beside(asked).await.unwrap(),
        "main",
        "origin has no main"
    );
    assert!(checkout.fast_forward(asked).await.is_err());

    let first = git(&["rev-parse", "HEAD"]);
    git(&["update-ref", "refs/remotes/origin/main", &first]);
    assert_eq!(checkout.head_beside(asked).await.unwrap(), "main");
    checkout.fast_forward(asked).await.unwrap();
    assert_eq!(git(&["rev-parse", "HEAD"]), first);

    git(&["checkout", "-q", "-b", "other"]);
    git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    let second = git(&["rev-parse", "HEAD"]);
    git(&["update-ref", "refs/remotes/origin/main", &second]);
    // The folder is on the start point's commit, and its branch is the wrong one.
    assert_eq!(checkout.head_beside(asked).await.unwrap(), "other");
    checkout.check_out("main").await.unwrap();
    assert_eq!(git(&["rev-parse", "HEAD"]), first);
    checkout.fast_forward(asked).await.unwrap();
    assert_eq!(git(&["rev-parse", "main"]), second);

    git(&["checkout", "-q", "--detach"]);
    assert_eq!(
        checkout.head_beside(asked).await.unwrap(),
        checkout.head().await.unwrap()
    );
}
