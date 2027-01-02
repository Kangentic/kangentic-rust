//! `fixtures/record/browser.ts`

pub(super) mod payload;

use std::error::Error;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::thread;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_automations::app::PasteErrors;
use kangentic_automations::turn_end::turn_app::{PasteOptions, TerminalPaste};
use kangentic_browser_sessions::lanes::lane_handoff::HandoffHost;
use kangentic_browser_sessions::pane::pane_opener::{BrowserOverrides, OpenerHost, ServedBuild};
use kangentic_browser_sessions::registry::guest_stores::{
    GuestId, ViewportMechanism, ViewportOverride, ViewportSize,
};
use kangentic_browser_sessions::registry::{
    BrowserSurfaceKind, PaneUnregisterReason, RegisterSurface,
};
use kangentic_config::config::Values as FileValues;
use kangentic_db_repositories::AttachmentFiles;
use kangentic_ipc_task_lifecycle::messages::paste_error_message::{
    PasteFailure, translate_paste_submit_error,
};
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_shared_types::{
    BrowserOffscreenSurface, BrowserPaneVisibility, CommandTerminalBrowserState, Number,
    TaskDetailHost, ipc,
};
use kangentic_task_detail::{DetailOwnerRegistry, OwnedDetail};
use serde_json::{Value, json};

use super::ask::{One, ask, named};
use super::bench::{Answer, Bench, Values, replay};
use super::board::{quiet_when_nothing, said, soon};
use super::disk::Disk;
use super::world::{FakeApp, World};
use crate::app::Failure;
use crate::browser::hosts::Host;
use crate::browser::parts::browser_of;
use crate::browser::{
    BrowserMessages, BrowserParts, BrowserSettings, BrowserStores, BrowserSurfaces, CaptureFiles,
    PaneSessions, ServedBuilds,
};
use crate::main_thread::MainThread;
use crate::register_all::messages;
use crate::tasks::task_detail_ownership::{DetailPages, TaskDetails};

/// The page of the app that asks.
const PAGE: SenderPage = SenderPage {
    id: 1,
    is_destroyed: false,
};

impl PaneSessions for FakeApp {
    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.quiet("agent-starting", session_id).unwrap_or_default()
    }

    fn command_folder(&self, session_id: &str) -> Option<String> {
        self.quiet("command-folder", session_id)
    }

    fn project_of(&self, session_id: &str) -> Option<String> {
        self.quiet("project-of", session_id)
    }

    fn has_live_session_for_task(&self, task_id: &str) -> bool {
        let is_live: Option<bool> = self.tell("live-for-task", json!([task_id]));
        is_live.unwrap_or_default()
    }
}

impl BrowserSettings for FakeApp {
    fn of_project(&self, project_path: &str) -> Option<BrowserOverrides> {
        let overrides: FileValues = self.quiet("overrides", project_path)?;
        browser_of(&overrides)
    }
}

impl ServedBuilds for FakeApp {
    fn of_task(&self, task_id: &str) -> Option<ServedBuild> {
        let build: Value = self.quiet("served", task_id)?;
        let url = build["url"].as_str().unwrap().to_owned();
        match build["state"].as_str().unwrap() {
            "ready" => Some(ServedBuild::Ready { url }),
            "starting" => Some(ServedBuild::Starting),
            _ => None,
        }
    }
}

const fn reason_of(reason: PaneUnregisterReason) -> &'static str {
    match reason {
        PaneUnregisterReason::RendererUnmount => "renderer-unmount",
        PaneUnregisterReason::UserClosed => "user-closed",
        _ => "another",
    }
}

fn size(value: &Value) -> ViewportSize {
    let side = |name: &str| value[name].as_f64().unwrap();
    ViewportSize {
        width: side("width"),
        height: side("height"),
    }
}

impl BrowserSurfaces for FakeApp {
    fn is_live(&self, guest: GuestId) -> bool {
        self.quiet::<String>("guest", &guest.to_string()).is_none()
    }

