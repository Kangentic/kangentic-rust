//! `fixtures/record/artifacts.ts`

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::{
    ArtifactPublishing, FlatBoard, PublishCalls, PublishCallsInput, PublishFile, PublishLimits,
};
use kangentic_agent_common::clock::Clock;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_app_traits::{Announcements, PartError, ProjectDatabases, Projects};
use kangentic_artifacts::actions::ArtifactRemoval;
use kangentic_artifacts::canvas::board_pick::{PickInput, ViewerPages};
use kangentic_artifacts::delivery::delivery_order::DeliveryOrder;
use kangentic_artifacts::delivery::{DesignSession, DrawingFolder};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::listeners::Listeners;
use kangentic_artifacts::originals::brought::{FileTransfer, OriginalInput};
use kangentic_artifacts::originals::link::{LinkOriginal, LinkRequest};
use kangentic_artifacts::outside::{TaskLocks, ViewWindows};
use kangentic_artifacts::page::live_link_guests::LiveLinkGuests;
use kangentic_artifacts::page::live_page::PageFrame;
use kangentic_artifacts::pictures::DrawnPicture;
use kangentic_artifacts::pictures::picture::RgbaPicture;
use kangentic_artifacts::pictures::picture_size::PictureCrop;
use kangentic_artifacts::publish::build::{PublishBuild, UnfinishedPage};
use kangentic_artifacts::publish::buttons::PublishButtonsShown;
use kangentic_artifacts::service::RefreshedIndex;
use kangentic_artifacts::store::{ArtifactFileInput, RetakenOriginal};
use kangentic_ipc_task_lifecycle::files::clipboard_image::{Clipboard, ClipboardEntry, Picture};
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_shared_types::{
    ArtifactImportProgress, ArtifactPublishing as PublishingNow, ArtifactSendResult, LocalArtifact,
    LocalArtifactPublishedForm, Number, Project, ViewerRect, ViewerVersionRef,
};
use kangentic_workflows::app::{Databases, Projects as KnownProjects};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::sendable::{app as fake, later, set_app};
use super::windows::{Desktop, page_event, typed};
use super::world::{FakeApp, World};
use crate::app::Failure;
use crate::local_artifacts::{
    ArtifactParts, ArtifactWindows, ArtifactWork, LocalArtifactMessages, PublishAsk, PublishFiles,
    SenderPages, StagedCopy, TaskArtifacts, TaskDesigner,
};

const GUESTS: [u32; 2] = [7, 8];

/// `new Error(message)`
fn failed(message: &str) -> PartError {
    Caught::named("Error", message).into()
}

/// What the app answers after a while.
async fn asked(name: &str, values: Value) -> Result<Value> {
    later(name, values)
        .await
        .map_err(|message| failed(&message))
}

/// What the app answers at once.
fn told(name: &str, values: Value) -> Result<Value> {
    fake()
        .ask(name, values)
        .map_err(|error| failed(&error.to_string()))
}

/// The files of an answer are their names.
fn original(answer: &Value) -> OriginalInput {
    let text = |name: &str| answer[name].as_str().map(str::to_owned);
    let files: Vec<String> = typed(answer["files"].clone());
    let files = files
        .iter()
        .map(|path| ArtifactFileInput::bytes(path, Vec::new()));
    OriginalInput {
        url: text("url"),
        readable: text("readable"),
        provisional: answer["provisional"] == true,
        ..OriginalInput::new(
            text("name").unwrap(),
            typed(answer["kind"].clone()),
            files.collect(),
        )
    }
}

fn names_of(files: &[ArtifactFileInput]) -> Vec<&str> {
    files.iter().map(|file| file.path.as_str()).collect()
}

/// A member that is not there is not written.
fn without_nulls(mut value: Value) -> Value {
    value
        .as_object_mut()
        .unwrap()
        .retain(|_, member| !member.is_null());
    value
}

struct Staged;

#[async_trait]
impl StagedCopy for Staged {
    async fn commit(self: Box<Self>) -> Result<LocalArtifact> {
        asked("commit", json!([])).await.map(typed)
    }

