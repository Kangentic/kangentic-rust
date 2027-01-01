//! Messages of the system's parts that the recordings do not send through `register_all`: the clipboard, the dialogs,
//! git and dictation.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_git_core::process::git_detector::GitInfo;
use kangentic_git_worktrees::WorktreeError;
use kangentic_ipc_session_handlers::system::clipboard::{ClipboardMessages, ClipboardText};
use kangentic_ipc_session_handlers::system::dialogs::{DialogMessages, OpenDialog, OpenDialogs};
use kangentic_ipc_session_handlers::system::git::{GitMessages, ProjectGit};
use kangentic_ipc_session_handlers::system::notifications::{
    DesktopNotice, DesktopNotices, EventSounds, NoticeEvent, NotificationMessages,
};
use kangentic_ipc_session_handlers::system::windows::{
    AppWindow as WindowOfApp, PagePicture, Pages, WindowMessages,
};
use kangentic_ipc_session_handlers::transcription::{
    DictatedInput, DictationText, MicrophoneAccess, Transcriber, TranscriptionMessages,
    TranscriptionParts,
};
use kangentic_ipc_task_lifecycle::files::clipboard_image::{
    Clipboard, ClipboardEntry, PastedImages, Picture,
};
use kangentic_pop_out::MessageTarget;
use kangentic_shared_types::{
    AppConfig, Bytes, CustomSoundPick, DictationConfig, DictationInfo, DictationStartOptions,
    DictationStartResult, GitBranchChoice, GitResolveRefResult, NotificationEventKey, OrUnknown,
    WindowCaptureRegionRect, ipc,
};
use kangentic_transcription::owners::{DictationSessions, DictationWindow};
use kangentic_transcription::service::ServiceEvent;
use kangentic_workflows::agent::agent_app::Settings;
use serde_json::{Value, json};

use super::{app, told};
use crate::app::Failure;
use crate::register_all::messages;
use crate::tests::bench::Bench;

struct Png;

impl Picture for Png {
    fn is_empty(&self) -> bool {
        false
    }

    fn size(&self) -> (f64, f64) {
        (1.0, 1.0)
    }

    fn resized(&self, _width: f64, _height: f64) -> Rc<dyn Picture> {
        Rc::new(Png)
    }

    fn to_png(&self) -> Vec<u8> {
        b"PNG".to_vec()
    }
}

/// A clipboard with nothing on it, which takes any bytes for a picture.
struct Board(Rc<Bench>);

impl Clipboard for Board {
    fn read(&self) -> LocalBoxFuture<'_, Result<Vec<Rc<dyn ClipboardEntry>>, Failure>> {
        self.0.log(json!(["read"]));
        Box::pin(async { Ok(Vec::new()) })
    }

    fn write_png(&self, _png: Vec<u8>) -> LocalBoxFuture<'_, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn decode(&self, bytes: &[u8]) -> Rc<dyn Picture> {
        self.0.log(json!(["decode", bytes]));
        Rc::new(Png)
    }
}

impl ClipboardText for Board {
    fn write_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.0.log(json!(["copy", text]));
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn a_pasted_picture_is_saved_and_shown_again() {
    let bench = Bench::new();
    let temp = tempfile::tempdir().unwrap();
    let platform = if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    };
    let pasted = PastedImages::new(
        Arc::new(SystemFiles),
        platform,
        temp.path().to_str().unwrap(),
    );
    let part = Rc::new(ClipboardMessages {
        clipboard: Rc::new(Board(bench.clone())),
        text: Rc::new(Board(bench.clone())),
        pasted: Rc::new(pasted),
        timers: bench.timers.clone(),
    });
    let ask = async |name: &str, params: Value| {
        told(|to| messages::clipboard(to, &part), name, params).await
    };

    let empty = ask("clipboard:readImage", json!({})).await;
    assert_eq!(empty, Ok(Value::Null));
    let params = json!({ "pngBytes": Bytes(vec![1, 2, 3]) });
    let saved = ask("clipboard:saveImage", params).await.unwrap();
    let params = json!({ "filePath": saved });
    let shown = ask("clipboard:readSavedImage", params).await;
    assert_eq!(shown, Ok(json!("data:image/png;base64,UE5H")));
    let copied = ask("clipboard:writeText", json!({ "text": "a path" })).await;
    assert_eq!(copied, Ok(Value::Null));

