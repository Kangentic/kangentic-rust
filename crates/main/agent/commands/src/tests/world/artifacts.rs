//! What the commands about artifacts and the design guide ask of the app. The files are real ones, on the disk in
//! memory. Nothing is drawn: the world says what came of a picture.

mod viewer_pictures;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_app_traits::PartError;
use kangentic_artifacts::actions::{ArtifactActions, ArtifactScope, OneOffFiles};
use kangentic_artifacts::artifacts::design_guide_source::DesignGuideSource;
use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_artifacts::canvas::motion_steps::{MotionStep, MotionStepMiss, StepMissReason};
use kangentic_artifacts::delivery::builds::ArtifactBuilds;
use kangentic_artifacts::delivery::notes_relay::{RelayOutcome, RelayedNotes};
use kangentic_artifacts::design_kit::{KitLocks, PageKit};
use kangentic_artifacts::files::local::LocalDisk;
use kangentic_artifacts::originals::brought::OriginalInput;
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::outside::{Machine, TaskLocks};
use kangentic_artifacts::pictures::picture::{
    DecodedPicture, PictureError, PictureJob, PictureThreads, PictureWork, RgbaPicture, Stop,
};
use kangentic_artifacts::pictures::talk::{PictureTarget, SelectorMiss};
use kangentic_artifacts::pictures::{
    DrawError, DrawnPicture, LabeledFrame, PicturePurpose, ShownPicture, ShownPictureType,
};
use kangentic_artifacts::server::ArtifactServers;
use kangentic_artifacts::server::site::ViewerFolder;
use kangentic_artifacts::service::{LocalArtifacts, TaskArtifactIndex};
use kangentic_artifacts::store::ArtifactFileInput;
use kangentic_db_repositories::TaskRepository;
use kangentic_design_serve::{ServeFailure, ServeState, ServedBuild};
use kangentic_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_remote_hosts::files::host_transfer::{HostAccess, ProjectHosts};
use kangentic_shared_types::{
    DesignGuideChange, LocalArtifact, LocalArtifactSummary, Number, Task, ViewerVersionRef,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::disk::Disk;
use super::{NOW, Said, TestHost, TestStamps, World};
use crate::app::{
    ArtifactTools, DeliveredPicture, DesignGuide, GuideEdit, NoteRelay, PictureFolder, Pictures,
    ServedBuilds, Shot,
};
use crate::{Caller, CapturedKit, CommandError};

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        NOW.parse::<jiff::Timestamp>().unwrap().as_millisecond()
    }
}

/// The bytes a recording gets: zeros, and the count of the ids at the end.
impl RandomSource for TestStamps {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        let count = self.next().to_be_bytes();
        bytes.fill(0);
        let length = bytes.len().min(6);
        let start = bytes.len() - length;
        bytes[start..].copy_from_slice(&count[8 - length..]);
        Ok(())
    }
}

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        false
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct NoWork;

impl PictureWork for NoWork {
    fn run(&self, _: PictureJob, _: &Stop) -> Result<DecodedPicture, PictureError> {
        panic!("not asked")
    }
}

struct NoLocks;

impl TaskLocks for NoLocks {
    fn lock(&self, _: &str) -> BoxFuture<'static, Box<dyn Send>> {
        Box::pin(async { Box::new(()) as Box<dyn Send> })
    }
}

fn plain_error(message: &str) -> PartError {
    PartError::Failed(Caught::named("Error", message))
}

/// An index to write, and where the answer goes.
type IndexWrite = (
    &'static str,
    String,
    Vec<LocalArtifactSummary>,
    mpsc::Sender<Result<bool, String>>,
);