    async fn discard(self: Box<Self>) {
        asked("discard", json!([])).await.unwrap();
    }
}

struct TaskOf(String);

#[async_trait]
impl TaskArtifacts for TaskOf {
    async fn list(&self) -> Result<Vec<LocalArtifact>> {
        asked("list", json!([self.0])).await.map(typed)
    }

    async fn get(&self, artifact_id: &str) -> Result<Option<LocalArtifact>> {
        asked("get", json!([artifact_id, self.0])).await.map(typed)
    }

    async fn refresh_index(&self) -> Result<RefreshedIndex> {
        let answer = asked("refresh", json!([self.0])).await?;
        Ok(RefreshedIndex {
            artifacts: typed(answer["artifacts"].clone()),
            changed: answer["changed"] == true,
        })
    }

    async fn save_new(&self, name: &str, files: Vec<ArtifactFileInput>) -> Result<LocalArtifact> {
        let values = json!([self.0, name, names_of(&files)]);
        asked("save-version", values).await.map(typed)
    }

    async fn stage_original(&self, original: OriginalInput) -> Result<Box<dyn StagedCopy>> {
        assert!(!original.captured);
        let shown = json!({
            "name": original.name, "kind": original.kind, "url": original.url, "files": names_of(&original.files),
            "readable": original.readable, "provisional": original.provisional,
        });
        asked("stage", json!([self.0, without_nulls(shown)])).await?;
        Ok(Box::new(Staged))
    }

    async fn retake_original(
        &self,
        artifact_id: &str,
        original: &OriginalInput,
        name: &str,
    ) -> Result<RetakenOriginal> {
        let files = names_of(&original.files);
        let values = json!([artifact_id, self.0, files, name, original.provisional]);
        let answer = asked("retake", values).await?;
        Ok(RetakenOriginal {
            artifact: typed(answer["artifact"].clone()),
            retaken: answer["retaken"] == true,
            renamed: answer["renamed"] == true,
        })
    }

    async fn remove(
        &self,
        artifact_id: &str,
        removal: ArtifactRemoval,
        after: BoxFuture<'_, Result<()>>,
    ) -> Result<()> {
        let removal = match removal {
            ArtifactRemoval::Version(version) => json!({ "kind": "version", "version": version }),
            ArtifactRemoval::Before(version) => json!({ "kind": "before", "version": version }),
            ArtifactRemoval::Artifact => json!({ "kind": "artifact" }),
        };
        asked("remove", json!([artifact_id, removal])).await?;
        after.await
    }

    async fn viewer_url(&self, artifact_id: &str) -> Result<String> {
        let url: String = typed(asked("serve", json!([artifact_id])).await?);
        Ok(format!("{url}?"))
    }

    async fn still(
        &self,
        artifact: &LocalArtifact,
        version: Option<&ViewerVersionRef>,
    ) -> Result<Option<Arc<str>>> {
        let still = asked("still", json!([artifact.id, version])).await?;
        Ok(still.as_str().map(Arc::from))
    }

    async fn picture(
        &self,
        artifact: &LocalArtifact,
        version: &ViewerVersionRef,
        board: u32,
        crop: Option<PictureCrop>,
    ) -> Result<Option<DrawnPicture>> {
        let crop = crop.map(|crop| {
            let PictureCrop {
                x,
                y,
                width,
                height,
            } = crop;
            let [x, y, width, height] = [x, y, width, height].map(Number::new);
            ViewerRect {
                x,
                y,
                width,
                height,
            }
        });
        let size = asked("picture", json!([artifact.id, version, board, crop])).await?;
        let side = |name: &str| u32::try_from(size[name].as_u64().unwrap()).unwrap();
        Ok((!size.is_null()).then(|| DrawnPicture {
            image: Arc::new(RgbaPicture {
                width: side("width"),
                height: side("height"),
                rgba: Vec::new(),
            }),
            failed_frames: Vec::new(),
            frames: None,
        }))
    }