    let asked = [
        json!(["read"]),
        json!(["decode", [1, 2, 3]]),
        json!(["copy", "a path"]),
    ];
    assert_eq!(bench.events(), asked);
}

/// Chooses the same place in every dialog.
struct Dialogs(Rc<Bench>);

impl OpenDialogs for Dialogs {
    fn show(&self, dialog: OpenDialog) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>> {
        let choice = format!("{:?}", dialog.choice);
        self.0
            .log(json!([choice, dialog.title, dialog.default_path]));
        Box::pin(async { Ok(vec!["/chosen/place".to_owned()]) })
    }
}

#[tokio::test]
async fn each_dialog_asks_for_its_own_kind_of_thing() {
    let bench = Bench::new();
    let part = Rc::new(DialogMessages {
        dialogs: Rc::new(Dialogs(bench.clone())),
        files: Arc::new(SystemFiles),
        platform: Platform::Linux,
        home: "/home/dev".to_owned(),
        last_parent: Rc::new(RefCell::new(None)),
    });
    let rows = [
        ("dialog:selectFolder", "Pick a folder", "NewOrOldFolder"),
        ("dialog:selectFile", "Pick a file", "File"),
    ];
    for (name, title, choice) in rows {
        let params = json!({ "options": { "title": title } });
        let chosen = told(|to| messages::dialogs(to, &part), name, params).await;
        assert_eq!(chosen, Ok(json!("/chosen/place")), "{name}");
        let asked = json!([choice, title, "/home/dev"]);
        assert_eq!(bench.events(), [asked], "{name}");
    }
}

struct Git(Rc<Bench>);

impl ProjectGit for Git {
    fn forget_found(&self) {
        self.0.log(json!(["forget"]));
    }

    fn detect(&self) -> LocalBoxFuture<'static, GitInfo> {
        self.0.log(json!(["detect"]));
        Box::pin(async {
            GitInfo {
                found: true,
                path: Some("/usr/bin/git".to_owned()),
                version: Some("2.50.0".to_owned()),
                meets_minimum: true,
            }
        })
    }

    fn is_project_repo(&self, _project_path: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!("not asked")
    }

    fn is_repo(&self, _project_path: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!("not asked")
    }

    fn is_on_host(&self, _project_path: &str) -> bool {
        unreachable!("not asked")
    }

    fn branches(
        &self,
        _project_path: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<GitBranchChoice>, WorktreeError>> {
        unreachable!("not asked")
    }

    fn resolve_ref(
        &self,
        _project_path: &str,
        _reference: &str,
    ) -> LocalBoxFuture<'static, GitResolveRefResult> {
        unreachable!("not asked")
    }

    fn resolve_ref_and_fetch_tag(
        &self,
        _project_path: &str,
        _reference: &str,
    ) -> LocalBoxFuture<'static, Result<GitResolveRefResult, WorktreeError>> {
        unreachable!("not asked")
    }
}

#[tokio::test]
async fn git_is_looked_for_again_only_when_asked_to() {
    let bench = Bench::new();
    let fake = app(&bench);
    let part = Rc::new(GitMessages {
        repos: fake.repos(),
        git: Rc::new(Git(bench.clone())),
        reports: fake.clone(),
    });
    let rows = [
        (json!(true), vec![json!(["forget"]), json!(["detect"])]),
        (Value::Null, vec![json!(["detect"])]),
    ];
    for (force, asked) in rows {
        let params = json!({ "forceRefresh": force });
        let register = |to: &mut crate::tests::ask::One| messages::project_git(to, &part);
        let found = told(register, "git:detect", params).await.unwrap();
        assert_eq!(found["path"], "/usr/bin/git");
        assert_eq!(bench.events(), asked);
    }

    // A base of nothing but spaces is refused without asking git.
    let params = json!({ "ref": "  ", "projectId": null, "options": null });
    let register = |to: &mut crate::tests::ask::One| messages::project_git(to, &part);
    let resolved = told(register, ipc::GIT_RESOLVE_REF, params).await.unwrap();
    assert_eq!(resolved["reason"], "empty");
}

