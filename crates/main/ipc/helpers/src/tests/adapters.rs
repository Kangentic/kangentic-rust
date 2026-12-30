//! The thin parts that hand a call on to a database or to the disk.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, SystemFiles};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOutput};
use kangentic_config::config::{
    AppPaths, ConfigManager, LaunchEnvironment, SettingsOutside, WriteFailureNotices,
    atomic_write_json, platform_name,
};
use kangentic_config::disk::{Disk, LocalDisk};
use kangentic_config::outside::{
    ErrorReports, HandledReport, Later, OpenReads, ReportLevel, ReportTags, SafeWrite,
};
use kangentic_db_repositories::{TaskLinkInput, WorkflowCreateInput};
use kangentic_devtools::preview::stop::{PreviewStopBounds, PreviewStops};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use serde_json::{Value, from_value, json};
use tokio::runtime::Handle;

use super::bench::Bench;
use super::world::FakeApp;
use crate::project_entry_search::{DiskFolders, WorkspaceFolders};
use crate::task_cleanup::outside::{Distros, WorktreePreviews};
use crate::task_delete::{AskedTaskIds, drain_auto_name_asked_ids};

/// A workflow and its links are read back from the database of the project they were written to.
#[test]
fn a_projects_workflows_and_task_links_are_those_of_its_database() {
    // Each name under `sql` is a project with a database.
    let world = json!({ "sql": { "p": [], "other": [] } });
    let app = FakeApp::new(&Bench::new(), from_value(world).unwrap());
    let repos = app.repos();
    let home = repos.of(Some("p")).unwrap();
    let workflow = home
        .workflows()
        .create(&WorkflowCreateInput::default())
        .unwrap();
    home.task_links()
        .insert(TaskLinkInput {
            workflow_id: workflow.id.clone(),
            blocker_project_id: "p".to_owned(),
            blocker_task_id: "a".to_owned(),
            blocked_project_id: "other".to_owned(),
            blocked_task_id: "b".to_owned(),
        })
        .unwrap();
    let links = home.task_links().list_for_workflow(&workflow.id).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        app.rows("p", "SELECT blocker_task_id FROM task_links"),
        json!([{ "blocker_task_id": "a" }])
    );
    assert_eq!(app.rows("other", "SELECT id FROM workflows"), json!([]));
}

/// The list of a project's files for the composer's `@`, from the disk.
#[tokio::test]
async fn the_folders_of_a_project_are_read_from_the_disk() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join("src")).unwrap();
    fs::write(folder.path().join("read me.md"), "x").unwrap();
    let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let folders = DiskFolders(Arc::new(SystemFiles));

    let mut entries = folders
        .entries_in(folder.path().to_str().unwrap().to_owned())
        .await
        .unwrap();
    entries.sort_by(|(left, _), (right, _)| left.cmp(right));
    assert_eq!(
        entries,
        [
            ("read me.md".to_owned(), EntryKind::File),
            ("src".to_owned(), EntryKind::Directory),
        ]
    );
    let asked = vec![path("src"), path("gone.rs"), path("read me.md")];
    let missing = folders.missing(asked).await;
    assert_eq!(missing, [path("gone.rs")].into());
    assert!(folders.entries_in(path("gone.rs")).await.is_err());
}

struct Quiet;

impl ErrorReports for Quiet {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}
    fn send(&self, _: HandledReport) {}
}

impl SafeWrite for Quiet {
    fn write_json(&self, path: &Path, value: &Value, _: &'static str) -> bool {
        LocalDisk.create_folder(path.parent().unwrap()).unwrap();
        atomic_write_json(&LocalDisk, path, value).unwrap();
        true
    }
}

impl OpenReads for Quiet {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let content = fs::read(path);
        Box::pin(async move { content })
    }

    fn is_rename_blocked(&self, _: &Path) -> bool {
        false
    }

    fn blocking_rename(&self, _: &Path) -> Option<Later<()>> {
        None
    }
}

