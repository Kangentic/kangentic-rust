//! An app with real stores and no main process behind them. The tests and the example pages both use it.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::{pending, poll_fn};
use std::rc::Rc;
use std::task::Poll;

use dioxus::prelude::Element;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_core_link::Failure;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_artifacts::app::{
    AgentTerminal, ArtifactsApp, ArtifactsParts, Elsewhere, Storage, use_artifacts_app_provider,
};
use kangentic_ui_artifacts::artifacts::artifacts_first_save::{TypingField, TypingPage};
use kangentic_ui_artifacts::artifacts::view::artifact_notes_model::read_notes_draft;
use kangentic_ui_artifacts::guest::GuestPage;
use kangentic_ui_artifacts::onboarding::walkthrough_steps::OnboardingProgress;
use kangentic_ui_common::page;
use kangentic_ui_helpers_board::activity_reason_start::ReasonStarts;
use kangentic_ui_helpers_board::format_session::format_duration;
use kangentic_ui_helpers_board::overlay_gate::OverlayGate;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_kit::Core;
use kangentic_ui_kit::link::{Answer as CoreAnswer, CoreLink, Following, RawUpdate};
use kangentic_ui_stores::config::{ConfigState, ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::local_artifacts::{LocalArtifacts, LocalArtifactsWindow};
use kangentic_ui_stores::projects::{ProjectWindow, Projects, ProjectsState};
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica, SessionReplicaWindow};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::updater::{Updater, UpdaterWindow};
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::pop_out::page::{HearKey, PopOutPage};
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::{BoardState, SessionState, Sessions};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;

pub mod drawn;