type Heard = Arc<Mutex<Vec<Value>>>;

fn note(heard: &Heard, asked: Value) {
    heard.lock().unwrap().push(asked);
}

struct Engine(Heard);

impl DictationSessions for Engine {
    fn is_active(&self, _dictation_session_id: &str) -> bool {
        false
    }

    fn cancel(&self, dictation_session_id: &str) {
        note(&self.0, json!(["cancel", dictation_session_id]));
    }
}

impl Transcriber for Engine {
    fn listen(&self, _listener: Box<dyn Fn(ServiceEvent) + Send + Sync>) {}

    fn start(
        &self,
        _options: DictationStartOptions,
    ) -> LocalBoxFuture<'_, Result<DictationStartResult, Failure>> {
        unreachable!("not asked")
    }

    fn finalize<'a>(
        &'a self,
        _dictation_session_id: &'a str,
        _expected_frames: Option<u64>,
    ) -> LocalBoxFuture<'a, Result<String, Failure>> {
        unreachable!("not asked")
    }

    fn info<'a>(&'a self, _config: &'a DictationConfig) -> LocalBoxFuture<'a, DictationInfo> {
        unreachable!("not asked")
    }

    fn download_model<'a>(
        &'a self,
        config: &'a DictationConfig,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        note(&self.0, json!(["download", config]));
        Box::pin(async { Err("no model".into()) })
    }

    fn prewarm(&self, config: Option<DictationConfig>) -> LocalBoxFuture<'static, ()> {
        note(&self.0, json!(["prewarm", config]));
        let heard = self.0.clone();
        Box::pin(async move { note(&heard, json!(["warmed"])) })
    }

    fn ingest(&self, dictation_session_id: &str, pcm: Vec<i16>) {
        note(&self.0, json!(["ingest", dictation_session_id, pcm]));
    }
}

/// Nothing is typed by the messages of this test.
struct NoInput;

impl DictatedInput for NoInput {
    fn write(&self, _session_id: &str, _data: &str) {
        unreachable!("not asked")
    }

    fn prompt_end_keys(&self, _session_id: &str) -> String {
        unreachable!("not asked")
    }
}

impl MicrophoneAccess for NoInput {
    fn status(&self) -> String {
        unreachable!("not asked")
    }

    fn ask(&self) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        unreachable!("not asked")
    }
}

#[derive(Clone, PartialEq)]
struct Page(u32);

impl DictationWindow for Page {
    type Message = DictationText;

    fn is_gone(&self) -> bool {
        false
    }

    fn send(&self, _message: DictationText) {}

    fn on_left(&self, _left: Box<dyn Fn() + Send + Sync>) {}
}

#[tokio::test]
async fn dictation_reaches_the_engine_with_what_the_page_sent() {
    let bench = Bench::new();
    let heard = Heard::default();
    let part = Rc::new(TranscriptionMessages::<Page>::new(TranscriptionParts {
        service: Arc::new(Engine(heard.clone())),
        input: Rc::new(NoInput),
        terminal: app(&bench),
        microphone: Rc::new(NoInput),
        model_progress: Arc::new(|_| {}),
        background: bench.clone(),
        platform: Platform::Linux,
    }));
    let german = json!({ "language": "de" });
    // Two samples of 16 bits, the low byte first: 1 and -1.
    let pcm = Bytes(vec![1, 0, 255, 255]);
    type Row<'a> = (&'a str, Value, Result<Value, String>, Vec<Value>);
    let rows: [Row<'_>; 4] = [
        (
            "transcribe:cancel",
            json!({ "dictationSessionId": "d-1" }),
            Ok(Value::Null),
            vec![json!(["cancel", "d-1"])],
        ),
        (
            "transcribe:downloadModel",
            json!({ "config": german }),
            Err("no model".to_owned()),
            vec![json!(["download", german])],
        ),
        (
            "transcribe:prewarm",
            json!({ "config": german }),
            Ok(Value::Null),
            vec![json!(["prewarm", german]), json!(["warmed"])],
        ),
        (
            "transcribe:audioChunk",
            json!({ "chunk": { "dictationSessionId": "d-2", "seq": 1, "pcm": pcm } }),
            Ok(Value::Null),
            vec![json!(["ingest", "d-2", [1, -1]])],
        ),
    ];
    for (name, params, answers, asked) in rows {
        let register = |to: &mut crate::tests::ask::One| {
            messages::transcription(to, &part, |page| Page(page.id));
        };
        assert_eq!(told(register, name, params).await, answers, "{name}");
        // What was left to run on its own.
        bench.settle();
        assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), asked, "{name}");
    }
}

