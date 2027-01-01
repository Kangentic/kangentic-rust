//! The seeder of artifacts and the picture of a board, over the real store in a folder of the test.
//!
//! The originals have no test of either, so what is expected follows from their code and from the samples in
//! `tests/fixtures/artifact-samples`.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_artifacts::actions::ArtifactActions;
use kangentic_artifacts::error::Result as ArtifactResult;
use kangentic_artifacts::files::local::{LocalDisk, PatientDisk};
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::outside::{Machine, TaskLocks};
use kangentic_artifacts::page::live_page::{LivePage, PageFrame, StillPage, StillPages, StillWork};
use kangentic_artifacts::pictures::picture::{
    ENCODE_TIMEOUT, HeifDecoder, HeifImage, PICTURE_THREAD_TIMEOUT, PictureThreads, PictureWorker,
    RgbaPicture,
};
use kangentic_artifacts::pictures::picture_size::{PictureCrop, PictureSize};
use kangentic_artifacts::pictures::{ArtifactPictures, CaptureOrder, PicturePngs};
use kangentic_artifacts::server::ArtifactServers;
use kangentic_artifacts::server::site::ViewerFolder;
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_devtools::artifact_picture::{SavedArtifactBoards, respond_artifact_picture};
use kangentic_devtools::seed::artifacts::ArtifactSeeds;
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_types::{LocalArtifact, Project};
use serde_json::{Value, json};

use crate::artifact_picture::Board;
use crate::fakes::START;

/// A second later each time it is asked, so nothing is made at the same time.
struct Ticking(AtomicI64);

impl Clock for Ticking {
    fn now_ms(&self) -> i64 {
        self.0.fetch_add(1000, Ordering::SeqCst)
    }
}

/// Fails the test on every report.
struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        panic!("{error}")
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// Moves and deletes at once. The real one waits and tries again.
struct PlainDisk;

#[async_trait]
impl PatientDisk for PlainDisk {
    async fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(from, to)
    }

    async fn delete_tree(&self, path: &str) -> io::Result<()> {
        fs::remove_dir_all(path)
    }
}

/// The lock of a task, and what the app was told while it was held.
#[derive(Default)]
struct App {
    locked: Arc<AtomicBool>,
    announced: Mutex<Vec<[String; 2]>>,
}

struct Unlock(Arc<AtomicBool>);

impl Drop for Unlock {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl TaskLocks for App {
    fn lock(&self, _: &str) -> BoxFuture<'static, Box<dyn Send>> {
        let locked = self.locked.clone();
        async move {
            assert!(!locked.swap(true, Ordering::SeqCst));
            Box::new(Unlock(locked)) as Box<dyn Send>
        }
        .boxed()
    }
}

impl App {
    fn announce(&self, project_id: &str, task_id: &str) {
        assert!(self.locked.load(Ordering::SeqCst));
        let told = [project_id, task_id].map(str::to_owned);
        self.announced.lock().unwrap().push(told);
    }
}

/// Nothing in the port reads an HEIC yet.
struct NoHeif;

impl HeifDecoder for NoHeif {
    fn images<'a>(&self, _: &'a [u8]) -> Option<Vec<Box<dyn HeifImage + 'a>>> {
        None
    }
}

struct NoLocks;

impl TaskLocks for NoLocks {
    fn lock(&self, _: &str) -> BoxFuture<'static, Box<dyn Send>> {
        async { panic!("a picture takes no lock") }.boxed()
    }
}

