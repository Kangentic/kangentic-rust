//! What happens to a task's artifacts when it is deleted or done, with the cases of the original's test.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_artifacts::design_kit::{KitBuild, KitCapture, KitKey, PageKit, write_design_kit};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::local::{LocalDisk, PatientDisk};
use kangentic_artifacts::listeners::Listening;
use kangentic_artifacts::service::{LocalArtifacts, TaskArtifactIndex};
use kangentic_artifacts::store::{ArtifactFileInput, LocalArtifactStore, SaveVersionInput};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostCommandAccess, ProjectHosts};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, PathPresence, RemoveFilesResult,
};
use kangentic_shared_types::{LocalArtifactSummary, LocalArtifactsChangedEvent, ProjectRemote};
use tempfile::TempDir;

use super::local::{PlainDisk, local_disk};
use super::support::{MemoryFs, machine, plain_error};

const TASK: &str = "11111111-2e84-4348-85f6-a36480245a20";
const OTHER: &str = "22222222-2e84-4348-85f6-a36480245a20";

#[derive(Default)]
struct Reports(Mutex<Vec<String>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
        self.0.lock().unwrap().push(details.tags["stage"].clone());
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// How many artifacts the index names, and each count that was written to it.
#[derive(Default)]
struct Index {
    stored: Mutex<usize>,
    writes: Mutex<Vec<usize>>,
    is_locked: AtomicBool,
}

impl TaskArtifactIndex for Index {
    fn set_local_artifacts(
        &self,
        _task_id: &str,
        summaries: &[LocalArtifactSummary],
    ) -> Result<bool> {
        if self.is_locked.load(Ordering::SeqCst) {
            return Err(plain_error("database is locked"));
        }
        self.writes.lock().unwrap().push(summaries.len());
        let mut stored = self.stored.lock().unwrap();
        let changed = *stored != summaries.len();
        *stored = summaries.len();
        Ok(changed)
    }
}

/// Deletes nothing while a program holds the files open.
#[derive(Default)]
struct HeldDisk {
    is_held: AtomicBool,
}

#[async_trait]
impl PatientDisk for HeldDisk {
    async fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        PlainDisk.rename(from, to).await
    }

    async fn delete_tree(&self, path: &str) -> io::Result<()> {
        if self.is_held.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        PlainDisk.delete_tree(path).await
    }
}

struct Setup {
    disk: Arc<HeldDisk>,
    folder: TempDir,
    artifacts: LocalArtifacts,
    reports: Arc<Reports>,
    index: Arc<Index>,
    announced: Arc<Mutex<Vec<LocalArtifactsChangedEvent>>>,
    _listening: Listening,
}

impl Setup {
    fn new(indexed: usize) -> Self {
        let hosts = ProjectHosts {
            platform: Platform::current(),
            remote_of_project: Arc::new(|path| {
                if path == "/unlisted" {
                    return Err(HostError::new("database is locked"));
                }
                Ok((path == "/shells/lab").then(|| ProjectRemote {
                    host_id: "host-1".to_owned(),
                    path: "/home/dev/lab".to_owned(),
                }))
            }),
            access: Arc::new(|_| None),
        };
        let reports = Arc::new(Reports::default());
        let disk = Arc::new(HeldDisk::default());
        let local = LocalDisk {
            patient: disk.clone(),
            ..local_disk()
        };
        let artifacts = LocalArtifacts::new(hosts, local, reports.clone());
        let announced = Arc::new(Mutex::new(Vec::new()));
        let heard = announced.clone();
        let listening = artifacts
            .changed()
            .listen(move |event: &LocalArtifactsChangedEvent| {
                heard.lock().unwrap().push(event.clone())
            });
        let index = Arc::new(Index::default());
        *index.stored.lock().unwrap() = indexed;
        Self {
            disk,
            folder: tempfile::tempdir().unwrap(),
            artifacts,
            reports,
            index,
            announced,
            _listening: listening,
        }
    }

    fn project(&self) -> String {
        self.folder.path().to_string_lossy().into_owned()
    }

    fn make(&self, folder: &[&str]) -> PathBuf {
        let start = self.folder.path().join(".kangentic");
        let made = folder.iter().fold(start, |path, part| path.join(part));
        fs::create_dir_all(&made).unwrap();
        fs::write(made.join("artifact.json"), "{}").unwrap();
        made
    }

    fn tasks(&self) -> Arc<dyn TaskArtifactIndex> {
        self.index.clone()
    }

    fn reported(&self) -> Vec<String> {
        self.reports.0.lock().unwrap().clone()
    }

    fn announced(&self) -> usize {
        self.announced.lock().unwrap().len()
    }

    async fn done(&self, task_id: &str) {
        let project = self.project();
        self.artifacts
            .remove_task_artifacts_on_done("project-1", Some(&project), &self.tasks(), task_id)
            .await;
    }
}