    async fn send(
        &self,
        design_session: DesignSession,
        drawing_folder: DrawingFolder,
        input: Value,
    ) -> Result<ArtifactSendResult> {
        let mut answer = asked("send", json!([input])).await?;
        answer["sessionId"] = json!(design_session().await?);
        let folder = drawing_folder()?;
        fake().bench.log(json!(["folder", folder]));
        Ok(typed(answer))
    }

    async fn publish(&self, ask: PublishAsk) -> Result<()> {
        let values = json!([self.0, ask.artifact_id, ask.version, ask.build.is_some()]);
        let answer = asked("publish", values).await?;
        let session = ask.design_session.await?;
        fake().bench.log(json!(["session", session]));
        if let Some(build) = ask.build {
            let unfinished = answer.get("unfinished").map(|page| UnfinishedPage {
                url: typed(page["url"].clone()),
                form: typed(page["form"].clone()),
                files: typed(page["files"].clone()),
            });
            build(typed(answer["artifact"].clone()), unfinished).await?;
        }
        Ok(())
    }

    async fn build_publish(&self, files: PublishFiles) -> Result<PublishBuild> {
        let unfinished = files
            .unfinished
            .map(|page| json!({ "url": page.url, "form": page.form, "files": page.files }));
        let values = json!([
            files.artifact.id,
            files.version,
            files.run_folder,
            unfinished
        ]);
        asked("build", values).await?;
        Ok(PublishBuild {
            form: LocalArtifactPublishedForm::Page,
            files: Vec::new(),
            previous_url: None,
            calls: PublishCalls {
                lines: Vec::new(),
                results_to_update: 0,
                results_to_create: 0,
            },
        })
    }
}

struct Publishing;

impl ArtifactPublishing for Publishing {
    fn tool(&self) -> &str {
        unreachable!()
    }

    fn limits(&self) -> PublishLimits {
        unreachable!()
    }

    fn has_canvas(&self) -> bool {
        false
    }

    fn canvas_files(&self, _: &str, _: &[FlatBoard]) -> Option<Vec<PublishFile>> {
        None
    }

    fn calls(&self, _: &PublishCallsInput) -> PublishCalls {
        unreachable!()
    }
}

/// The parts of the app that are asked from any thread. They find [`FakeApp`] by themselves.
#[derive(Default)]
struct Around {
    /// The large files that were asked for, in their order.
    transfers: Mutex<Vec<FileTransfer>>,
    closed: Mutex<Vec<u32>>,
}

#[async_trait]
impl ArtifactWork for Around {
    fn of_task(&self, project: &Project, task_id: &str) -> Result<Arc<dyn TaskArtifacts>> {
        told("store", json!([project.path]))?;
        Ok(Arc::new(TaskOf(task_id.to_owned())))
    }

    fn publishing(&self, project_id: &str, task_id: &str) -> Vec<PublishingNow> {
        fake().tell("publishing", json!([project_id, task_id]))
    }

    async fn png(&self, _: &DrawnPicture) -> Result<Vec<u8>> {
        let png: String = typed(asked("png", json!([])).await?);
        Ok(png.into_bytes())
    }

    async fn original_from_path(
        &self,
        file_name: &str,
        source_path: &str,
        transfer: FileTransfer,
    ) -> Result<OriginalInput> {
        self.transfers.lock().unwrap().push(transfer.clone());
        let answer = asked("read-path", json!([file_name, source_path])).await?;
        match transfer.stop.unwrap().reason() {
            Some(reason) if answer["stops"] == true => Err(reason),
            _ => Ok(original(&answer)),
        }
    }

    async fn original_from_file(
        &self,
        file_name: &str,
        data_base64: &str,
    ) -> Result<OriginalInput> {
        let answer = asked("read-file", json!([file_name, data_base64])).await?;
        Ok(original(&answer))
    }

    async fn original_from_link(&self, link: &LinkRequest) -> Result<LinkOriginal> {
        let values = json!([link.url.as_str(), link.kind, link.project_id, link.task_id]);
        let copy = asked("open-link", values).await?;
        Ok(if copy["outcome"] == "unopened" {
            LinkOriginal::Unopened
        } else {
            LinkOriginal::Opened(original(&copy["original"]))
        })
    }
}