/// The hidden page of the viewer, once its board is drawn.
#[derive(Clone, Default)]
struct Viewer(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl PageFrame for Viewer {
    fn id(&self) -> &str {
        "viewer"
    }

    fn url(&self) -> &str {
        "viewer"
    }

    async fn evaluate(&self, script: &str) -> ArtifactResult<Value> {
        Ok(match script {
            _ if script.contains("stillHeight") => json!(700),
            _ if script.contains("stillWidth") => Value::Null,
            _ => json!("ready"),
        })
    }

    async fn children(&self) -> ArtifactResult<Vec<Arc<dyn PageFrame>>> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl LivePage for Viewer {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn url(&self) -> String {
        String::new()
    }

    async fn title(&self) -> String {
        String::new()
    }

    fn main_frame(&self) -> Arc<dyn PageFrame> {
        Arc::new(self.clone())
    }

    async fn capture(&self, part: Option<PictureCrop>) -> ArtifactResult<RgbaPicture> {
        assert_eq!(part, None);
        Ok(RgbaPicture {
            width: 3,
            height: 2,
            rgba: vec![255; 24],
        })
    }
}

impl StillPage for Viewer {
    fn resize(&self, _: PictureSize) {}

    fn failed_frames(&self) -> Vec<String> {
        Vec::new()
    }
}

#[async_trait]
impl StillPages for Viewer {
    async fn with_still_page(
        &self,
        url: &str,
        _: PictureSize,
        work: StillWork<'_>,
    ) -> ArtifactResult<()> {
        self.0.lock().unwrap().push(url.to_owned());
        work(Arc::new(self.clone())).await;
        Ok(())
    }
}

struct Stage {
    board: Board,
    project: Project,
    artifacts: LocalArtifacts,
    machine: Machine,
    threads: Arc<PictureThreads>,
}

impl Stage {
    fn new() -> Self {
        let board = Board::new();
        let project = board.project();
        let machine = Machine {
            clock: Arc::new(Ticking(AtomicI64::new(START))),
            random: Arc::new(SystemRandom),
        };
        let hosts = ProjectHosts {
            platform: Platform::current(),
            remote_of_project: Arc::new(|_| Ok(None)),
            access: Arc::new(|_| None),
        };
        let disk = LocalDisk {
            disk: Arc::new(SystemFiles),
            patient: Arc::new(PlainDisk),
            platform: Platform::current(),
            machine: machine.clone(),
        };
        Self {
            board,
            project,
            artifacts: LocalArtifacts::new(hosts, disk, Arc::new(NoReports)),
            machine,
            threads: Arc::new(PictureThreads::new(
                Arc::new(PictureWorker {
                    decoder: Arc::new(NoHeif),
                }),
                PICTURE_THREAD_TIMEOUT,
                ENCODE_TIMEOUT,
            )),
        }
    }

    fn seeds(&self, app: &Arc<App>) -> ArtifactSeeds {
        let worktree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let conversions = FileConversions::new(
            Platform::current(),
            self.threads.clone(),
            Arc::new(NoReports),
        );
        ArtifactSeeds {
            data: self.board.test.data.clone(),
            locks: app.clone(),
            announce: {
                let app = app.clone();
                Box::new(move |project_id, task_id| app.announce(project_id, task_id))
            },
            artifacts: self.artifacts.clone(),
            conversions: Arc::new(conversions),
            disk: Arc::new(SystemFiles),
            platform: Platform::current(),
            worktree: worktree.to_string_lossy().into_owned(),
        }
    }

    async fn held(&self) -> Vec<LocalArtifact> {
        let place = self.artifacts.place(&self.project.path).unwrap();
        let store = self.artifacts.store(&place).unwrap();
        store.list(&self.board.task_id).await.unwrap()
    }
}

/// A sample that is no longer read, or an order that changed, shows in the overview at once.
#[tokio::test]
async fn seeds_an_artifact_of_every_sample() {
    let stage = Stage::new();
    let app = Arc::new(App::default());
    let changes = Arc::new(Mutex::new(Vec::new()));
    let heard = changes.clone();
    let _listening = stage.artifacts.changed().listen(move |event| {
        heard
            .lock()
            .unwrap()
            .push(event.artifact_id.clone().unwrap());
    });
    let seeds = stage.seeds(&app);
    let task_id = &stage.board.task_id;
    let seeded = seeds.seed(&stage.project.id, task_id).await.unwrap();

    let samples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/artifact-samples");
    let entries: Vec<_> = fs::read_dir(samples).unwrap().map(Result::unwrap).collect();
    assert_eq!(
        seeded.artifacts,
        f64::from(u32::try_from(entries.len()).unwrap())
    );
    let held = stage.held().await;
    assert_eq!(held.len(), entries.len());

    let canvas = held
        .iter()
        .find(|artifact| artifact.name == "Checkout canvas")
        .unwrap();
    let numbers: Vec<_> = canvas
        .versions
        .iter()
        .map(|version| version.number)
        .collect();
    assert_eq!(numbers, [1.0, 2.0, 3.0]);
    assert!(canvas.original.is_none());
    for artifact in held.iter().filter(|artifact| artifact.id != canvas.id) {
        assert!(
            artifact.versions.is_empty() && artifact.original.is_some(),
            "{}",
            artifact.name
        );
    }

    let told = [stage.project.id.clone(), task_id.clone()];
    assert_eq!(*app.announced.lock().unwrap(), [told]);
    assert!(!app.locked.load(Ordering::SeqCst));
    let ids: Vec<_> = held.iter().map(|artifact| artifact.id.clone()).collect();
    assert_eq!(*changes.lock().unwrap(), ids);
    let indexed = stage.board.task().local_artifacts.unwrap();
    assert_eq!(indexed.len(), entries.len());
}

/// Kept from 0.74.0: a seed looks for no set that is there. Each press adds one, and the ones before it stay.
#[tokio::test]
async fn a_second_seed_adds_a_set_beside_the_first() {
    let stage = Stage::new();
    let worktree = tempfile::tempdir().unwrap();
    let samples = worktree.path().join("tests/fixtures/artifact-samples");
    fs::create_dir_all(samples.join("board/v1")).unwrap();
    fs::write(samples.join("board/v1/index.html"), "<p>1</p>").unwrap();
    fs::write(samples.join("Notes.md"), "a").unwrap();
    let mut seeds = stage.seeds(&Arc::new(App::default()));
    seeds.worktree = worktree.path().to_string_lossy().into_owned();
    let mut ids: Vec<Vec<String>> = Vec::new();
    for count in [2.0, 4.0] {
        let seeded = seeds.seed(&stage.project.id, &stage.board.task_id).await;
        assert_eq!(seeded.unwrap().artifacts, count);
        let held = stage.held().await;
        ids.push(held.into_iter().map(|artifact| artifact.id).collect());
    }
    assert!(ids[0].iter().all(|id| ids[1].contains(id)));
    ids[1].sort();
    ids[1].dedup();
    assert_eq!(ids[1].len(), 4);
}

/// A link is neither a file nor a folder, so it is no sample, as in the original.
#[cfg(unix)]
#[tokio::test]
async fn takes_no_link_for_a_sample() {
    let stage = Stage::new();
    let worktree = tempfile::tempdir().unwrap();
    let samples = worktree.path().join("tests/fixtures/artifact-samples");
    fs::create_dir_all(&samples).unwrap();
    fs::write(samples.join("Notes.md"), "a").unwrap();
    std::os::unix::fs::symlink(samples.join("Notes.md"), samples.join("Again.md")).unwrap();
    let mut seeds = stage.seeds(&Arc::new(App::default()));
    seeds.worktree = worktree.path().to_string_lossy().into_owned();
    let seeded = seeds.seed(&stage.project.id, &stage.board.task_id).await;
    assert_eq!(seeded.unwrap().artifacts, 1.0);
}

/// The order is that of `seedArtifacts`: the files and then the folders, both from Z to A without regard to
/// case, and the versions of a folder by their number.
#[tokio::test]
async fn seeds_in_the_order_the_overview_turns_around() {
    let stage = Stage::new();
    let worktree = tempfile::tempdir().unwrap();
    let samples = worktree.path().join("tests/fixtures/artifact-samples");
    for (path, text) in [
        ("Alpha.md", "a"),
        ("beta.md", "b"),
        ("Card.md", "c"),
        ("Another board/v1/index.html", "<p>1</p>"),
        ("board/v10/index.html", "<p>10</p>"),
        ("board/v2/index.html", "<p>2</p>"),
        ("board/notes/index.html", "<p>no version</p>"),
    ] {
        let path = samples.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut seeds = stage.seeds(&Arc::new(App::default()));
    seeds.worktree = worktree.path().to_string_lossy().into_owned();
    seeds
        .seed(&stage.project.id, &stage.board.task_id)
        .await
        .unwrap();

    let held = stage.held().await;
    let names: Vec<_> = held.iter().map(|artifact| artifact.name.as_str()).collect();
    assert_eq!(names, ["Card", "beta", "Alpha", "board", "Another board"]);
    let folder = Path::new(&stage.project.path).join(".kangentic/artifacts");
    let folder = folder.join(&stage.board.task_id).join(&held[3].id);
    let version = |number: u32| fs::read_to_string(folder.join(format!("v{number}/index.html")));
    assert!(version(1).unwrap().contains("<p>2</p>"));
    assert!(version(2).unwrap().contains("<p>10</p>"));
    assert!(version(3).is_err());
}

#[tokio::test]
async fn seeds_only_a_task_that_is_on_the_board() {
    let stage = Stage::new();
    let app = Arc::new(App::default());
    let seeds = stage.seeds(&app);
    let refusal = async |project_id: &str, task_id: &str| {
        let refused = seeds.seed(project_id, task_id).await;
        refused.unwrap_err().to_string()
    };
    let task_id = &stage.board.task_id;
    assert_eq!(
        refusal("none", task_id).await,
        "The project is not registered"
    );
    assert_eq!(
        refusal(&stage.project.id, "none").await,
        "The task is not on the board"
    );
    assert!(app.announced.lock().unwrap().is_empty());
}

// runs-here: the server listens on 127.0.0.1, and nobody asks it here.
#[tokio::test]
async fn draws_the_asked_board_of_a_saved_version() {
    let stage = Stage::new();
    let seeds = stage.seeds(&Arc::new(App::default()));
    seeds
        .seed(&stage.project.id, &stage.board.task_id)
        .await
        .unwrap();
    let held = stage.held().await;
    let canvas = held
        .iter()
        .find(|artifact| !artifact.versions.is_empty())
        .unwrap();

    let viewer = Viewer::default();
    let folder = ViewerFolder {
        root: None,
        platform: Platform::current(),
        files: Arc::new(SystemFiles),
    };
    let servers = ArtifactServers::new(folder, stage.machine.clone(), Arc::new(NoReports));
    let order = Arc::new(CaptureOrder::default());
    let boards = Arc::new(SavedArtifactBoards {
        actions: ArtifactActions {
            artifacts: stage.artifacts.clone(),
            servers: Arc::new(servers),
            locks: Arc::new(NoLocks),
            machine: stage.machine.clone(),
        },
        pictures: Arc::new(ArtifactPictures::new(
            Arc::new(viewer.clone()),
            order,
            Arc::new(NoReports),
        )),
        pngs: Arc::new(PicturePngs::new(stage.threads.clone(), Arc::new(NoReports))),
    });
    let ask = async |version: u32, board: f64| {
        let mut body = stage.board.body();
        body["artifactId"] = json!(canvas.id);
        body["version"] = json!(version);
        body["board"] = json!(board);
        let app = Some((stage.board.test.data.clone(), boards.clone() as _));
        let answered = respond_artifact_picture(&body, app).await;
        answered.unwrap_or_else(|refusal| refusal)
    };

    let reply = ask(2, 1.0).await;
    let body = reply.body.as_ref().unwrap();
    assert_eq!(
        (reply.status, &body["width"], &body["height"]),
        (200, &json!(3), &json!(2))
    );
    // How every PNG starts.
    assert!(body["png"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    let opened = viewer.0.lock().unwrap().clone();
    let [url] = opened.as_slice() else {
        panic!("{opened:?}")
    };
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert!(
        url.contains("&keep=1&v=2&") && url.ends_with("&still=1&b=1"),
        "{url}"
    );

    assert_eq!(ask(4, 0.0).await.status, 404);
    assert_eq!(ask(2, 1e12).await.status, 422);
    assert_eq!(viewer.0.lock().unwrap().len(), 1);
}