/// The app's own settings, with nothing changed.
struct Defaults;

impl Settings for Defaults {
    fn effective(&self, _project_path: &str) -> Rc<AppConfig> {
        unreachable!("a notice has no project of its own settings")
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(AppConfig::default())
    }

    fn default_base_branch(&self, _project_path: &str) -> String {
        unreachable!("not asked")
    }
}

struct Quiet;

impl MessageTarget for Quiet {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn send(&self, _channel: &str, _values: &[Value]) {}
}

impl WindowOfApp for Quiet {
    fn minimize(&self) {}
    fn maximize(&self) {}
    fn unmaximize(&self) {}
    fn restore(&self) {}
    fn show(&self) {}
    fn focus(&self) {}
    fn close(&self) {}
    fn flash(&self, _flashes: bool) {}
    fn is_maximized(&self) -> bool {
        false
    }
    fn is_minimized(&self) -> bool {
        false
    }
    fn is_focused(&self) -> bool {
        false
    }
    fn once_focused(&self, _then: Box<dyn FnOnce()>) {}
}

struct Shown(Rc<Bench>);

impl DesktopNotices for Shown {
    fn is_supported(&self) -> bool {
        true
    }

    fn show(&self, notice: DesktopNotice, _heard: Rc<dyn Fn(NoticeEvent)>) {
        self.0.log(json!([
            "notice",
            notice.title,
            notice.body,
            notice.group_id
        ]));
    }
}

struct Sounds(Rc<Bench>);

