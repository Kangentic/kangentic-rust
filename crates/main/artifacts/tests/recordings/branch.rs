//! Which commits a checkout's branch holds, asked of this computer's git in a repository of the test's own.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_artifacts::design_kit::is_ancestor_of_head;
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::git::{Git, GitParts};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use serde_json::{Map, Value};

struct Silent;

impl Telemetry for Silent {
    fn track_event(&self, _name: &str, _properties: Map<String, Value>) {}

    fn report_handled_error(&self, _report: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Silent {
    fn report_handled_error(&self, _error: &Caught, _details: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn git_of_this_computer() -> Git {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| None),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock: Arc::new(SystemClock),
        reports: Arc::new(Silent),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("the test has no worker"))),
        line_count_policy: UtilityRestartPolicy::new(
            line_count_policy_options(),
            Arc::new(Silent),
            Arc::default(),
        ),
        resolve_shell_launch: Arc::new(|command| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    })
}

fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The case of `design-kit.test.ts`.
// runs-here: it starts git alone, in a folder of its own.
#[tokio::test]
async fn knows_the_commits_of_a_branch() {
    let folder = tempfile::tempdir().unwrap();
    let commit = |message: &str| {
        git(
            folder.path(),
            &["commit", "-q", "--allow-empty", "-m", message],
        );
        git(folder.path(), &["rev-parse", "HEAD"])
    };
    git(folder.path(), &["init", "-q", "-b", "trunk"]);
    let first = commit("first");
    let head = commit("second");
    git(folder.path(), &["checkout", "-q", "-b", "side"]);
    let side = commit("side");
    git(folder.path(), &["checkout", "-q", "trunk"]);

    let client = git_of_this_computer();
    let checkout = folder.path().to_str().unwrap();
    for (commit, expected) in [
        (first.as_str(), true),
        (&head, true),
        (&first[..7], true),
        (&side, false),
        (&"0".repeat(40), false),
        ("not a commit", false),
    ] {
        assert_eq!(
            is_ancestor_of_head(&client, checkout, commit).await,
            expected,
            "{commit}"
        );
    }
    let missing = folder.path().join("no-such-folder");
    assert!(!is_ancestor_of_head(&client, missing.to_str().unwrap(), &first).await);
}