/// The settings of an app whose folders are all below `root`.
fn settings(root: &Path) -> ConfigManager {
    let text = |name: &str| root.join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        home: text("home"),
        ..LaunchEnvironment::default()
    })
    .unwrap();
    let outside = SettingsOutside {
        disk: Arc::new(LocalDisk),
        writer: Arc::new(Quiet),
        open_reads: Arc::new(Quiet),
        notices: Arc::new(WriteFailureNotices::new(Arc::new(Quiet))),
        now: Arc::new(std::time::Instant::now),
        timer: Arc::new(|_, _| {}),
        platform: platform_name(),
        runtime: Handle::current(),
    };
    ConfigManager::new(paths, outside)
}

/// `autoNameAskedTaskIds`: the user is asked once about naming a task, and a task that goes is forgotten.
#[tokio::test]
async fn the_tasks_asked_about_naming_are_kept_in_the_settings() {
    let folder = tempfile::tempdir().unwrap();
    let settings = settings(folder.path());
    let asked: &dyn AskedTaskIds = &settings;
    assert!(asked.read().is_empty());
    asked.save(vec!["a".to_owned(), "b".to_owned()]);
    assert_eq!(asked.read(), ["a", "b"]);
    drain_auto_name_asked_ids(asked, &["a"]);
    assert_eq!(asked.read(), ["b"]);
    assert_eq!(
        settings.load().get("autoNameAskedTaskIds"),
        Some(&json!(["b"]))
    );
}

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_766_480_887_654
    }
}

/// A distro is asked about through `wsl.exe`, which is stood in for here.
#[tokio::test]
async fn a_distro_is_running_when_wsl_lists_it_and_its_facts_are_read_from_it() {
    let asked: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let heard = Arc::clone(&asked);
    let distros = WslDistros::new(
        Arc::new(move |args: Vec<String>, _: Duration| {
            let lists = args.first().is_some_and(|first| first == "-l");
            heard.lock().unwrap().push(args);
            let said: Result<ExecOutput, ExecError> = if lists {
                Ok(ExecOutput {
                    stdout: "Ubuntu\r\n".to_owned(),
                    stderr: String::new(),
                })
            } else {
                Err(ExecError::HostTimeout {
                    method: "exec".to_owned(),
                })
            };
            Box::pin(async move { said }) as BoxFuture<'static, Result<ExecOutput, ExecError>>
        }),
        Arc::new(FixedClock),
    );
    assert!(<WslDistros as Distros>::is_running(&distros, "Ubuntu").await);
    assert!(!<WslDistros as Distros>::is_running(&distros, "Debian").await);
    assert!(
        <WslDistros as Distros>::facts(&distros, "Ubuntu")
            .await
            .is_err()
    );
    let asked = asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|args| args.starts_with(&["-d".to_owned(), "Ubuntu".to_owned()])),
        "{asked:?}"
    );
}

/// Every process is there, and none can be started.
struct AllAlive;

impl Processes for AllAlive {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("{command}")
    }

    fn signal(&self, _: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        assert!(signal.is_none(), "a preview is asked to stop, never ended");
        Ok(())
    }
}

/// The preview that runs in a worktree that is about to go is told to stop, by the file its launcher waits for.
#[tokio::test]
async fn a_preview_in_a_worktree_is_asked_to_stop_by_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let kept = folder.path().join(".kangentic");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("preview-5200.pid"), "4242").unwrap();
    let stops = PreviewStops {
        files: Arc::new(SystemFiles),
        processes: Arc::new(AllAlive),
        clock: Arc::new(FixedClock),
        platform: Platform::current(),
        own_pid: 1,
        parent_pid: None,
        listing: None,
        bounds: PreviewStopBounds {
            acknowledge_ms: 0,
            stop_ms: 0,
            tree_ms: 0,
        },
    };
    let worktrees = [folder.path().to_str().unwrap().to_owned()];
    <PreviewStops as WorktreePreviews>::stop(&stops, &worktrees).await;
    let said = fs::read_to_string(kept.join("preview-5200.stop")).unwrap();
    assert_eq!(said, "worktree-removal");
}