    fn register(&self, surface: RegisterSurface) -> String {
        assert!(surface.handle.is_none() && surface.kind.is_none());
        let mut asked = json!({
            "ownerSessionId": surface.owner_session_id, "taskId": surface.task_id, "projectId": surface.project_id,
            "webContentsId": surface.guest, "url": surface.url,
        });
        if let Some(visibility) = surface.visibility {
            asked["visibility"] = json!(visibility);
        }
        self.tell::<Value>("register", json!([asked]));
        "pane_00000001".to_owned()
    }

    fn unregister(&self, guest: GuestId, reason: PaneUnregisterReason) {
        self.tell("unregister", json!([guest, reason_of(reason)]))
    }

    fn owner_of(&self, guest: GuestId) -> Option<(Option<String>, String)> {
        let owner = self.quiet("owner", &guest.to_string())?;
        Some((Some("p".to_owned()), owner))
    }

    fn forget_agent_control(&self, project_id: Option<&str>, owner: &str) {
        let forgotten = format!("{} {owner}", project_id.unwrap_or("none"));
        self.now_answers("forgotten", json!(forgotten));
    }

    fn clear_reason(&self, owner: &str) {
        self.tell("clear-reason", json!([owner]))
    }

    fn set_visibility(&self, guest: GuestId, visibility: BrowserPaneVisibility) {
        self.tell("visibility", json!([guest, visibility]))
    }

    fn set_widget_size(&self, guest: GuestId, width: f64, height: f64) {
        self.tell("widget-size", json!([guest, width, height]))
    }

    fn viewport_override(&self, guest: GuestId) -> Option<ViewportOverride> {
        let value: Value = self.quiet("override", &guest.to_string())?;
        Some(ViewportOverride {
            session_id: value["sessionId"].as_str().map(str::to_owned),
            mechanism: match value["mechanism"].as_str().unwrap() {
                "device-emulation" => ViewportMechanism::DeviceEmulation,
                "window-resize" => ViewportMechanism::WindowResize,
                _ => ViewportMechanism::LaneResize,
            },
            requested: size(&value["requested"]),
            measured: size(&value["measured"]),
            device_scale_factor: value["deviceScaleFactor"].as_f64().unwrap(),
            zoom_before: value["zoomBefore"].as_f64().unwrap(),
            applied_at: value["appliedAt"].as_str().unwrap().to_owned(),
        })
    }

    fn release_viewport(&self, guest: GuestId) -> Option<LocalBoxFuture<'static, ()>> {
        if !self.is_live(guest) {
            return None;
        }
        let released = self.later("release-viewport", json!([guest]));
        Some(Box::pin(async move { drop(released.await.unwrap()) }))
    }

    fn note_input_armed(&self, guest: GuestId) {
        self.tell("armed", json!([guest]))
    }

    fn offscreen(&self) -> Vec<BrowserOffscreenSurface> {
        self.quiet("offscreen", "").unwrap_or_default()
    }

    fn stopped(&self) -> Vec<(String, Option<String>)> {
        let pages: Vec<Value> = self.quiet("pages", "").unwrap_or_default();
        let owner = |page: &Value| page["taskId"].as_str().unwrap().to_owned();
        let reason = |page: &Value| self.quiet("crash", &page["webContentsId"].to_string());
        pages
            .iter()
            .map(|page| (owner(page), reason(page)))
            .collect()
    }

    fn of_owner(&self, owner: &str, project_id: &str) -> Vec<(String, BrowserSurfaceKind)> {
        let pages: Option<Vec<Value>> = self.tell("pages-of", json!([owner, project_id]));
        let pages = pages.unwrap_or_default().into_iter();
        let surfaces = pages.map(|page| {
            let kind = match page["kind"].as_str().unwrap() {
                "lane" => BrowserSurfaceKind::Lane,
                _ => BrowserSurfaceKind::Pane,
            };
            (page["sessionId"].as_str().unwrap().to_owned(), kind)
        });
        surfaces.collect()
    }

    fn destroy_lane(&self, handle: &str) -> bool {
        let is_destroyed: Option<bool> = self.tell("destroy-lane", json!([handle]));
        is_destroyed.unwrap_or_default()
    }

    fn offscreen_url(&self, owner: &str, project_id: &str) -> Option<String> {
        self.tell("offscreen-url", json!([owner, project_id]))
    }

    fn relay_link(&self, project_id: &str, owner: &str, url: &str) -> bool {
        let is_relayed: Option<bool> = self.tell("relay", json!([project_id, owner, url]));
        is_relayed.unwrap_or_default()
    }

    fn forget_design_browser(&self, task_id: &str) {
        self.tell("forget-design", json!([task_id]))
    }
}