#[async_trait]
impl TaskDesigner for Around {
    fn publishing(&self, project_id: &str) -> Result<Option<Arc<dyn ArtifactPublishing>>> {
        let can_publish = told("can-publish", json!([project_id]))? == true;
        Ok(can_publish.then(|| Arc::new(Publishing) as _))
    }

    async fn session_for(&self, project_id: &str, task_id: &str) -> Result<Option<String>> {
        let session = asked("design-session", json!([project_id, task_id])).await;
        session.map(typed)
    }

    fn warm(&self, project_id: &str, task_id: &str) -> Result<()> {
        told("warm", json!([project_id, task_id])).map(drop)
    }
}

impl Projects for Around {
    fn get(&self, project_id: &str) -> Result<Option<Project>> {
        KnownProjects::get(&*fake(), project_id).map_err(|error| failed(&error.to_string()))
    }

    fn has_any(&self) -> Result<bool> {
        unreachable!()
    }

    fn current(&self) -> Option<String> {
        unreachable!()
    }
}

impl ProjectDatabases for Around {
    fn with_existing(&self, _: &str, _: &mut dyn FnMut(&Connection)) -> Result<()> {
        unreachable!()
    }

    fn with_project(&self, project_id: &str, work: &mut dyn FnMut(&Connection)) -> Result<()> {
        work(&Databases::get(&*fake(), project_id).unwrap());
        Ok(())
    }
}

/// Says so when the lock is let go.
struct Held(String);

impl Drop for Held {
    fn drop(&mut self) {
        fake().bench.log(json!(["unlock", self.0]));
    }
}

impl TaskLocks for Around {
    fn lock(&self, task_id: &str) -> BoxFuture<'static, Box<dyn Send>> {
        let (locked, held) = (later("lock", json!([task_id])), task_id.to_owned());
        Box::pin(async move {
            locked.await.unwrap();
            Box::new(Held(held)) as _
        })
    }
}

impl SenderPages for Around {
    fn is_gone(&self, page_id: u32) -> bool {
        self.closed.lock().unwrap().contains(&page_id)
    }

    fn import_progress(&self, page_id: u32, progress: &ArtifactImportProgress) {
        let values = json!([page_id, "artifacts:importProgress", progress]);
        fake().tell("page-send", values)
    }
}

impl Clock for Around {
    fn now_ms(&self) -> i64 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of milliseconds"
        )]
        let now = fake().bench.timers.now_ms() as i64;
        now
    }
}

impl ViewWindows for Around {
    fn broadcast(&self, channel: &str, event: Value) {
        fake().tell("broadcast", json!([channel, event]))
    }

    fn is_on_screen(&self, _: u32) -> bool {
        unreachable!()
    }
}

impl Announcements for Around {
    fn send_to_renderer(&self, channel: &str, arguments: &[Value]) {
        assert!(arguments.is_empty());
        fake().tell("send", json!([channel]))
    }

    fn broadcast(&self, _: &str, _: &[Value]) {
        unreachable!()
    }

    fn board_changed(&self, _: BoardChanged) {
        unreachable!()
    }
}

/// A viewer that shows no board.
struct Viewer;

#[async_trait]
impl PageFrame for Viewer {
    fn id(&self) -> &str {
        "viewer"
    }

    fn url(&self) -> &str {
        "http://127.0.0.1/viewer"
    }

    async fn evaluate(&self, _: &str) -> Result<Value> {
        unreachable!()
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        Ok(Vec::new())
    }
}

impl ViewerPages for Around {
    fn shown_in(&self, window_id: u32, page_id: i64) -> Option<Arc<dyn PageFrame>> {
        let host: Option<u32> = fake().quiet("host-of", &page_id.to_string());
        (host == Some(window_id)).then(|| Arc::new(Viewer) as _)
    }
}

struct FakeClipboard(Rc<FakeApp>);