#[tokio::test]
async fn a_deleted_task_loses_its_artifacts_drawings_and_publish_folder_and_no_other_task_does() {
    let setup = Setup::new(0);
    let publishing = format!("{TASK}-publish");
    let gone = [
        setup.make(&["artifacts", TASK, "aaaaaaaaaaaa"]),
        setup.make(&["drawings", TASK, "boards"]),
        setup.make(&["drawings", &publishing, "boards"]),
    ];
    let other = format!("{OTHER}-publish");
    let kept = [
        setup.make(&["artifacts", OTHER]),
        setup.make(&["drawings", OTHER]),
        setup.make(&["drawings", &other]),
    ];
    let project = setup.project();
    setup
        .artifacts
        .remove_task_artifacts(Some(&project), TASK)
        .await;
    assert!(gone.iter().all(|folder| !folder.exists()));
    assert!(kept.iter().all(|folder| folder.exists()));
    assert_eq!(setup.reported(), Vec::<String>::new());
}

#[tokio::test]
async fn a_removal_that_fails_is_reported_and_one_with_no_project_does_nothing() {
    let setup = Setup::new(0);
    setup.artifacts.remove_task_artifacts(None, TASK).await;
    assert_eq!(setup.reported(), Vec::<String>::new());
    setup.disk.is_held.store(true, Ordering::SeqCst);
    let project = setup.project();
    setup
        .artifacts
        .remove_task_artifacts(Some(&project), TASK)
        .await;
    assert_eq!(setup.reported(), ["task_delete"]);
}

#[tokio::test]
async fn a_project_that_cannot_be_looked_up_is_reported_and_has_no_design_kit() {
    let setup = Setup::new(0);
    setup
        .artifacts
        .remove_task_artifacts(Some("/unlisted"), TASK)
        .await;
    assert_eq!(setup.reported(), ["task_delete"]);
    let line = setup.artifacts.design_kit_line(Some("/unlisted")).await;
    assert_eq!(line, None);
}

#[tokio::test]
async fn a_done_task_loses_its_folder_and_its_index_and_that_is_announced() {
    let setup = Setup::new(1);
    let folder = setup.make(&["artifacts", TASK, "aaaaaaaaaaaa"]);
    setup.done(TASK).await;
    assert!(!folder.exists());
    assert_eq!(*setup.index.writes.lock().unwrap(), [0]);
    let announced = setup.announced.lock().unwrap().clone();
    let event = serde_json::to_value(&announced).unwrap();
    let expected = serde_json::json!([
        { "projectId": "project-1", "taskId": TASK, "artifactId": null, "version": null },
    ]);
    assert_eq!(event, expected);
    assert_eq!(setup.reported(), Vec::<String>::new());
}

#[tokio::test]
async fn a_done_task_whose_index_was_empty_announces_nothing() {
    let setup = Setup::new(0);
    let folder = setup.make(&["artifacts", TASK, "aaaaaaaaaaaa"]);
    setup.done(TASK).await;
    assert!(!folder.exists());
    setup.done(OTHER).await;
    assert_eq!((setup.announced(), setup.reported().len()), (0, 0));
}

#[tokio::test]
async fn a_done_task_whose_removal_or_index_fails_is_reported_by_stage() {
    let setup = Setup::new(1);
    setup.disk.is_held.store(true, Ordering::SeqCst);
    setup.done(TASK).await;
    setup.disk.is_held.store(false, Ordering::SeqCst);
    assert_eq!(setup.index.writes.lock().unwrap().len(), 0);
    setup.index.is_locked.store(true, Ordering::SeqCst);
    let folder = setup.make(&["artifacts", TASK, "aaaaaaaaaaaa"]);
    setup.done(TASK).await;
    assert!(!folder.exists());
    assert_eq!(setup.reported(), ["done_delete", "done_index"]);
    assert_eq!(setup.announced(), 0);
}

#[tokio::test]
async fn a_done_task_writes_its_index_after_a_refresh_that_was_running() {
    let setup = Setup::new(0);
    let store = LocalArtifactStore::new(Arc::new(MemoryFs::default()), Arc::default(), machine());
    let page = SaveVersionInput {
        task_id: TASK.to_owned(),
        name: Some("Stale".to_owned()),
        files: vec![ArtifactFileInput::bytes("index.html", "x")],
        ..SaveVersionInput::default()
    };
    store.save_version(&page).await.unwrap();
    let tasks = setup.tasks();
    let (refreshed, ()) = tokio::join!(
        setup.artifacts.refresh_index(&store, &tasks, TASK),
        setup.done(TASK)
    );
    assert!(refreshed.unwrap().changed);
    assert_eq!(*setup.index.writes.lock().unwrap(), [1, 0]);
}

#[tokio::test]
async fn a_failed_refresh_reaches_its_own_caller_and_the_next_one_runs() {
    let setup = Setup::new(0);
    let project = setup.project();
    let store = setup
        .artifacts
        .store(&setup.artifacts.place(&project).unwrap())
        .unwrap();
    let tasks = setup.tasks();
    setup.index.is_locked.store(true, Ordering::SeqCst);
    let failed = setup.artifacts.refresh_index(&store, &tasks, TASK).await;
    assert_eq!(failed.unwrap_err().to_string(), "database is locked");
    setup.index.is_locked.store(false, Ordering::SeqCst);
    let next = setup.artifacts.refresh_index(&store, &tasks, TASK).await;
    assert!(!next.unwrap().changed);
}