impl BrowserStores for FakeApp {
    fn url(&self, project_path: &str, owner: &str) -> Option<String> {
        self.tell("url", json!([project_path, owner]))
    }

    fn set_url(&self, project_path: &str, owner: &str, url: &str) {
        self.tell("set-url", json!([project_path, owner, url]))
    }

    fn clear_url(&self, project_path: &str, owner: &str) {
        self.tell("clear-url", json!([project_path, owner]))
    }

    fn terminal_state(
        &self,
        project_path: &str,
        slot: &str,
    ) -> Option<CommandTerminalBrowserState> {
        self.tell("terminal-state", json!([project_path, slot]))
    }

    fn set_terminal_state(
        &self,
        project_path: &str,
        slot: &str,
        state: &CommandTerminalBrowserState,
    ) {
        self.tell("set-terminal-state", json!([project_path, slot, state]))
    }

    fn load_draft(
        &self,
        project_path: &str,
        owner: &str,
    ) -> LocalBoxFuture<'static, Result<Option<Value>, Failure>> {
        let loaded = self.later("load-draft", json!([project_path, owner]));
        Box::pin(async move { Ok(Some(loaded.await?).filter(|draft| !draft.is_null())) })
    }

    fn save_draft(
        &self,
        project_path: &str,
        owner: &str,
        draft: &Value,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let saved = self.later("save-draft", json!([project_path, owner, draft]));
        Box::pin(async move { saved.await.map(drop) })
    }

    fn save_capture(
        &self,
        project_path: &str,
        owner: &str,
        png_base64: &str,
    ) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let saved = self.later("save-capture", json!([project_path, owner, png_base64]));
        // One recording answers nothing, which an id never is.
        Box::pin(async move { Ok(serde_json::from_value(saved.await?)?) })
    }

    fn discard_draft(
        &self,
        project_path: &str,
        owner: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let discarded = self.later("discard-draft", json!([project_path, owner]));
        Box::pin(async move { discarded.await.map(drop) })
    }

    fn partitions(&self, project_id: Option<&str>) -> Vec<String> {
        let partitions: Option<_> = self.tell("partitions", json!([project_id]));
        partitions.unwrap_or_default()
    }

    fn empty_partition(&self, partition: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let emptied = self.later("empty", json!([partition]));
        Box::pin(async move { emptied.await.map(drop) })
    }

    fn sync_jar(
        &self,
        _page: SenderPage,
        partition: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, ()> {
        let synced = self.later("sync-jar", json!([partition, project_id]));
        Box::pin(async move { drop(synced.await.unwrap()) })
    }
}

/// What `PasteSubmitError` says.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
struct RefusedPaste {
    failure: PasteFailure,
    message: String,
    held_reason: Option<String>,
}

impl TerminalPaste for FakeApp {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        assert!(options.signal.is_none() && options.clearance_timeout_ms.is_none());
        assert!(
            !options.automated && !options.without_second_enter && options.on_entered.is_none()
        );
        let origin = if options.is_from_person {
            "person"
        } else {
            "kangentic"
        };
        let asked =
            json!({ "bracketed": options.bracketed, "source": options.source, "origin": origin });
        let pasted = self.later(
            "paste",
            json!([session_id, content, asked, options.verifier.is_some()]),
        );
        Box::pin(async move {
            let answer = pasted.await?;
            let Some(refused) = answer.get("refused") else {
                return Ok(());
            };
            let text = |name: &str| refused[name].as_str().map(str::to_owned);
            Err(Box::new(RefusedPaste {
                failure: match refused["code"].as_str().unwrap() {
                    "timeout" => PasteFailure::Timeout,
                    "no-submission-evidence" => PasteFailure::NoSubmissionEvidence,
                    "held" => PasteFailure::Held,
                    _ => PasteFailure::Aborted,
                },
                message: text("message").unwrap(),
                held_reason: text("heldReason"),
            }) as Failure)
        })
    }
}