impl Clipboard for FakeClipboard {
    fn read(&self) -> LocalBoxFuture<'_, Result<Vec<Rc<dyn ClipboardEntry>>, Failure>> {
        unreachable!()
    }

    fn write_png(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<(), Failure>> {
        let written = self.0.later("clipboard", json!([png.len()]));
        Box::pin(async move { written.await.map(drop) })
    }

    fn decode(&self, _: &[u8]) -> Rc<dyn Picture> {
        unreachable!()
    }
}

struct App {
    fake: Rc<FakeApp>,
    around: Arc<Around>,
    messages: Rc<LocalArtifactMessages>,
    guests: Arc<LiveLinkGuests>,
    buttons: Arc<PublishButtonsShown>,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let desktop = Desktop::new(bench, world);
    let app = desktop.fake.clone();
    set_app(&app);
    let around = Arc::new(Around::default());
    let (guests, buttons) = (Arc::<LiveLinkGuests>::default(), Arc::default());
    let parts = ArtifactParts {
        work: around.clone(),
        designer: around.clone(),
        order: DeliveryOrder::default(),
        projects: around.clone(),
        databases: around.clone(),
        locks: around.clone(),
        pages: around.clone(),
        clock: around.clone(),
        platform: Platform::Windows,
        changed: Listeners::default(),
        announce: Arc::new(|project_id, task_id| {
            fake().tell("announce", json!([project_id, task_id]))
        }),
    };
    let windows = ArtifactWindows {
        views: around.clone(),
        viewers: around.clone(),
        guests: guests.clone(),
        buttons: Arc::clone(&buttons),
        clipboard: Rc::new(FakeClipboard(app.clone())),
        main_window: desktop,
        announcements: around.clone(),
        background: bench.clone(),
    };
    App {
        fake: app,
        around,
        messages: Rc::new(LocalArtifactMessages::new(parts, windows)),
        guests,
        buttons,
    }
}

fn answered<T: Serialize>(result: Result<T>) -> Result<Value, Failure> {
    Ok(json!(result?))
}

fn crop(rect: ViewerRect) -> PictureCrop {
    PictureCrop {
        x: rect.x.get(),
        y: rect.y.get(),
        width: rect.width.get(),
        height: rect.height.get(),
    }
}

/// Has the handler answer later. It gets the messages of the app.
macro_rules! later {
    ($app:ident, $messages:ident => $answer:expr) => {{
        let $messages = $app.messages.clone();
        Answer::later(async move { answered($answer.await) })
    }};
}

