//! What a phone sees of a task's changes, from a real git in a folder of the test's own.

use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{NodeError, SystemProcesses};
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::diff_watcher::DiffWatcher;
use kangentic_git_core::diff::diff_watcher::folder_watches::{
    FolderWatches, OpenWatch, TellWatch, WatchScope,
};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::{Git, GitParts};
use serde_json::{Map, Value, json};

use crate::app::PhoneDiffs;
use crate::desktop::DesktopDiffs;
use crate::testing::TestBackground;
use crate::tests::world::read;

struct FixedTime;

impl Clock for FixedTime {
    fn now_ms(&self) -> i64 {
        1_766_480_887_654
    }
}

struct Silent;

impl Telemetry for Silent {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}
    fn report_handled_error(&self, _: HandledError) {}
    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Silent {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        panic!("{error}")
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// Watches nothing, and counts the folders that are watched now.
#[derive(Default)]
struct CountedWatches(Arc<AtomicUsize>);

struct Counted(Arc<AtomicUsize>);

impl OpenWatch for Counted {}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FolderWatches for CountedWatches {
    fn open(&self, _: &str, _: &WatchScope, _: TellWatch) -> Result<Box<dyn OpenWatch>, NodeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Counted(Arc::clone(&self.0))))
    }
}

fn git() -> Git {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    let policy = UtilityRestartPolicy::new(
        line_count_policy_options(),
        Arc::new(Silent),
        Arc::default(),
    );
    Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| None),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock: Arc::new(FixedTime),
        reports: Arc::new(Silent),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
        line_count_policy: policy,
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    })
}

fn run(folder: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn diffs(watches: &Arc<AtomicUsize>) -> DesktopDiffs {
    let watcher = DiffWatcher::new(git(), Arc::new(CountedWatches(Arc::clone(watches))));
    DesktopDiffs::new(git(), Arc::new(watcher), Rc::new(TestBackground::default()))
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_phone_sees_the_changes_of_the_folder_it_asks_about() {
    let folder = tempfile::tempdir().unwrap();
    let at = folder.path();
    run(at, &["init", "-q", "-b", "main"]);
    run(at, &["config", "user.email", "dev@example.com"]);
    run(at, &["config", "user.name", "Dev"]);
    run(at, &["config", "commit.gpgsign", "false"]);
    run(at, &["config", "core.autocrlf", "false"]);
    std::fs::write(at.join("a.txt"), "one\n").unwrap();
    run(at, &["add", "a.txt"]);
    run(at, &["commit", "-q", "-m", "first"]);
    run(at, &["checkout", "-q", "-b", "task"]);
    std::fs::write(at.join("a.txt"), "two\n").unwrap();
    run(at, &["commit", "-q", "-am", "second"]);

    let directory = at.to_str().unwrap();
    let diffs = diffs(&Arc::default());
    let asked = json!({ "projectPath": directory, "baseBranch": "main" });
    let listed = diffs.files(directory, read(&asked)).await.unwrap();
    assert_eq!(listed.files.len(), 1);
    assert_eq!(listed.files[0].path, "a.txt");

    let asked = json!({
        "projectPath": directory, "baseBranch": "main", "filePath": "a.txt",
        "status": listed.files[0].status,
    });
    let content = diffs.file_content(directory, read(&asked)).await.unwrap();
    assert_eq!(content.original, "one\n");
    assert_eq!(content.modified, "two\n");
}

/// A folder that is still watched cannot be removed on Windows, and a watch that stays costs work for ever.
#[tokio::test]
async fn a_watch_ends_when_the_phone_stops_the_folder_is_released_or_the_link_closes() {
    let folders = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let [first, second, third] = folders
        .each_ref()
        .map(|folder| folder.path().to_str().unwrap());
    let open = Arc::new(AtomicUsize::new(0));
    let diffs = diffs(&open);
    let now = || open.load(Ordering::SeqCst);

    let stop = diffs.watch(first, Rc::new(|| {}));
    let of_one = now();
    assert!(of_one > 0);
    stop();
    assert_eq!(now(), 0);

    // Each is kept, because whoever holds a stop has not used it.
    let _second = diffs.watch(second, Rc::new(|| {}));
    let _third = diffs.watch(third, Rc::new(|| {}));
    assert_eq!(now(), of_one * 2);
    diffs.release_under(second);
    assert_eq!(now(), of_one);
    diffs.close_all();
    assert_eq!(now(), 0);
}
