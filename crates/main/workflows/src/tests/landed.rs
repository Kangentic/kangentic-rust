//! The app's own databases behind this crate's trait, over real files in a folder of the test's own.

use std::path::Path;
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
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases as AppDatabases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::git::{Git, GitParts};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::worktree::worktree_head::WorktreeWork;

use crate::WorkflowError;
use crate::agent::agent_app::Folders;
use crate::app::Databases;
use crate::turn::turn_app::Branches;

fn databases(folder: &Path) -> AppDatabases {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text(&folder.join("data"))),
        app_data: Some(text(&folder.join("settings"))),
        home: text(folder),
    });
    let stamps = Arc::new(SystemStamps);
    AppDatabases::new(
        paths.unwrap(),
        Arc::new(LocalDisk),
        stamps,
        ProjectAccess::Owner,
    )
}

fn count_workflows(database: &rusqlite::Connection) -> rusqlite::Result<i64> {
    database.query_row("SELECT count(*) FROM workflows", [], |row| row.get(0))
}

#[test]
fn a_database_that_was_closed_is_not_opened_again_for_work_that_kept_it() {
    let folder = tempfile::tempdir().unwrap();
    let app = databases(folder.path());
    let databases: &dyn Databases = &app;
    assert!(databases.existing("a").unwrap().is_none());
    assert!(databases.open("a").is_none());

    let kept = databases.get("a").unwrap().keep();
    assert_eq!(count_workflows(&kept.again().unwrap()).unwrap(), 0);
    assert!(databases.open("a").is_some());

    app.close_project("a");
    assert!(matches!(kept.again(), Err(WorkflowError::DatabaseClosed)));
    assert!(databases.open("a").is_none());
    assert!(databases.existing("a").unwrap().is_some());
}

#[test]
fn a_look_leaves_a_database_closed() {
    let folder = tempfile::tempdir().unwrap();
    let app = databases(folder.path());
    let databases: &dyn Databases = &app;
    let mut found = None;
    let mut look = |database: &rusqlite::Connection| {
        found = Some(count_workflows(database)?);
        Ok(())
    };
    databases.peek("a", &mut look).unwrap();
    drop(databases.get("a").unwrap());
    app.close_project("a");
    assert_eq!(found, None);

    let mut look = |database: &rusqlite::Connection| {
        found = Some(count_workflows(database)?);
        Ok(())
    };
    databases.peek("a", &mut look).unwrap();
    assert!(databases.open("a").is_none());
    assert_eq!(found, Some(0));
}

#[test]
fn the_app_disk_makes_dates_and_removes_a_folder_for_the_workflow_agent() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("sessions").join("w");
    let text = folder.to_string_lossy().into_owned();
    let disk: &dyn Folders = &SystemFiles;
    disk.create(&text).unwrap();
    disk.create(&text).unwrap();
    assert!(disk.exists(&text));

    let file = folder.join("status.json");
    let written = std::fs::File::create(&file).unwrap();
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_500);
    written.set_modified(time).unwrap();
    drop(written);
    let file = file.to_string_lossy().into_owned();
    assert_eq!(disk.modified_at(&file), Some(1_700_000_000_500.0));

    disk.remove(&text).unwrap();
    assert!(!disk.exists(&text));
    disk.remove(&text).unwrap();
    assert_eq!(disk.modified_at(&file), None);
}

struct Silent;

impl Telemetry for Silent {
    fn track_event(&self, _: &str, _: serde_json::Map<String, serde_json::Value>) {}

    fn report_handled_error(&self, _: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Silent {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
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

/// Leaves out the git settings of whoever runs the test, such as a hook or a key that signs each commit.
fn git(folder: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", folder.join("no-such.gitconfig"))
        .args(["-c", "user.name=Test", "-c", "user.email=dev@example.com"])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn the_work_of_a_task_is_read_from_its_own_checkout_against_its_base_branch() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let commit = |name: &str| {
        std::fs::write(root.join(name), name).unwrap();
        git(root, &["add", "--", name]);
        git(root, &["commit", "-q", "-m", name]);
    };
    git(root, &["init", "-q", "-b", "main"]);
    commit("base");
    git(root, &["checkout", "-q", "-b", "task"]);
    commit("one");
    commit("two");
    std::fs::write(root.join("not committed"), "x").unwrap();

    let checkouts = git_of_this_computer();
    let path = root.to_string_lossy();
    let work = Branches::work(&checkouts, &path, "main").await;
    assert_eq!(
        work,
        Some(WorktreeWork {
            branch: Some("task".to_owned()),
            commits_not_on_base: Some(2),
            uncommitted_files: 1,
        })
    );
    let missing = root.join("missing").to_string_lossy().into_owned();
    assert_eq!(Branches::work(&checkouts, &missing, "main").await, None);
}