fn send(app: &App, values: &Values<'_>) -> Answer {
    let page: Value = values.get(0);
    let page = u32::try_from(page["id"].as_u64().unwrap()).unwrap();
    let messages = &app.messages;
    let channel = values.text(1);
    // Those that name no task.
    match channel.as_str() {
        "cancelImport" => {
            messages.cancel_import(&values.text(2), &values.text(3));
            return Answer::Nothing;
        }
        "liveLinkGuest" => {
            return match messages.live_link_guest(page, values.get(2)) {
                Ok(()) => Answer::Nothing,
                Err(error) => Answer::Now(Err(error.into())),
            };
        }
        "pickElement" => {
            let input = PickInput {
                page_id: values.get(2),
                frame_url: values.get(3),
                x: values.get(4),
                y: values.get(5),
                width: values.get(6),
                height: values.get(7),
            };
            return later!(app, messages => messages.pick_element(page, &input));
        }
        "showPublishButtons" => {
            messages.show_publish_buttons(page, values.get(2));
            return Answer::Nothing;
        }
        "openSettings" => {
            messages.open_settings();
            return Answer::Nothing;
        }
        _ => {}
    }
    let task = values.text(2);
    let text = |index: usize| values.text(index);
    match channel.as_str() {
        "list" => {
            let project = text(3);
            later!(app, messages => messages.list(&task, &project))
        }
        "urls" => {
            let (id, project) = (text(3), text(4));
            later!(app, messages => messages.urls(&task, &id, &project))
        }
        "still" => {
            let (id, project) = (text(3), text(4));
            let version: Option<ViewerVersionRef> = values.get(5);
            let messages = messages.clone();
            Answer::later(async move {
                let still = messages
                    .still(&task, &id, &project, version.as_ref())
                    .await?;
                Ok(json!(still.as_deref()))
            })
        }
        "copy-picture" => {
            let (id, project) = (text(3), text(4));
            let version: ViewerVersionRef = values.get(5);
            let (board, rect) = (values.get(6), values.get::<Option<ViewerRect>>(7).map(crop));
            later!(app, messages => messages.copy_picture(&task, &id, &project, &version, board, rect))
        }
        "newCanvas" => {
            let project = text(3);
            later!(app, messages => messages.new_canvas(&task, &project))
        }
        "deleteVersion" => {
            let (id, version, project) = (text(3), values.get(4), text(5));
            later!(app, messages => messages.delete_version(&task, &id, version, &project))
        }
        "deletePreviousVersions" => {
            let (id, version, project) = (text(3), values.get(4), text(5));
            later!(app, messages => messages.delete_previous_versions(&task, &id, version, &project))
        }
        "delete" => {
            let (id, project) = (text(3), text(4));
            later!(app, messages => messages.delete(&task, &id, &project))
        }
        "send" => {
            let (input, project) = (values.get(3), text(4));
            later!(app, messages => messages.send(&task, input, &project))
        }
        "publish" => {
            let (id, version, project) = (text(3), values.get(4), text(5));
            later!(app, messages => messages.publish(&task, &id, version, &project))
        }
        "publishing" => Answer::Now(answered(messages.publishing(&task, &text(3)))),
        "warmAgent" => match messages.warm_agent(&task, &text(3)) {
            Ok(()) => Answer::Nothing,
            Err(error) => Answer::Now(Err(error.into())),
        },
        "importFile" => {
            let mut input: Value = values.get(3);
            input
                .as_object_mut()
                .unwrap()
                .retain(|_, member| !member.is_null());
            let (input, project) = (typed(input), text(4));
            later!(app, messages => messages.import_file(page, &task, &input, &project))
        }
        "snapshotOriginal" => {
            let (url, project) = (text(3), text(4));
            later!(app, messages => messages.snapshot_original(&task, &url, &project))
        }
        "retakeOriginal" => {
            let (id, project) = (text(3), text(4));
            later!(app, messages => messages.retake_original(&task, &id, &project))
        }
        other => panic!("nothing listens to {other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let transfer = || app.around.transfers.lock().unwrap()[values.get::<usize>(0)].clone();
    match method {
        "send" => return send(app, values),
        "leave" => {
            let event = page_event(&values.text(1), &values.get(2));
            app.messages.page_event(values.get(0), event);
        }
        "closes" => app.around.closed.lock().unwrap().push(values.get(0)),
        "execute" => app.fake.execute("p", &values.text(0)),
        "sent" => {
            if let Some(tell) = transfer().on_progress {
                tell(values.get(1), values.get(2));
            }
        }
        "watched" => return Answer::Now(Ok(json!(transfer().on_progress.is_some()))),
        "live-guests" => {
            let live = GUESTS
                .into_iter()
                .filter(|guest| app.guests.contains(*guest));
            return Answer::Now(Ok(live.collect()));
        }
        "showing" => return Answer::Now(Ok(json!(app.buttons.windows_showing(&values.text(0))))),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn lists_and_draws_the_artifacts_of_a_task() {
    replay("artifact-view", app, call);
}

#[test]
fn makes_and_deletes_artifacts() {
    replay("artifact-changes", app, call);
}

#[test]
fn hands_work_to_the_design_agent() {
    replay("artifact-designer", app, call);
}

#[test]
fn brings_files_in() {
    replay("artifact-imports", app, call);
}

#[test]
fn copies_links() {
    replay("artifact-links", app, call);
}

#[test]
fn answers_the_windows_that_show_artifacts() {
    replay("artifact-windows", app, call);
}