/// The index is written on a thread that may block, and the tables are on the thread of the commands.
struct TestIndex(&'static str, UnboundedSender<IndexWrite>);

impl TaskArtifactIndex for TestIndex {
    fn set_local_artifacts(
        &self,
        task_id: &str,
        summaries: &[LocalArtifactSummary],
    ) -> Result<bool, PartError> {
        let (answer, written) = mpsc::channel();
        let write = (self.0, task_id.to_owned(), summaries.to_vec(), answer);
        self.1.send(write).unwrap();
        written.recv().unwrap().map_err(|error| plain_error(&error))
    }
}

pub(super) struct IndexWrites(UnboundedReceiver<IndexWrite>);

impl IndexWrites {
    /// Writes each index to the tables, until the app is gone.
    pub(super) async fn serve(mut self, world: Rc<World>) {
        while let Some((project_id, task_id, summaries, answer)) = self.0.recv().await {
            let tasks = TaskRepository::new(&world.databases[project_id], &*world.stamps);
            let written = tasks.set_local_artifacts(&task_id, &summaries);
            answer
                .send(written.map_err(|error| error.to_string()))
                .unwrap();
        }
    }
}

/// The artifacts of the projects `a` and `b`, and the writes to their indexes.
pub(super) fn artifact_tools(
    world: &Rc<World>,
    disk: &Disk,
    project_path: &str,
) -> ([ArtifactTools; 2], IndexWrites) {
    let platform = Platform::Windows;
    let reports: Arc<dyn ErrorReports> = Arc::new(NoReports);
    let machine = Machine {
        clock: Arc::new(FixedClock),
        random: Arc::new(TestStamps::clone(&world.stamps)),
    };
    let (remote, host, project_path) = (
        world.said.clone(),
        world.said.clone(),
        project_path.to_owned(),
    );
    let hosts = ProjectHosts {
        platform,
        remote_of_project: Arc::new(move |path| {
            Ok(remote.remote().filter(|_| path == project_path))
        }),
        access: Arc::new(move |_| {
            host.entry("host", "listening")?;
            Some(Arc::new(TestHost(host.clone())) as Arc<dyn HostAccess>)
        }),
    };
    let local = LocalDisk {
        disk: Arc::new(disk.clone()),
        patient: Arc::new(disk.clone()),
        platform,
        machine: machine.clone(),
    };
    let viewer = ViewerFolder {
        root: None,
        platform,
        files: Arc::new(disk.clone()),
    };
    let actions = Arc::new(ArtifactActions {
        artifacts: LocalArtifacts::new(hosts, local, reports.clone()),
        servers: Arc::new(ArtifactServers::new(
            viewer,
            machine.clone(),
            reports.clone(),
        )),
        locks: Arc::new(NoLocks),
        machine,
    });
    let threads = PictureThreads::new(
        Arc::new(NoWork),
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    let conversions = Arc::new(FileConversions::new(platform, Arc::new(threads), reports));
    let (sender, writes) = unbounded_channel();
    let builds = Arc::new(ArtifactBuilds::default());
    let kit_locks = Arc::new(KitLocks::default());
    let tools = ["a", "b"].map(|project_id| ArtifactTools {
        actions: actions.clone(),
        builds: builds.clone(),
        kit_locks: kit_locks.clone(),
        conversions: conversions.clone(),
        disk: Arc::new(disk.clone()),
        index: Arc::new(TestIndex(project_id, sender.clone())),
        pictures: world.clone(),
        served_builds: world.clone(),
        notes_relay: world.clone(),
    });
    (tools, IndexWrites(writes))
}

/// What an agent's session adds to who calls.
pub(super) fn artifact_caller(said: &Said) -> Caller {
    let role: Value = said.entry("caller", "designRole").unwrap_or_default();
    let kit: Option<Value> = said.part("kit");
    let captures: Option<Value> = said.part("captures");
    Caller {
        design_role: role.as_str().map(|role| match role {
            "drawer" => DesignRole::Drawer,
            "task_agent" => DesignRole::TaskAgent,
            "outside" => DesignRole::Outside,
            "unset" => DesignRole::Unset,
            other => panic!("no role {other}"),
        }),
        captured_original: said
            .part::<Option<Value>>("original")
            .map(|original| Rc::new(captured_original(&original))),
        captured_kit: kit.map(|kit| Rc::new(captured_kit(&kit))),
        picture_folder: captures.map(|captures| {
            Rc::new(Captures {
                said: said.clone(),
                captures,
                saved: Cell::new(0),
            }) as Rc<dyn PictureFolder>
        }),
        ..Caller::default()
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn captured_original(original: &Value) -> OriginalInput {
    let files = original["files"].as_array().unwrap().iter();
    let files =
        files.map(|file| ArtifactFileInput::bytes(text(&file["path"]), text(&file["text"])));
    let kind = serde_json::from_value(original["kind"].clone()).unwrap();
    OriginalInput {
        url: original["url"].as_str().map(str::to_owned),
        captured: original["captured"] == json!(true),
        provisional: original["provisional"] == json!(true),
        ..OriginalInput::new(text(&original["name"]), kind, files.collect())
    }
}

fn captured_kit(kit: &Value) -> CapturedKit {
    if let Some(detail) = kit["detail"].as_str() {
        return CapturedKit::Failed {
            detail: detail.to_owned(),
        };
    }
    let assets = kit["assets"].as_object().unwrap().iter();
    CapturedKit::Read {
        url: text(&kit["url"]),
        kit: PageKit {
            sheets: serde_json::from_value(kit["sheets"].clone()).unwrap(),
            page: text(&kit["page"]),
            fragments: serde_json::from_value(kit["fragments"].clone()).unwrap(),
            assets: assets
                .map(|(name, asset)| (name.clone(), text(asset).into_bytes()))
                .collect(),
        },
    }
}

/// The folder for the pictures of one call.
struct Captures {
    said: Said,
    captures: Value,
    saved: Cell<u32>,
}

impl PictureFolder for Captures {
    fn save(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<DeliveredPicture, CommandError>> {
        Box::pin(async move {
            let shown = String::from_utf8_lossy(&png);
            self.said.note_wait(json!(["save-picture", shown])).await;
            if let Some(error) = self.captures["fails"].as_str() {
                return Err(CommandError::App(error.into()));
            }
            self.saved.set(self.saved.get() + 1);
            Ok(DeliveredPicture {
                file_path: format!("/captures/{}.png", self.saved.get()),
                location: serde_json::from_value(self.captures["location"].clone()).unwrap(),
                local_file_path: self.captures["local"].as_str().map(str::to_owned),
                bytes: png.len() as u64,
            })
        })
    }
}

fn target_json(target: Option<&PictureTarget>) -> Value {
    match target {
        None => Value::Null,
        Some(PictureTarget::Selector(selector)) => json!({ "selector": selector }),
        Some(PictureTarget::Crop(crop)) => {
            let [x, y, width, height] = [crop.x, crop.y, crop.width, crop.height].map(Number::new);
            json!({ "x": x, "y": y, "width": width, "height": height })
        }
    }
}

fn step_json(step: &MotionStep) -> Value {
    match step {
        MotionStep::Wait(wait) => json!({ "wait": wait }),
        MotionStep::Click(selector) => json!({ "click": selector }),
        MotionStep::Picture(label) => json!({ "picture": label }),
        MotionStep::Wheel(wheel) => {
            let turn = json!({ "deltaX": wheel.delta_x, "deltaY": wheel.delta_y, "shiftKey": wheel.shift_key });
            let mut told = serde_json::Map::new();
            if let Some(selector) = &wheel.selector {
                told.insert("selector".to_owned(), json!(selector));
            }
            told.extend(turn.as_object().unwrap().clone());
            json!({ "wheel": told })
        }
    }
}

fn steps_json(steps: Option<&[MotionStep]>) -> Value {
    steps.map_or(Value::Null, |steps| steps.iter().map(step_json).collect())
}

fn image(size: &Value) -> Arc<RgbaPicture> {
    let edge = |name: &str| u32::try_from(size[name].as_u64().unwrap()).unwrap();
    Arc::new(RgbaPicture {
        width: edge("width"),
        height: edge("height"),
        rgba: Vec::new(),
    })
}

fn draw_error(fails: &Value) -> DrawError {
    let miss = fails["reason"].as_str().or(fails["selector"].as_str());
    if let Some(step) = fails["step"].as_u64() {
        return DrawError::Step(MotionStepMiss {
            step_index: usize::try_from(step).unwrap(),
            reason: match miss.unwrap() {
                "invalid" => StepMissReason::Invalid,
                "missing" => StepMissReason::Missing,
                _ => StepMissReason::LeftBoard,
            },
        });
    }
    match miss {
        Some("invalid") => DrawError::Selector(SelectorMiss::Invalid),
        Some(_) => DrawError::Selector(SelectorMiss::Missing),
        None if fails["capture"].is_string() => DrawError::Capture(PartError::Failed(
            Caught::named("PictureCaptureFailed", "The picture could not be drawn."),
        )),
        None => DrawError::Other(plain_error(fails["other"].as_str().unwrap())),
    }
}

impl World {
    /// What came of the picture. Without a word of the world it is a small one.
    fn drawn(&self) -> Result<Option<DrawnPicture>, DrawError> {
        let picture = self.said_of("picture");
        let picture = picture.unwrap_or_else(|| json!({ "width": 100, "height": 50 }));
        if picture.is_null() {
            return Ok(None);
        }
        if picture["fails"].is_object() {
            return Err(draw_error(&picture["fails"]));
        }
        let failed_frames: Option<Vec<String>> =
            serde_json::from_value(picture["failedFrames"].clone()).unwrap();
        let frames = picture["frames"].as_array().map(|frames| {
            let frames = frames.iter().map(|frame| LabeledFrame {
                label: text(&frame["label"]),
                image: image(frame),
                late_ms: frame["lateMs"].as_u64().unwrap_or_default(),
            });
            frames.collect()
        });
        Ok(Some(DrawnPicture {
            image: image(&picture),
            failed_frames: failed_frames.unwrap_or_default(),
            frames,
        }))
    }

    fn picture_shown(&self) -> Option<ShownPicture> {
        let small = json!({ "base64": "cGljdHVyZQ==", "mimeType": "image/png", "width": 100, "height": 50 });
        let shown = self.entry("picture", "shown").unwrap_or(small);
        let size = shown.is_object().then(|| image(&shown))?;
        Some(ShownPicture {
            base64: text(&shown["base64"]),
            mime_type: match shown["mimeType"].as_str().unwrap() {
                "image/png" => ShownPictureType::Png,
                _ => ShownPictureType::Jpeg,
            },
            width: size.width,
            height: size.height,
        })
    }
}

impl Pictures for World {
    fn saved<'a>(
        &'a self,
        scope: &'a ArtifactScope,
        artifact: &'a LocalArtifact,
        version: &'a ViewerVersionRef,
        shot: Shot<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>> {
        Box::pin(async move {
            let key = format!("{}:{}:{}", scope.project_id, scope.task_id, artifact.id);
            let (target, steps) = (target_json(shot.target), steps_json(shot.steps));
            self.note_wait(json!(["picture", key, version, shot.board, target, steps]))
                .await;
            self.drawn()
        })
    }

    fn draft<'a>(
        &'a self,
        files: Arc<dyn OneOffFiles>,
        shot: Shot<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>> {
        Box::pin(async move {
            let names = self.entry("picture", "reads").unwrap_or(json!([]));
            let mut read = Vec::new();
            for name in names.as_array().unwrap() {
                let bytes = files.read(name.as_str().unwrap()).await.unwrap();
                let start = bytes.map(|bytes| {
                    let start = &bytes[..bytes.len().min(400)];
                    String::from_utf8(start.to_vec()).unwrap()
                });
                read.push(json!([name, start]));
            }
            let (target, steps) = (target_json(shot.target), steps_json(shot.steps));
            self.note_wait(json!(["draft", shot.board, target, steps, read]))
                .await;
            self.drawn()
        })
    }

    fn png<'a>(
        &'a self,
        picture: &'a Arc<RgbaPicture>,
        purpose: PicturePurpose,
    ) -> LocalBoxFuture<'a, Result<Vec<u8>, PartError>> {
        Box::pin(async move {
            let RgbaPicture { width, height, .. } = **picture;
            let purpose = match purpose {
                PicturePurpose::Agent => "agent",
                PicturePurpose::MotionStep => "motion_step",
                other => panic!("no picture for {other:?}"),
            };
            self.note_wait(json!(["png", width, height, purpose])).await;
            Ok(format!("{width}x{height}").into_bytes())
        })
    }

    fn shown<'a>(
        &'a self,
        _: &'a Arc<RgbaPicture>,
        png: &'a [u8],
        over_link: bool,
    ) -> LocalBoxFuture<'a, Result<Option<ShownPicture>, PartError>> {
        Box::pin(async move {
            let png = String::from_utf8_lossy(png);
            self.note_wait(json!(["shown", png, over_link])).await;
            Ok(self.picture_shown())
        })
    }

    fn shown_strip<'a>(
        &'a self,
        frames: &'a [LabeledFrame],
        over_link: bool,
    ) -> LocalBoxFuture<'a, Result<Option<ShownPicture>, PartError>> {
        Box::pin(async move {
            let labels: Vec<&str> = frames.iter().map(|frame| frame.label.as_str()).collect();
            self.note_wait(json!(["shown-strip", labels, over_link]))
                .await;
            Ok(self.picture_shown())
        })
    }

    fn forget_version(&self, project_id: &str, task_id: &str, artifact_id: &str, version: u32) {
        let key = format!("{project_id}:{task_id}:{artifact_id}");
        self.note(json!(["forget-version", key, version]));
    }
}