#[tokio::test]
async fn a_project_whose_host_is_not_set_up_is_refused() {
    let setup = Setup::new(0);
    let place = setup.artifacts.place("/shells/lab").unwrap();
    let refusal = "This project's host is not available, so its artifacts cannot be reached. Try again once it reconnects.";
    let errors = [
        setup.artifacts.store(&place).err().unwrap(),
        setup.artifacts.design_kit(&place).err().unwrap(),
        setup
            .artifacts
            .drawings(&place, "/shells/lab")
            .err()
            .unwrap(),
    ];
    assert!(errors.iter().all(|error| error.to_string() == refusal));
}

/// `designKitLineFor`: the newest kit of the project, and nothing for a project that has none.
#[tokio::test]
async fn names_the_newest_design_kit_of_a_project() {
    let setup = Setup::new(0);
    let project = setup.project();
    assert_eq!(setup.artifacts.design_kit_line(None).await, None);
    assert_eq!(setup.artifacts.design_kit_line(Some("")).await, None);
    assert_eq!(setup.artifacts.design_kit_line(Some(&project)).await, None);
    // Its host cannot be reached.
    assert_eq!(
        setup.artifacts.design_kit_line(Some("/shells/lab")).await,
        None
    );

    let kit = setup
        .artifacts
        .design_kit(&setup.artifacts.place(&project).unwrap())
        .unwrap();
    for (key, page, now_ms) in [
        ("7d41e09", "board", 1_797_501_600_000),
        ("1111111", "older", 1_797_415_200_000),
    ] {
        let capture = KitCapture {
            url: format!("http://localhost:5173/{page}"),
            kit: PageKit {
                sheets: vec![".a{}".to_owned()],
                page: "<main></main>".to_owned(),
                fragments: Vec::new(),
                assets: IndexMap::new(),
            },
            picks: Vec::new(),
        };
        let build = KitBuild {
            commit: format!("{key}{}", "a".repeat(33)),
            dirty: false,
        };
        let target = KitKey {
            key: key.to_owned(),
            build: Some(build),
        };
        write_design_kit(kit.as_ref(), &capture, &target, now_ms)
            .await
            .unwrap();
    }
    let line = setup
        .artifacts
        .design_kit_line(Some(&project))
        .await
        .unwrap();
    let start = "This project has a design kit, captured from http://localhost:5173/board on 2026-12-17 at 10:00 UTC, a build of 7d41e09. ";
    assert!(line.starts_with(start), "{line}");
}

#[tokio::test]
async fn a_done_task_with_no_project_folder_removes_and_writes_nothing() {
    let setup = Setup::new(1);
    for project in [None, Some("")] {
        setup
            .artifacts
            .remove_task_artifacts_on_done("project-1", project, &setup.tasks(), TASK)
            .await;
    }
    assert_eq!(setup.index.writes.lock().unwrap().len(), 0);
    assert_eq!((setup.announced(), setup.reported().len()), (0, 0));
}

/// A host that is set up and is asked for nothing.
struct IdleHost;

impl HostCommandAccess for IdleHost {
    fn run_command(&self, _: HostCommandRequest) -> Later<Result<HostCommandResult, HostError>> {
        unreachable!("no command runs on this host")
    }
}

impl HostAccess for IdleHost {
    fn host_id(&self) -> &str {
        "host-1"
    }

    fn path_presence(&self, _: Vec<String>) -> Later<Result<Vec<PathPresence>, HostError>> {
        unreachable!("no path is looked up")
    }

    fn remove_files(&self, _: Vec<String>) -> Later<Result<RemoveFilesResult, HostError>> {
        unreachable!("no file is removed")
    }

    fn listening_ports(&self) -> Later<Result<Vec<u16>, HostError>> {
        unreachable!("no port is asked for")
    }
}

#[tokio::test]
async fn the_drawings_of_a_project_on_a_host_are_the_folder_on_that_host() {
    let hosts = ProjectHosts {
        platform: Platform::current(),
        remote_of_project: Arc::new(|_| {
            Ok(Some(ProjectRemote {
                host_id: "host-1".to_owned(),
                path: "/home/dev/lab".to_owned(),
            }))
        }),
        access: Arc::new(|_| Some(Arc::new(IdleHost) as Arc<dyn HostAccess>)),
    };
    let artifacts = LocalArtifacts::new(hosts, local_disk(), Arc::new(Reports::default()));
    let place = artifacts.place("/shells/lab").unwrap();
    let drawings = artifacts.drawings(&place, "/shells/lab").unwrap();
    assert_eq!(drawings.root(), "/home/dev/lab/.kangentic/drawings");
}