impl PasteErrors for FakeApp {
    fn user_facing_detail(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }

    fn wrote_nothing(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn reached_permission_prompt(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn sender_message(&self, error: &(dyn Error + 'static)) -> Option<String> {
        let RefusedPaste {
            failure,
            message,
            held_reason,
        } = error.downcast_ref()?;
        Some(translate_paste_submit_error(*failure, message, held_reason.as_deref()).to_owned())
    }
}

/// The recorder takes a backslash in a path for a slash.
fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

impl CaptureFiles for Disk {
    fn create_folder(&self, _: &str) -> LocalBoxFuture<'static, io::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn write(&self, file: &str, bytes: Vec<u8>) -> LocalBoxFuture<'static, io::Result<()>> {
        let written = AttachmentFiles::write(self, &slashes(file), &bytes);
        Box::pin(async { written })
    }

    fn copy(&self, from: &Path, to: &str) -> LocalBoxFuture<'static, io::Result<()>> {
        let from = slashes(&from.to_string_lossy());
        let source = self.0.borrow().get(&from).cloned();
        let copied = match source {
            Some(bytes) => AttachmentFiles::write(self, &slashes(to), &bytes),
            None => Err(super::disk::missing("copyfile", &from)),
        };
        Box::pin(async { copied })
    }
}

/// No page is open that hears where a detail is.
struct NoPages;

impl DetailPages for NoPages {
    fn open(&self) -> Vec<Number> {
        Vec::new()
    }

    fn send(&self, _: Number, _: &str, _: &[Value]) {}

    fn has_window(&self, _: Number) -> bool {
        false
    }

    fn stays_in_background(&self) -> bool {
        false
    }

    fn is_minimized(&self, _: Number) -> bool {
        false
    }

    fn restore(&self, _: Number) {}

    fn focus(&self, _: Number) {}
}

struct App {
    fake: Rc<FakeApp>,
    disk: Rc<Disk>,
    details: Rc<TaskDetails>,
    messages: Rc<BrowserMessages>,
    host: Host,
}

fn app_on(platform: Platform, bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    let disk = Rc::new(Disk::default());
    let details = Rc::new(TaskDetails::new(
        Rc::new(NoPages),
        DetailOwnerRegistry::new(),
    ));
    let asked = fake.clone();
    let paste_verifier = move |agent: &str| {
        let verifies: Option<bool> = asked.tell("verifier", json!([agent]));
        let verifier: kangentic_pty_lifecycle::terminal_submit::CommandVerifier =
            Rc::new(|_, _, _| Box::pin(async { Ok(true) }));
        verifies.unwrap_or_default().then_some(verifier)
    };
    let messages = Rc::new(BrowserMessages::new(BrowserParts {
        sessions: fake.clone(),
        surfaces: fake.clone(),
        stores: fake.clone(),
        settings: fake.clone(),
        builds: fake.clone(),
        details: details.clone(),
        window: fake.clone(),
        windows: fake.clone(),
        app: fake.clone(),
        repos: fake.repos(),
        files: disk.clone(),
        terminal: fake.clone(),
        paste_errors: fake.clone(),
        paste_verifier: Rc::new(paste_verifier),
        reports: fake.clone(),
        platform,
    }));
    let host = Host(MainThread::of(&messages, &**bench));
    App {
        fake,
        disk,
        details,
        messages,
        host,
    }
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    app_on(Platform::Linux, bench, world)
}

/// How a recording takes the answer of a message.
enum Taken {
    /// It is there at once.
    Now,
    /// It is there at once, and nothing is not said.
    Quiet,
    Soon,
}

/// The message through its handler. `None` for what a window cannot send.
fn sent(messages: &Rc<BrowserMessages>, values: &Values<'_>) -> Option<Answer> {
    let task: &[(&str, usize)] = &[("taskId", 2), ("projectId", 3)];
    let guest: &[(&str, usize)] = &[("webContentsId", 2)];
    let slot: &[(&str, usize)] = &[("projectId", 2), ("slot", 3)];
    let name = values.text(0);
    let (names, taken) = match &*name {
        ipc::BROWSER_CAPTURE_SEND => (&[("input", 2)][..], Taken::Soon),
        ipc::BROWSER_ANNOTATIONS_SAVE => (
            &[("taskId", 2), ("draft", 3), ("projectId", 4)][..],
            Taken::Soon,
        ),
        ipc::BROWSER_ANNOTATIONS_SAVE_CAPTURE => (
            &[("taskId", 2), ("pngBase64", 3), ("projectId", 4)][..],
            Taken::Soon,
        ),
        ipc::BROWSER_ANNOTATIONS_DISCARD | ipc::BROWSER_JAR_ENSURE => (task, Taken::Soon),
        ipc::BROWSER_URL_GET | ipc::BROWSER_OFFSCREEN_CLOSE => (task, Taken::Now),
        ipc::BROWSER_URL_SET_TASK => (
            &[("taskId", 2), ("url", 3), ("projectId", 4)][..],
            Taken::Quiet,
        ),
        ipc::BROWSER_URL_CLEAR_TASK => (task, Taken::Quiet),
        ipc::BROWSER_CLEAR_STORAGE => (&[][..], Taken::Soon),
        ipc::BROWSER_PANE_REGISTER => (&[("input", 2)][..], Taken::Quiet),
        ipc::BROWSER_PANE_UNREGISTER
        | ipc::BROWSER_PANE_USER_CLOSE
        | ipc::BROWSER_AGENT_INPUT_ARMED => (guest, Taken::Quiet),
        ipc::BROWSER_PANE_VISIBILITY => {
            (&[("webContentsId", 2), ("visibility", 3)][..], Taken::Quiet)
        }
        ipc::BROWSER_PANE_WIDGET_SIZE => (
            &[("webContentsId", 2), ("width", 3), ("height", 4)][..],
            Taken::Quiet,
        ),
        ipc::BROWSER_VIEWPORT_GET => (guest, Taken::Now),
        ipc::BROWSER_VIEWPORT_CLEAR => (guest, Taken::Soon),
        ipc::BROWSER_OFFSCREEN_SURFACES_GET | ipc::BROWSER_CRASHED_SURFACES_GET => {
            (&[][..], Taken::Now)
        }
        ipc::BROWSER_COMMAND_TERMINAL_STATE_GET => (slot, Taken::Now),
        ipc::BROWSER_COMMAND_TERMINAL_STATE_SET => (
            &[("projectId", 2), ("slot", 3), ("state", 4)][..],
            Taken::Quiet,
        ),
        ipc::BROWSER_POP_OUT_NAVIGATE => (
            &[("projectId", 2), ("ownerKey", 3), ("url", 4)][..],
            Taken::Now,
        ),
        // The recordings hold drafts that no window could read back.
        _ => return None,
    };
    let register = |to: &mut One| messages::browser(to, messages);
    let said = ask(register, PAGE.id, &name, named(values, names))?;
    Some(match taken {
        Taken::Now => Answer::Now(said.now_or_never().unwrap()),
        Taken::Quiet => quiet_when_nothing(Answer::Now(said.now_or_never().unwrap())),
        Taken::Soon => Answer::later(said),
    })
}

/// A message, as `register-all` connects them. The first value is its name, and the second the page that sent it.
fn message(messages: &Rc<BrowserMessages>, values: &Values<'_>) -> Answer {
    if let Some(answer) = sent(messages, values) {
        return answer;
    }
    let optional = |index: usize| values.get::<Option<String>>(index);
    let (first, second) = (|| values.text(2), || optional(3));
    let app = messages.clone();
    match &*values.text(0) {
        ipc::BROWSER_CAPTURE_SEND => {
            let input = values.get(2);
            soon(async move { app.capture_and_send(input).await })
        }
        ipc::BROWSER_ANNOTATIONS_LOAD => {
            let (task, project) = (first(), second());
            soon(async move { app.load_draft(&task, project.as_deref()).await })
        }
        ipc::BROWSER_ANNOTATIONS_SAVE => {
            let (task, draft, project) = (first(), values.get::<Value>(3), optional(4));
            soon(async move { app.save_draft(&task, &draft, project.as_deref()).await })
        }
        ipc::BROWSER_ANNOTATIONS_SAVE_CAPTURE => {
            let (task, picture, project) = (first(), values.text(3), optional(4));
            soon(async move {
                app.save_draft_capture(&task, &picture, project.as_deref())
                    .await
            })
        }
        ipc::BROWSER_ANNOTATIONS_DISCARD => {
            let (task, project) = (first(), second());
            soon(async move { app.discard_draft(&task, project.as_deref()).await })
        }
        ipc::BROWSER_URL_GET => said(app.urls(&first(), second().as_deref())),
        ipc::BROWSER_URL_SET_TASK => quiet_when_nothing(said(app.set_task_url(
            &first(),
            &values.text(3),
            optional(4).as_deref(),
        ))),
        ipc::BROWSER_URL_CLEAR_TASK => {
            quiet_when_nothing(said(app.clear_task_url(&first(), second().as_deref())))
        }
        ipc::BROWSER_CLEAR_STORAGE => soon(async move { app.clear_storage().await }),
        ipc::BROWSER_JAR_ENSURE => {
            let (task, project) = (first(), second());
            soon(async move {
                app.ensure_jar(PAGE, &task, project.as_deref()).await;
                Ok(())
            })
        }
        ipc::BROWSER_PANE_REGISTER => quiet_when_nothing(said(app.register_pane(values.get(2)))),
        ipc::BROWSER_PANE_UNREGISTER => {
            app.unregister_pane(PAGE, values.get(2));
            Answer::Nothing
        }
        ipc::BROWSER_PANE_USER_CLOSE => {
            app.close_pane(values.get(2));
            Answer::Nothing
        }
        ipc::BROWSER_PANE_VISIBILITY => {
            app.set_pane_visibility(values.get(2), values.get(3));
            Answer::Nothing
        }
        ipc::BROWSER_PANE_WIDGET_SIZE => {
            app.set_pane_widget_size(values.get(2), values.get(3), values.get(4));
            Answer::Nothing
        }
        ipc::BROWSER_VIEWPORT_GET => Answer::Now(Ok(json!(app.viewport_override(values.get(2))))),
        ipc::BROWSER_VIEWPORT_CLEAR => {
            let guest = values.get(2);
            soon(async move { Ok(app.clear_viewport(guest).await) })
        }
        ipc::BROWSER_AGENT_INPUT_ARMED => {
            app.input_armed(values.get(2));
            Answer::Nothing
        }
        ipc::BROWSER_OFFSCREEN_SURFACES_GET => said(Ok(app.offscreen_surfaces())),
        ipc::BROWSER_CRASHED_SURFACES_GET => said(Ok(app.crashed_surfaces())),
        ipc::BROWSER_COMMAND_TERMINAL_STATE_GET => {
            said(app.terminal_state(&first(), &values.text(3)))
        }
        ipc::BROWSER_COMMAND_TERMINAL_STATE_SET => quiet_when_nothing(said(
            app.set_terminal_state(&first(), &values.text(3), &values.get(4)),
        )),
        ipc::BROWSER_OFFSCREEN_CLOSE => said(app.close_offscreen(&first(), second().as_deref())),
        ipc::BROWSER_POP_OUT_NAVIGATE => said(Ok(app.navigate_pop_out(
            &first(),
            &values.text(3),
            &values.text(4),
        ))),
        other => unreachable!("{other}"),
    }
}

/// What a page asks, as the browser asks it.
fn question(app: &App, method: &str, values: &Values<'_>) -> Value {
    let host = &app.host;
    let (first, second) = (|| values.text(0), || values.text(1));
    match method {
        "project" => {
            let project = host.current_project();
            json!([project.id, project.path])
        }
        "task-exists" => json!(host.task_exists(&first(), &second())),
        "terminal-live" => json!(host.command_terminal_live(&first(), &second())),
        "served" => match host.served_build(&first()) {
            Some(ServedBuild::Ready { url }) => json!([url, false]),
            Some(ServedBuild::Starting) => json!([null, true]),
            None => json!([null, false]),
        },
        "overrides" => {
            let of = host.browser_overrides(Path::new(&first()));
            of.map_or(Value::Null, |of| json!([of.enabled, of.default_url]))
        }
        "open" => json!(host.request_open(&first(), &second(), values.get(2))),
        "close" => json!(host.request_close(&first(), &values.get::<Vec<String>>(1))),
        "detail-open" => json!(host.detail_is_open(&first(), &second())),
        "live-session" => json!(host.has_live_session(&first())),
        _ => panic!("{method} is no method"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "do" => return message(&app.messages, values),
        "files" => return Answer::Now(Ok(app.disk.contents())),
        "read" => {
            let files = app.disk.0.borrow();
            let text = files
                .get(&values.text(0))
                .map(|bytes| String::from_utf8_lossy(bytes));
            return Answer::Now(Ok(json!(text)));
        }
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "file" => {
            let bytes = values.text(1).into_bytes();
            app.disk.0.borrow_mut().insert(values.text(0), bytes);
        }
        "hears" => match &*values.text(0) {
            "lanes" => app.messages.lanes_changed(),
            "closed" => app.messages.lane_closed_itself(&values.text(1)),
            _ => app.messages.push_crashed_surfaces(),
        },
        "shows" => {
            let detail = OwnedDetail::new(values.text(0), values.text(1));
            app.details
                .sync_owned(Number::from(1), TaskDetailHost::Board, &[detail]);
        }
        _ => return Answer::Now(Ok(question(app, method, values))),
    }
    Answer::Nothing
}

#[test]
fn a_picture_of_the_page_goes_to_the_agent() {
    replay("browser-sends", app, call);
}

#[test]
fn a_picture_on_another_drive_keeps_its_whole_path() {
    let windows = |bench: &Rc<Bench>, world: World| app_on(Platform::Windows, bench, world);
    replay("browser-sends-windows", windows, call);
}

#[test]
fn notes_on_a_page_are_kept_until_they_are_sent() {
    replay("browser-drafts", app, call);
}

#[test]
fn a_pane_opens_where_its_task_was() {
    replay("browser-urls", app, call);
}

#[test]
fn jars_are_emptied_and_filled() {
    replay("browser-jars", app, call);
}

#[test]
fn a_pane_says_what_it_shows() {
    replay("browser-panes", app, call);
}

#[test]
fn windows_hear_of_pages_they_do_not_show() {
    replay("browser-surfaces", app, call);
}

#[test]
fn a_slot_keeps_its_layout_while_its_terminal_runs() {
    replay("browser-layouts", app, call);
}

#[test]
fn the_browser_asks_the_app() {
    replay("browser-questions", app, call);
}

/// Notes that were saved for a task of another project come back from that project's folder, and go back to it.
#[test]
fn notes_on_a_page_are_read_and_saved_in_the_project_that_is_meant() {
    let draft = json!({ "version": 1, "annotations": [], "activeId": null });
    let world = json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }, { "id": "q", "path": "/q" }],
        "answers": { "load-draft": { "$by": { "/q": draft.clone() } } },
    });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());
    let ask = |name, params| {
        let register = |to: &mut One| messages::browser(to, &app.messages);
        let said = ask(register, PAGE.id, name, params).unwrap();
        said.now_or_never().unwrap().unwrap()
    };
    let loaded = ask(
        ipc::BROWSER_ANNOTATIONS_LOAD,
        json!({ "taskId": "t", "projectId": "q" }),
    );
    assert_eq!(loaded, draft);
    ask(
        ipc::BROWSER_ANNOTATIONS_SAVE,
        json!({ "taskId": "t", "draft": draft.clone(), "projectId": "q" }),
    );
    let events = bench.events();
    for asked in [
        json!(["load-draft", "/q", "t"]),
        json!(["save-draft", "/q", "t", draft]),
    ] {
        assert!(events.contains(&asked), "{events:?}");
    }
}