fn served_build(task_id: &str, build: &Value) -> ServedBuild {
    ServedBuild {
        task_id: task_id.to_owned(),
        url: text(&build["url"]),
        port: u16::try_from(build["port"].as_u64().unwrap()).unwrap(),
        build_key: text(&build["buildKey"]),
        commit: text(&build["commit"]),
        dirty: build["dirty"].as_bool().unwrap(),
        started_at: text(&build["startedAt"]),
        state: match build["state"].as_str().unwrap() {
            "starting" => ServeState::Starting,
            "ready" => ServeState::Ready,
            _ => ServeState::Failed,
        },
        failure: build["failure"].as_object().map(|failure| ServeFailure {
            exit_code: failure["exitCode"].as_i64(),
            output_tail: text(&failure["outputTail"]),
            after_ready: failure["afterReady"].as_bool().unwrap(),
        }),
    }
}

impl ServedBuilds for World {
    fn of_task(&self, task_id: &str) -> Option<ServedBuild> {
        let build = self.entry("served", task_id)?;
        Some(served_build(task_id, &build))
    }

    fn all(&self) -> Vec<ServedBuild> {
        let builds: serde_json::Map<String, Value> = self.part("served");
        let builds = builds
            .iter()
            .map(|(task_id, build)| served_build(task_id, build));
        builds
            .filter(|build| build.state != ServeState::Failed)
            .collect()
    }