impl EventSounds for Sounds {
    fn pick(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<CustomSoundPick, Failure>> {
        self.0.log(json!(["pick", event]));
        Box::pin(async { Ok(CustomSoundPick::Cancelled) })
    }

    fn read(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, Failure>> {
        self.0.log(json!(["read", event]));
        Box::pin(async { Ok(None) })
    }
}

#[tokio::test]
async fn a_notice_and_its_sound_are_asked_for_the_event_that_the_page_named() {
    let bench = Bench::new();
    let part = Rc::new(NotificationMessages {
        settings: Rc::new(Defaults),
        window: Rc::new(Quiet),
        notices: Rc::new(Shown(bench.clone())),
        sounds: Rc::new(Sounds(bench.clone())),
    });
    let ask = async |name: &str, params: Value| {
        told(|to| messages::notifications(to, &part), name, params).await
    };

    let input = json!({ "title": "Done", "body": "A task", "projectId": "p", "taskId": "t" });
    ask(ipc::NOTIFICATION_SHOW, json!({ "input": input }))
        .await
        .unwrap();
    assert_eq!(bench.events(), [json!(["notice", "Done", "A task", "p"])]);

    let params = json!({ "eventKey": "onAgentCrash" });
    ask(ipc::NOTIFICATION_PICK_SOUND, params).await.unwrap();
    assert_eq!(bench.events(), [json!(["pick", "onAgentCrash"])]);

    let params = json!({ "eventKey": "onAgentIdle" });
    let read = ask(ipc::NOTIFICATION_READ_SOUND, params).await.unwrap();
    assert_eq!(read, Value::Null);
    assert_eq!(bench.events(), [json!(["read", "onAgentIdle"])]);
}

/// A window that writes down what it is told.
struct Frame {
    bench: Rc<Bench>,
    is_maximized: std::cell::Cell<bool>,
}

impl MessageTarget for Frame {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn send(&self, _channel: &str, _values: &[Value]) {}
}

impl WindowOfApp for Frame {
    fn minimize(&self) {
        self.bench.log(json!(["minimize"]));
    }
    fn maximize(&self) {
        self.bench.log(json!(["maximize"]));
        self.is_maximized.set(true);
    }
    fn unmaximize(&self) {
        self.bench.log(json!(["unmaximize"]));
        self.is_maximized.set(false);
    }
    fn restore(&self) {}
    fn show(&self) {}
    fn focus(&self) {}
    fn close(&self) {
        self.bench.log(json!(["close"]));
    }
    fn flash(&self, flashes: bool) {
        self.bench.log(json!(["flash", flashes]));
    }
    fn is_maximized(&self) -> bool {
        self.is_maximized.get()
    }
    fn is_minimized(&self) -> bool {
        false
    }
    fn is_focused(&self) -> bool {
        true
    }
    fn once_focused(&self, _then: Box<dyn FnOnce()>) {}
}

struct Jpeg;

impl PagePicture for Jpeg {
    fn is_empty(&self) -> bool {
        false
    }

    fn to_jpeg(&self, quality: u8) -> Vec<u8> {
        vec![quality]
    }
}

/// The page that asks has a window of its own, so the main one is never wanted. It is drawn twice as large.
struct OnePage(Rc<Frame>);

impl Pages for OnePage {
    fn main_window(&self) -> Rc<dyn WindowOfApp> {
        unreachable!("the page has a window")
    }

    fn window_of(&self, page_id: u32) -> Option<Rc<dyn WindowOfApp>> {
        (page_id == super::PAGE).then(|| Rc::clone(&self.0) as Rc<dyn WindowOfApp>)
    }

    fn zoom(&self, _page_id: u32) -> f64 {
        2.0
    }

    fn capture(
        &self,
        page_id: u32,
        place: WindowCaptureRegionRect,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PagePicture>, Failure>> {
        self.0.bench.log(json!(["capture", page_id, place]));
        Box::pin(async { Ok(Rc::new(Jpeg) as Rc<dyn PagePicture>) })
    }
}

#[tokio::test]
async fn each_message_about_a_window_reaches_the_window_of_the_page_that_sent_it() {
    let bench = Bench::new();
    let frame = Rc::new(Frame {
        bench: bench.clone(),
        is_maximized: std::cell::Cell::new(false),
    });
    let part = Rc::new(WindowMessages {
        pages: Rc::new(OnePage(frame)),
    });
    let ask = async |name: &str, params: Value| {
        told(|to| messages::windows(to, &part), name, params).await
    };

    for name in [
        ipc::WINDOW_MINIMIZE,
        ipc::WINDOW_MAXIMIZE,
        ipc::WINDOW_MAXIMIZE,
        ipc::WINDOW_CLOSE,
    ] {
        ask(name, json!({})).await.unwrap();
    }
    ask(ipc::WINDOW_FLASH_FRAME, json!({ "flash": true }))
        .await
        .unwrap();
    let focused = ask(ipc::WINDOW_IS_FOCUSED, json!({})).await;
    assert_eq!(focused, Ok(json!(true)));
    let done = [
        json!(["minimize"]),
        json!(["maximize"]),
        json!(["unmaximize"]),
        json!(["close"]),
        json!(["flash", true]),
    ];
    assert_eq!(bench.events(), done);

    let rect = json!({ "x": 1, "y": 2, "width": 3, "height": 4 });
    let picture = ask(ipc::WINDOW_CAPTURE_REGION, json!({ "rect": rect })).await;
    assert_eq!(picture, Ok(json!("data:image/jpeg;base64,Wg==")));
    let place = json!({ "x": 2, "y": 4, "width": 6, "height": 8 });
    let captured = json!(["capture", super::PAGE, place]);
    assert_eq!(bench.events(), [captured]);
}