/// Runs work that nobody waits for.
pub type SpawnWork = Box<dyn Fn(LocalBoxFuture<'static, ()>)>;

/// Is over when an answer may come.
pub type Wait = Rc<dyn Fn() -> LocalBoxFuture<'static, ()>>;

type Hears = Rc<RefCell<Box<dyn FnMut(RawUpdate)>>>;

/// The window, and the main process. What is asked of it is written down. A question with no answer in
/// `answers` never gets one.
pub struct FakeWindow {
    spawn_work: SpawnWork,
    pub projects: Store<ProjectsState>,
    sessions: Store<SessionState>,
    toasts: RefCell<Option<Toasts>>,
    next_id: Cell<u32>,
    pub now: Cell<i64>,
    /// Where the reader is. The recordings are in UTC.
    pub zone: RefCell<TimeZone>,
    /// By the name of the method in `window.electronAPI`.
    pub answers: RefCell<HashMap<String, Result<Value, String>>>,
    /// Waits before an answer, for one that comes late.
    pub waits: RefCell<HashMap<String, Wait>>,
    pub asked: RefCell<Vec<(&'static str, Value)>>,
    /// The tasks with a window of their own.
    pub popped_out: RefCell<Vec<String>>,
    /// The sessions whose terminal was asked to take the keyboard.
    pub claimed: RefCell<Vec<String>>,
    /// Where each file is on the disk, by its name.
    pub paths: RefCell<HashMap<String, String>>,
    pub overlays: RefCell<OverlayGate>,
    followers: RefCell<Vec<(&'static str, Hears)>>,
}

impl FakeWindow {
    fn call<T: DeserializeOwned + 'static>(&self, name: &'static str, given: Value) -> Answer<T> {
        self.asked.borrow_mut().push((name, given));
        let answer = self.answers.borrow().get(name).cloned();
        let wait = self.waits.borrow().get(name).map(|wait| wait());
        Box::pin(async move {
            // The answer comes after the code that asked has gone on, as the real one does.
            let mut has_waited = false;
            poll_fn(|context| {
                if std::mem::replace(&mut has_waited, true) {
                    return Poll::Ready(());
                }
                context.waker().wake_by_ref();
                Poll::Pending
            })
            .await;
            if let Some(wait) = wait {
                wait.await;
            }
            match answer {
                Some(Ok(value)) => Ok(serde_json::from_value(value).unwrap()),
                Some(Err(message)) => Err(CaughtError {
                    name: Some("Error".to_owned()),
                    message,
                    ..CaughtError::default()
                }),
                None => pending().await,
            }
        })
    }

    pub fn answer(&self, name: impl Into<String>, answer: Value) {
        self.answers.borrow_mut().insert(name.into(), Ok(answer));
    }

    pub fn fail(&self, name: impl Into<String>, message: &str) {
        self.answers
            .borrow_mut()
            .insert(name.into(), Err(message.to_owned()));
    }

    /// Tells who follows this message of the main process.
    pub fn push(&self, channel: &str, change: &Value) {
        let followers = self.followers.borrow().clone();
        for (_, hear) in followers.iter().filter(|(followed, _)| *followed == channel) {
            let change = change.clone();
            hear.borrow_mut()(RawUpdate::Change { revision: 1, change });
        }
    }
}

/// The method in `window.electronAPI` that sends a message.
fn method_of(channel: &str) -> &'static str {
    match channel {
        ipc::BROWSER_JAR_ENSURE => "browser.ensureJar",
        ipc::ARTIFACTS_URLS => "localArtifacts.urls",
        ipc::ARTIFACTS_COPY_PICTURE => "localArtifacts.copyPicture",
        ipc::ARTIFACTS_WARM_AGENT => "localArtifacts.warmAgent",
        ipc::ARTIFACTS_SHOW_PUBLISH_BUTTONS => "localArtifacts.showPublishButtons",
        ipc::ARTIFACTS_LIVE_LINK_GUEST => "localArtifacts.markLiveLinkGuest",
        ipc::ARTIFACTS_PICK_ELEMENT => "localArtifacts.pickElement",
        ipc::ARTIFACTS_OPEN_SETTINGS => "localArtifacts.openSettings",
        ipc::CLIPBOARD_SAVE_IMAGE => "clipboard.saveImage",
        ipc::CLIPBOARD_READ_SAVED_IMAGE => "clipboard.readSavedImage",
        ipc::LANGUAGE_GET_INFO => "language.getInfo",
        ipc::LANGUAGE_SET_AND_RESTART => "language.setLanguageAndRestart",
        ipc::SHELL_OPEN_EXTERNAL => "shell.openExternal",
        other => panic!("no method is known for {other}"),
    }
}

/// The core, which is the same main process.
struct LinkTo(Rc<FakeWindow>);

impl CoreLink for LinkTo {
    fn request(&self, name: &'static str, params: Value) -> CoreAnswer {
        let given: Vec<Value> = params
            .as_object()
            .map(|params| params.values().cloned().collect())
            .unwrap_or_default();
        let answer: Answer<Value> = self.0.call(method_of(name), Value::Array(given));
        Box::pin(async move { answer.await.map_err(|error| Failure::new("Error", error.message)) })
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        let hear: Hears = Rc::new(RefCell::new(hear));
        self.0.followers.borrow_mut().push((topic, hear.clone()));
        let window = self.0.clone();
        Following::new(move || {
            window
                .followers
                .borrow_mut()
                .retain(|(_, other)| !Rc::ptr_eq(other, &hear));
        })
    }
}

/// Methods that ask the main process with what they are given.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $type:ty),*) -> $answer:ty = $method:literal;)*) => {
        $(fn $name(&self, $($argument: $type),*) -> Answer<$answer> {
            self.call($method, json!([$($argument),*]))
        })*
    };
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        (self.spawn_work)(work);
    }

    fn now(&self) -> i64 {
        self.now.get()
    }

    fn current_project(&self) -> Option<OpenProject> {
        let projects = self.projects.get();
        projects.current_project.as_ref().map(|project| OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        let toasts = self.toasts.borrow().clone().unwrap();
        toasts.add_toast(NewToast {
            reported: toast.reported == Some(true),
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        });
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.asked.borrow_mut().push(("report", json!([area, operation])));
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

impl IdWindow for FakeWindow {
    fn new_id(&self) -> String {
        self.next_id.set(self.next_id.get() + 1);
        format!("id-{}", self.next_id.get())
    }
}

impl ConfigWindow for FakeWindow {
    asks! {
        fn config() -> AppConfig = "config.get";
        fn global_config() -> AppConfig = "config.getGlobal";
        fn set_config(patch: &ConfigPatch) -> ConfigSetResult = "config.set";
        fn project_overrides(path: &str) -> Option<ConfigPatch> = "config.getProjectOverridesByPath";
        fn set_project_overrides(path: &str, overrides: &ConfigPatch) -> ConfigSetResult = "config.setProjectOverrides";
        fn save_design_guide(edit: &DesignGuideEdit) -> ConfigSetResult = "config.saveDesignGuide";
        fn app_version() -> String = "app.getVersion";
        fn detect_git(force_refresh: Option<bool>) -> GitDetectResult = "git.detect";
        fn agents(force_refresh: Option<bool>) -> Vec<AgentDetectionInfo> = "agents.list";
    }

    fn set_config_now(&self, _: &ConfigPatch) {}
    fn leave_settings_field(&self) {}
    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}
    fn turn_motion(&self, _: bool) {}
}

impl ProjectWindow for FakeWindow {
    asks! {
        fn list_projects() -> Vec<Project> = "projects.list";
        fn create_project(input: &ProjectCreateInput) -> Project = "projects.create";
        fn delete_project(id: &str) -> ProjectDeleteResult = "projects.delete";
        fn open_project(id: &str) -> () = "projects.open";
        fn open_project_row() -> Option<Project> = "projects.getCurrent";
        fn open_project_by_path(path: &str, overrides: Option<&ProjectOpenByPathOverrides>) -> Project = "projects.openByPath";
        fn probe_project_path(path: &str) -> ProjectPathProbe = "projects.probePath";
        fn ensure_git(path: &str) -> ProjectEnsureGitResult = "projects.ensureGit";
        fn reorder_projects(ids: &[String]) -> () = "projects.reorder";
        fn rename_project(id: &str, name: &str) -> Project = "projects.rename";
        fn relocate_project(id: &str, path: &str, options: Option<ProjectRelocateOptions>) -> ProjectRelocateResult = "projects.relocate";
        fn set_project_group(id: &str, group_id: Option<&str>) -> () = "projects.setGroup";
        fn set_project_agent(id: &str, agent: &str) -> Option<Project> = "projects.setDefaultAgent";
        fn set_project_model(id: &str, model: Option<&str>) -> Option<Project> = "projects.setDefaultModel";
        fn set_project_effort(id: &str, effort: Option<&str>) -> Option<Project> = "projects.setDefaultEffort";
        fn paused_tasks() -> PausedTasksByProject = "projects.pausedTasks";
        fn list_groups() -> Vec<ProjectGroup> = "projectGroups.list";
        fn create_group(input: &ProjectGroupCreateInput) -> ProjectGroup = "projectGroups.create";
        fn update_group(id: &str, name: &str) -> ProjectGroup = "projectGroups.update";
        fn delete_group(id: &str) -> () = "projectGroups.delete";
        fn reorder_groups(ids: &[String]) -> () = "projectGroups.reorder";
        fn set_group_collapsed(id: &str, collapsed: bool) -> () = "projectGroups.setCollapsed";
    }
}

impl SessionWindow for FakeWindow {
    asks! {
        fn spawn_transient(input: SpawnTransientSessionInput) -> SpawnTransientSessionResult = "sessions.spawnTransient";
        fn kill_transient(session_id: &str, respawn: bool) -> () = "sessions.killTransient";
        fn set_transient_branch(session_id: &str, branch: &str) -> () = "sessions.setTransientBranch";
        fn inject_settings(input: SessionInjectSettingsInput) -> SessionInjectSettingsResult = "sessions.injectSettings";
        fn start_shell(project_id: &str, owner: &ShellPaneOwner) -> Session = "sessions.startShell";
        fn worktree_head(path: &str) -> GitWorktreeHeadResult = "git.worktreeHead";
        fn save_detail_view_state(task_id: &str, state: &TaskDetailViewState, project_id: Option<&str>) -> () = "tasks.setDetailViewState";
        fn crashed_surfaces() -> IndexMap<String, BrowserCrashKind> = "browser.getCrashedSurfaces";
        fn offscreen_surfaces() -> Vec<BrowserOffscreenSurface> = "browser.getOffscreenSurfaces";
    }

    fn upsert_session(&self, session: &Shared<Session>) {
        self.sessions
            .set(|state| kangentic_ui_stores_board::sessions::upsert_session(state, session));
    }

    fn claim_arrival_focus(&self, session_id: &str) {
        self.asked
            .borrow_mut()
            .push(("claimArrivalFocus", json!([session_id])));
    }

    fn is_task_popped_out(&self, _: &str, task_id: &str) -> bool {
        self.popped_out.borrow().iter().any(|id| id == task_id)
    }

    fn read_notes_draft(&self, saved: &Value) -> ArtifactNotesDraft {
        read_notes_draft(saved)
    }

    /// A panel is never saved here, because its wait never ends.
    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    fn clear_timer(&self, _: u64) {}
}

impl SessionReplicaWindow for FakeWindow {
    asks! {
        fn list_sessions() -> Vec<Session> = "sessions.list";
        fn session_usage(project_id: Option<&str>) -> IndexMap<String, SessionUsage> = "sessions.getUsage";
        fn session_activity() -> IndexMap<String, ActivityState> = "sessions.getActivity";
        fn session_activity_reasons() -> IndexMap<String, ActivityReason> = "sessions.getActivityReasons";
        fn session_events(project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>> = "sessions.getEventsCache";
        fn session_first_output() -> IndexMap<String, bool> = "sessions.getFirstOutput";
        fn spawn_progress() -> IndexMap<String, String> = "tasks.getSpawnProgress";
        fn session_message_trails() -> IndexMap<String, Vec<AssistantMessageTrailEntry>> = "sessions.getMessageTrails";
        fn session_queue() -> QueueSnapshot = "sessions.getQueueSnapshot";
        fn spawn_session(input: &Value, project_id: Option<&str>) -> Session = "sessions.spawn";
        fn kill_session(session_id: &str) -> () = "sessions.kill";
        fn reset_session(task_id: &str, project_id: Option<&str>) -> () = "sessions.reset";
        fn suspend_session(task_id: &str, project_id: Option<&str>) -> () = "sessions.suspend";
        fn resume_session(task_id: &str, resume_prompt: Option<&str>, project_id: Option<&str>) -> Option<Session> = "sessions.resume";
        fn resume_session_on_open(task_id: &str, project_id: Option<&str>) -> () = "sessions.resumeOnOpen";
        fn live_session(task_id: &str, project_id: Option<&str>) -> Option<Session> = "sessions.reconcile";
    }

    fn report_sync_failure(&self, fetch: &'static str, _: &CaughtError) {
        self.asked
            .borrow_mut()
            .push(("report", json!(["session_sync", fetch])));
    }

    fn claim_terminal_focus(&self, _: Option<&str>) {}
}

impl UpdaterWindow for FakeWindow {
    asks! {
        fn update_status() -> UpdateStatus = "updater.getStatus";
        fn release_history() -> ReleaseHistoryResult = "updater.getReleaseHistory";
        fn check_for_update() -> () = "updater.checkForUpdate";
        fn install_update() -> () = "updater.installUpdate";
        fn cancel_install() -> () = "updater.cancelInstall";
    }
}

impl LocalArtifactsWindow for FakeWindow {
    asks! {
        fn list_artifacts(task_id: &str, project_id: &str) -> Vec<LocalArtifact> = "localArtifacts.list";
        fn publishing_artifacts(task_id: &str, project_id: &str) -> Vec<ArtifactPublishing> = "localArtifacts.publishing";
        fn delete_artifact_version(task_id: &str, artifact_id: &str, version: Number, project_id: &str) -> () = "localArtifacts.deleteVersion";
        fn delete_previous_artifact_versions(task_id: &str, artifact_id: &str, version: Number, project_id: &str) -> () = "localArtifacts.deletePreviousVersions";
        fn delete_artifact(task_id: &str, artifact_id: &str, project_id: &str) -> () = "localArtifacts.delete";
        fn new_canvas(task_id: &str, project_id: &str) -> LocalArtifact = "localArtifacts.newCanvas";
        fn send_artifact_notes(task_id: &str, input: &ArtifactSendInput, project_id: &str) -> ArtifactSendResult = "localArtifacts.send";
        fn import_artifact(task_id: &str, input: &ArtifactImportFileInput, project_id: &str) -> LocalArtifact = "localArtifacts.importFile";
        fn cancel_artifact_import(import_id: &str, project_id: &str) -> () = "localArtifacts.cancelImport";
        fn copy_artifact_link(task_id: &str, url: &str, project_id: &str) -> ArtifactLinkCopy = "localArtifacts.snapshotOriginal";
        fn retake_artifact_original(task_id: &str, artifact_id: &str, project_id: &str) -> () = "localArtifacts.retakeOriginal";
        fn publish_artifact(task_id: &str, artifact_id: &str, version: Number, project_id: &str) -> () = "localArtifacts.publish";
    }

    fn artifact_still(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
        version: Option<&ViewerVersionRef>,
    ) -> Answer<Option<String>> {
        let mut given = vec![json!(task_id), json!(artifact_id), json!(project_id)];
        given.extend(version.map(|version| json!(version)));
        self.call("localArtifacts.still", Value::Array(given))
    }
}

/// `localStorage`, for as long as the app is there.
#[derive(Default)]
pub struct FakeStorage(pub RefCell<HashMap<String, String>>);

impl Storage for FakeStorage {
    fn read(&self, key: &str) -> Option<String> {
        self.0.borrow().get(key).cloned()
    }

    fn write(&self, key: &str, value: &str) {
        self.0.borrow_mut().insert(key.to_owned(), value.to_owned());
    }
}

/// A main window, unless it is told otherwise.
#[derive(Default)]
pub struct FakePopOut(pub Cell<bool>);

impl PopOutPage for FakePopOut {
    fn window_start(&self) -> kangentic_artifact_viewer::bridge::window_start::WindowStart {
        let mut start = kangentic_artifact_viewer::bridge::window_start::WindowStart::read::<&str>(&[]);
        if self.0.get() {
            let descriptor = json!({ "kind": "task-detail", "params": { "projectId": "p1", "taskId": "t1", "taskDisplayId": 1, "taskTitle": "" } });
            start.pop_out = Some(serde_json::from_value(descriptor).unwrap());
        }
        start
    }

    fn adopt(&self, _: &PopOutAdoption) {}

    fn address_hash(&self) -> String {
        String::new()
    }

    fn set_title(&self, _: &str) {}

    fn on_key_down(&self, _: HearKey) -> Subscription {
        Subscription::new(|| {})
    }

    fn on_before_unload(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn has_window_in_a_layer(&self) -> bool {
        false
    }
}

type Listeners = Rc<RefCell<IndexMap<u32, Rc<dyn Fn()>>>>;

struct Repeats {
    every: f64,
    next: f64,
    call: Rc<dyn Fn()>,
}

/// A page with a clock a test moves.
#[derive(Default)]
pub struct FakeTyping {
    pub now: Cell<f64>,
    /// The task whose window has the keyboard, and what in it.
    pub typing_in: RefCell<Option<(String, TypingField)>>,
    timers: Rc<RefCell<IndexMap<u32, Repeats>>>,
    keys: Listeners,
    last: Cell<u32>,
}

impl FakeTyping {
    pub fn type_in(&self, task_id: &str, field: TypingField) {
        self.typing_in.replace(Some((task_id.to_owned(), field)));
    }

    pub fn press_key(&self) {
        let heard: Vec<_> = self.keys.borrow().values().cloned().collect();
        for hear in heard {
            hear();
        }
    }

    pub fn key_listeners(&self) -> usize {
        self.keys.borrow().len()
    }

    pub fn pass(&self, milliseconds: f64) {
        let end = self.now.get() + milliseconds;
        loop {
            let next = {
                let timers = self.timers.borrow();
                let due = timers.iter().filter(|(_, timer)| timer.next <= end);
                let first = due.min_by(|(_, one), (_, other)| one.next.total_cmp(&other.next));
                first.map(|(id, timer)| (*id, timer.next, timer.call.clone()))
            };
            let Some((id, at, call)) = next else { break };
            self.now.set(at);
            if let Some(timer) = self.timers.borrow_mut().get_mut(&id) {
                timer.next += timer.every;
            }
            call();
        }
        self.now.set(end);
    }

    fn next(&self) -> u32 {
        self.last.set(self.last.get() + 1);
        self.last.get()
    }
}

impl TypingPage for FakeTyping {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn focused_in(&self, task_id: &str) -> Option<TypingField> {
        let typing_in = self.typing_in.borrow();
        let (task, field) = typing_in.as_ref()?;
        (task == task_id).then_some(*field)
    }

    fn every(&self, milliseconds: i32, call: Box<dyn Fn()>) -> Subscription {
        let (id, every) = (self.next(), f64::from(milliseconds));
        let next = self.now.get() + every;
        let call = Rc::from(call);
        self.timers.borrow_mut().insert(id, Repeats { every, next, call });
        let timers = self.timers.clone();
        Subscription::new(move || {
            let ended = timers.borrow_mut().shift_remove(&id);
            drop(ended);
        })
    }

    fn on_key_down(&self, call: Box<dyn Fn()>) -> Subscription {
        let id = self.next();
        self.keys.borrow_mut().insert(id, Rc::from(call));
        let keys = self.keys.clone();
        Subscription::new(move || {
            let ended = keys.borrow_mut().shift_remove(&id);
            drop(ended);
        })
    }
}

/// `MAX_TEXT_HEIGHT_PX` of `LineCommentField.tsx`.
const MOST_TEXT_HEIGHT: i32 = 110;

/// What other crates give the screens.
pub struct FakeElsewhere {
    typing: Rc<FakeTyping>,
    window: Rc<FakeWindow>,
    configs: Configs,
    board: Store<BoardState>,
}

/// The columns the first steps speak of, from the left: neither the ghost of one nor an archived one.
fn shown_lanes(swimlanes: &[Shared<Swimlane>]) -> Vec<&Shared<Swimlane>> {
    let mut lanes: Vec<_> = swimlanes
        .iter()
        .filter(|lane| !lane.is_ghost && !lane.is_archived)
        .collect();
    lanes.sort_by(|one, other| one.position.get().total_cmp(&other.position.get()));
    lanes
}

/// `buildSwimlaneSignature`.
fn signature(swimlanes: &[Shared<Swimlane>]) -> String {
    let or_empty = |value: &Option<String>| value.clone().unwrap_or_default();
    let lanes = shown_lanes(swimlanes).into_iter().map(|lane| {
        let permission_mode = lane.permission_mode.as_ref().map(|mode| mode.as_str().to_owned());
        [
            lane.id.clone(),
            lane.name.clone(),
            lane.color.clone(),
            or_empty(&lane.icon),
            or_empty(&lane.description),
            u8::from(lane.auto_spawn).to_string(),
            or_empty(&lane.auto_command),
            permission_mode.unwrap_or_default(),
            or_empty(&lane.agent_override),
            or_empty(&lane.model_override),
            or_empty(&lane.effort_override),
        ]
        .join("\u{1f}")
    });
    lanes.collect::<Vec<_>>().join("\u{1e}")
}

impl Elsewhere for FakeElsewhere {
    fn local_time(&self) -> LocalTime {
        LocalTime {
            zone: self.window.zone.borrow().clone(),
            ..LocalTime::at(self.window.now.get() as f64)
        }
    }

    fn focus_is_in_typing_surface(&self) -> bool {
        self.typing.typing_in.borrow().is_some()
    }

    /// `escapeOwnedElsewhere`
    fn escape_owned_elsewhere(&self, event: &web_sys::Event) -> bool {
        let is_typing = page::focused().is_some_and(|focused| {
            let is_editable = focused
                .dyn_ref::<web_sys::HtmlElement>()
                .is_some_and(web_sys::HtmlElement::is_content_editable);
            is_editable || matches!(focused.tag_name().as_str(), "INPUT" | "TEXTAREA")
        });
        let is_layer_open = page::document().is_some_and(|document| {
            let layer = document.query_selector("[data-dismissable-layer]");
            layer.is_ok_and(|layer| layer.is_some())
        });
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        let is_in_own_view = target.is_some_and(|target| {
            let view = target.closest(".xterm, .find-widget");
            view.is_ok_and(|view| view.is_some())
        });
        event.default_prevented() || is_typing || is_layer_open || is_in_own_view
    }

    fn is_key_taken(&self, event: &web_sys::Event) -> bool {
        self.escape_owned_elsewhere(event) || self.window.overlays.borrow().is_any_overlay_open()
    }

    fn path_for_file(&self, file: &web_sys::File) -> Option<String> {
        self.window.paths.borrow().get(&file.name()).cloned()
    }

    fn motion_reduced(&self) -> bool {
        let root = page::document().and_then(|document| document.document_element());
        let asks = || {
            let query = page::window()?.match_media("(prefers-reduced-motion: reduce)");
            Some(query.ok()??.matches())
        };
        root.is_none_or(|root| root.class_list().contains("no-motion")) || asks().unwrap_or_default()
    }

    fn guest_page(&self, page: GuestPage) -> Element {
        drawn::guest_page(page)
    }

    /// Without what the terminal's own crate puts in it.
    fn agent_terminal(&self, _: AgentTerminal) -> Element {
        drawn::agent_terminal()
    }

    /// `ElapsedTime`, by a clock that stands still.
    fn elapsed_time(&self, started_at: String) -> Element {
        let started_at = started_at.parse::<jiff::Timestamp>().ok();
        let elapsed = started_at.map_or(0, |started_at| {
            self.window.now.get() - started_at.as_millisecond()
        });
        drawn::elapsed_time(format_duration(elapsed.max(0) as f64))
    }

    fn pill_class(&self) -> &'static str {
        "px-2 py-0.5 rounded border border-transparent bg-surface-raised whitespace-nowrap select-none"
    }

    fn terminal_background(&self) -> String {
        let configs = self.configs.get();
        let colors = &configs.config.terminal.colors;
        let background = colors.background.clone();
        background
            .filter(|background| !background.is_empty())
            .unwrap_or_else(|| "#0c0c0c".to_owned())
    }

    fn is_arrival_claimed(&self, session_id: &str) -> bool {
        self.window.claimed.borrow().iter().any(|id| id == session_id)
    }

    fn fit_textarea(&self, area: &web_sys::HtmlTextAreaElement) {
        let style = area.style();
        let set = |name: &str, value: &str| style.set_property(name, value).unwrap();
        set("overflow-y", "hidden");
        set("height", "auto");
        let height = area.scroll_height();
        set("height", &format!("{}px", height.min(MOST_TEXT_HEIGHT)));
        set(
            "overflow-y",
            if height > MOST_TEXT_HEIGHT {
                "auto"
            } else {
                "hidden"
            },
        );
    }

    fn use_onboarding_progress(&self) -> OnboardingProgress {
        let (swimlanes, tasks) = use_store(&self.board, |board| {
            (board.swimlanes.clone(), board.tasks.clone())
        });
        let project = use_store(&self.window.projects, |projects| projects.current_project.clone());
        let (config, completed) = use_store(self.configs.store(), |configs| {
            (configs.config.clone(), configs.onboarding_steps_completed.clone())
        });
        let recorded = project.as_ref().and_then(|project| completed.get(&project.id));
        let baseline = project.as_ref().and_then(|project| {
            let baseline = config.onboarding_baseline.as_ref()?.get(&project.id)?;
            Some((project, baseline))
        });
        OnboardingProgress::of(|key| {
            let is_seen = match key {
                OnboardingStepKey::DefaultsChosen => baseline.is_some_and(|(project, baseline)| {
                    project.default_agent != baseline.default_agent
                        || project.default_model != baseline.default_model
                        || project.default_effort != baseline.default_effort
                        || config.agent.permission_mode != baseline.permission_mode
                }),
                OnboardingStepKey::BoardShaped => baseline.is_some_and(|(_, baseline)| {
                    !swimlanes.is_empty() && signature(&swimlanes) != baseline.swimlane_signature
                }),
                OnboardingStepKey::TaskCreated => !tasks.is_empty(),
                OnboardingStepKey::DraggedToAutoSpawnLane => tasks.iter().any(|task| {
                    let mut lanes = swimlanes.iter();
                    lanes.any(|lane| lane.auto_spawn && lane.id == task.swimlane_id)
                }),
                OnboardingStepKey::TaskDetailOpened => false,
            };
            is_seen || recorded.is_some_and(|recorded| recorded.contains(&key))
        })
    }

    fn auto_spawn_lane(&self, swimlanes: &[Shared<Swimlane>]) -> Option<Shared<Swimlane>> {
        let lanes = shown_lanes(swimlanes);
        let starts: Vec<_> = lanes.into_iter().filter(|lane| lane.auto_spawn).collect();
        let plans = |lane: &&&Shared<Swimlane>| {
            let mode = lane.permission_mode.as_ref().and_then(|mode| mode.known());
            mode == Some(PermissionMode::Plan)
        };
        let lane = starts.iter().find(plans).or(starts.first());
        lane.map(|lane| (*lane).clone())
    }

    fn swimlane_signature(&self, swimlanes: &[Shared<Swimlane>]) -> String {
        signature(swimlanes)
    }
}

#[derive(Clone)]
pub struct FakeApp {
    pub window: Rc<FakeWindow>,
    pub storage: Rc<FakeStorage>,
    pub pop_out: Rc<FakePopOut>,
    pub typing: Rc<FakeTyping>,
    pub app: ArtifactsApp,
}

impl FakeApp {
    pub fn new(spawn_work: SpawnWork) -> Self {
        let projects = Store::default();
        let sessions = Store::default();
        let window = Rc::new(FakeWindow {
            spawn_work,
            projects: projects.clone(),
            sessions: sessions.clone(),
            toasts: RefCell::default(),
            next_id: Cell::default(),
            now: Cell::default(),
            zone: RefCell::new(TimeZone::UTC),
            answers: RefCell::default(),
            waits: RefCell::default(),
            asked: RefCell::default(),
            popped_out: RefCell::default(),
            claimed: RefCell::default(),
            paths: RefCell::default(),
            overlays: RefCell::default(),
            followers: RefCell::default(),
        });
        let configs = Configs::new(Store::new(ConfigState::default()), window.clone());
        let toasts = Toasts::new(Store::default(), window.clone(), configs.clone());
        window.toasts.replace(Some(toasts.clone()));
        let neighbors = SessionNeighbors {
            configs: configs.clone(),
            updater: Updater::new(Store::default(), window.clone()),
            reasons: Rc::new(ReasonStarts::default()),
        };
        let typing = Rc::new(FakeTyping::default());
        let (storage, pop_out) = (Rc::new(FakeStorage::default()), Rc::new(FakePopOut::default()));
        let board: Store<BoardState> = Store::default();
        let elsewhere = Rc::new(FakeElsewhere {
            typing: typing.clone(),
            window: window.clone(),
            configs: configs.clone(),
            board: board.clone(),
        });
        let app = ArtifactsApp::new(ArtifactsParts {
            core: Core::new(LinkTo(window.clone())),
            projects: Projects::new(projects, window.clone(), configs.clone()),
            configs,
            sessions: Sessions::new(sessions.clone(), window.clone()),
            board,
            replica: SessionReplica::new(sessions, window.clone(), neighbors),
            session_window: window.clone(),
            local_artifacts: LocalArtifacts::new(Store::default(), window.clone()),
            accounts: Store::default(),
            toasts,
            ids: window.clone(),
            storage: storage.clone(),
            pop_out: pop_out.clone(),
            typing_page: typing.clone(),
            terminal_typing: Rc::default(),
            last_terminal: Rc::default(),
            navigation_targets: Rc::default(),
            elsewhere,
        });
        Self {
            window,
            storage,
            pop_out,
            typing,
            app,
        }
    }

    /// Gives the app to what is drawn in the component that calls it.
    pub fn provide(&self) {
        use_artifacts_app_provider(|| self.app.clone());
        dioxus::prelude::use_context_provider(|| Shortcuts {
            config: self.app.configs.store().clone(),
            rebind: Rc::default(),
            page: Rc::new(BrowserInput),
            is_mac: false,
        });
    }

    /// The titles, tags and bodies of the toasts, by variant.
    pub fn shown_toasts(&self) -> Vec<Value> {
        let toasts = self.app.toasts.get();
        let shown = toasts.toasts.iter();
        shown
            .map(|toast| json!([toast.variant, toast.title, toast.title_tag, toast.message]))
            .collect()
    }

    /// The methods that were asked for since the last call.
    pub fn asked(&self) -> Vec<Value> {
        let asked = self.window.asked.take().into_iter();
        asked.map(|(name, given)| json!([name, given])).collect()
    }
}

/// Runs a test's work when the test says so.
#[derive(Default, Clone)]
pub struct Queue(Rc<RefCell<Vec<LocalBoxFuture<'static, ()>>>>);

impl Queue {
    pub fn app(&self) -> FakeApp {
        let queue = self.clone();
        FakeApp::new(Box::new(move |work| queue.0.borrow_mut().push(work)))
    }

    /// Lets all work that can go on, go on.
    pub fn run(&self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..30 {
            let work = self.0.take();
            let unfinished = work
                .into_iter()
                .filter_map(|mut work| work.as_mut().poll(&mut context).is_pending().then_some(work));
            let unfinished: Vec<_> = unfinished.collect();
            self.0.borrow_mut().splice(0..0, unfinished);
        }
    }
}

pub fn project(id: &str, name: &str, path: &str) -> Shared<Project> {
    let row = json!({
        "id": id, "name": name, "path": path, "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-11-02T09:00:00.000Z", "created_at": "2026-11-02T09:00:00.000Z",
    });
    Shared::new(serde_json::from_value(row).unwrap())
}

/// An artifact with nothing in it but `more`.
pub fn artifact(id: &str, more: &Value) -> LocalArtifact {
    let stamp = "2026-12-01T00:00:00.000Z";
    let mut row = json!({
        "id": id, "taskId": "t1", "name": id, "kind": "page", "original": null, "versions": [],
        "nextVersion": 1, "createdAt": stamp, "updatedAt": stamp,
    });
    let fields = row.as_object_mut().unwrap();
    fields.extend(more.as_object().unwrap().clone());
    serde_json::from_value(row).unwrap()
}

/// A task with nothing in it but `more`.
pub fn task(more: &Value) -> Shared<Task> {
    let mut row = json!({
        "id": "t", "display_id": 7, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "lane", "position": 0, "labels": [], "priority": 0, "run_mode": "column_settings",
        "automations_disabled": false, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "attachment_count": 0, "created_at": "", "updated_at": "",
    });
    let empty = [
        "agent",
        "session_id",
        "worktree_path",
        "worktree_folder",
        "worktree_skip_reason",
        "branch_name",
        "pr_number",
        "pr_url",
        "pr_state",
        "pr_merge_readiness",
        "pr_head_sha",
        "pr_head_branch",
        "pr_head_repository",
        "pr_maintainer_can_push",
        "pr_head_local_sha",
        "head_sha",
        "pushed_branch",
        "external_id",
        "external_source",
        "external_url",
        "base_branch",
        "resolved_base_branch",
        "use_worktree",
        "model_override",
        "effort_override",
        "agent_override",
        "permission_mode",
        "auto_command",
        "auto_command_state",
        "auto_command_text",
        "auto_command_error",
        "auto_command_at",
        "detail_view_state",
        "profile_id",
        "workflow_id",
        "workflow_project_id",
        "route_start_swimlane_id",
        "route_last_swimlane_id",
        "canvas_x",
        "canvas_y",
        "plan_approval",
        "archived_at",
    ];
    let fields = row.as_object_mut().unwrap();
    fields.extend(empty.map(|name| (name.to_owned(), Value::Null)));
    fields.extend(more.as_object().unwrap().clone());
    Shared::new(serde_json::from_value(row).unwrap())
}