    fn has_serve_command(&self, _: &str) -> bool {
        self.part("serves")
    }
}

impl NoteRelay for World {
    fn relay<'a>(
        &'a self,
        _: &'a str,
        task: &'a Task,
        notes: RelayedNotes,
    ) -> LocalBoxFuture<'a, Result<RelayOutcome, PartError>> {
        Box::pin(async move {
            let RelayedNotes {
                artifact_id,
                version,
                notes,
            } = notes;
            let relayed = json!({ "artifactId": artifact_id, "version": version, "notes": notes });
            self.note_wait(json!(["relay", task.id, relayed])).await;
            let answer: Value = self.part("relay");
            if let Some(refusal) = answer["refused"].as_str() {
                return Err(PartError::Refused(refusal.to_owned()));
            }
            if let Some(error) = answer["failed"].as_str() {
                return Err(plain_error(error));
            }
            Ok(if answer == json!("starting") {
                RelayOutcome::Starting
            } else {
                RelayOutcome::Sent
            })
        })
    }
}

impl DesignGuide for World {
    fn changes(&self) -> Vec<DesignGuideChange> {
        let changes = self.entry("guide", "changes").unwrap_or(json!([]));
        serde_json::from_value(changes).unwrap()
    }

    fn save(
        &self,
        summary: &str,
        edit: GuideEdit<'_>,
        task_id: Option<&str>,
    ) -> Result<bool, CommandError> {
        self.waits("a change of the guide");
        let changes = edit(&self.changes())?;
        self.note(json!(["guide", summary, changes, task_id]));
        let mut guide: serde_json::Map<String, Value> = self.part("guide");
        guide.insert("changes".to_owned(), json!(changes));
        let is_lost = guide.get("lost") == Some(&json!(true));
        self.set("guide", Value::Object(guide));
        Ok(!is_lost)
    }

    fn source_of<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, DesignGuideSource> {
        Box::pin(async move {
            self.note_wait(json!(["guide-source", session_id])).await;
            let source = self.entry("guide", "source").unwrap_or_default();
            match source.as_str() {
                Some("owner") => DesignGuideSource::Owner,
                Some("not_owner") => DesignGuideSource::NotOwner,
                Some("unreadable") => DesignGuideSource::Unreadable,
                _ => DesignGuideSource::NotTerminal,
            }
        })
    }
}