fn plain_app(bench: &Rc<Bench>) -> App {
    let world =
        json!({ "open": { "id": "p", "path": "/p" }, "answers": { "live-for-task": true } });
    app(bench, serde_json::from_value(world).unwrap())
}

/// Who closes a page takes it back from the agent, so that the owner's next page is the user's.
#[test]
fn a_page_the_user_closes_is_no_agents_any_more() {
    for closes in [
        (|app: &App| app.messages.close_pane(Number::from(7))) as fn(&App),
        |app| assert!(app.messages.close_offscreen("task-1", None).unwrap()),
    ] {
        let bench = Bench::new();
        let world = json!({
            "open": { "id": "p", "path": "/p" },
            "answers": {
                "owner": "task-1", "destroy-lane": true,
                "pages-of": [{ "sessionId": "lane_1", "kind": "lane" }],
            },
        });
        let app = app(&bench, serde_json::from_value(world).unwrap());
        closes(&app);
        let forgotten: Option<String> = app.fake.quiet("forgotten", "");
        assert_eq!(forgotten.as_deref(), Some("p task-1"));
    }
}

/// A Close that closed nothing took nothing back, so the agent keeps the page it has.
#[test]
fn a_close_that_found_no_hidden_page_leaves_the_agent_its_own() {
    let lane = json!([{ "sessionId": "lane_1", "kind": "lane" }]);
    let shown = json!([{ "sessionId": "pane_1", "kind": "pane" }]);
    for (pages, is_destroyed) in [(json!([]), true), (shown, true), (lane, false)] {
        let bench = Bench::new();
        let world = json!({
            "open": { "id": "p", "path": "/p" },
            "answers": { "destroy-lane": is_destroyed, "pages-of": pages },
        });
        let app = app(&bench, serde_json::from_value(world).unwrap());
        assert!(!app.messages.close_offscreen("task-1", None).unwrap());
        let forgotten: Option<String> = app.fake.quiet("forgotten", "");
        assert_eq!(forgotten, None, "{pages}");
    }
}

/// The original has one thread. Here the browser asks from its own, and the app answers on the main one.
#[test]
fn another_thread_gets_its_answer_from_the_main_one() {
    let bench = Bench::new();
    let app = plain_app(&bench);
    let host = Host(app.host.0.clone());
    let asking = thread::spawn(move || {
        let is_quitting = host.is_shutting_down();
        (
            host.current_project().id,
            host.has_live_session("t"),
            is_quitting,
        )
    });
    while !asking.is_finished() {
        bench.settle();
    }
    assert_eq!(asking.join().unwrap(), (Some("p".to_owned()), true, false));
}

#[test]
fn an_app_that_is_gone_answers_that_nothing_is_there() {
    let bench = Bench::new();
    let App {
        fake,
        host,
        messages,
        details,
        disk,
    } = plain_app(&bench);
    drop((fake, messages, details, disk));
    let asking = thread::spawn(move || {
        let is_quitting = host.is_shutting_down();
        (
            host.current_project().id,
            host.has_live_session("t"),
            is_quitting,
        )
    });
    while !asking.is_finished() {
        bench.settle();
    }
    assert_eq!(asking.join().unwrap(), (None, false, true));
}
