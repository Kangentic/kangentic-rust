//! The rest of the app, for a test: a main process that answers when a step says so, and stores with no actions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_core_link::{Failure, Request};
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::{
    AppConfig, BoardProfile, ConfigPatch, ConfigSetResult, Number, OnboardingStepKey, Project,
    ProjectRelocateOptions, ProjectRelocateResult, QueueSnapshot, Session, Swimlane, Task,
    UpdateInstallAnswer,
};
use kangentic_ui_app::Frame;
use kangentic_ui_app::frame::{FrameHost, FrameMemory, FramePage, FrameParts};
use kangentic_ui_hooks::input::InputKind;
use kangentic_ui_hooks::input::panel_drag::{PanelCursor, PanelDragPage};
use kangentic_ui_kit::drag::Point;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::Store;
use kangentic_ui_stores::toasts::{NewToast, Toast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::{Running, SessionState, Shared, Subscription, start};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::page::Frames;
use kangentic_window_api::messages::analytics::TrackFeatureUsed;
use kangentic_window_api::messages::clipboard::SaveImage;
use kangentic_window_api::messages::shell::OpenExternal;
use kangentic_window_api::messages::{
    Push, board_config, config, dialog, projects, sessions, ssh, swimlanes, task_detail_ownership,
    tasks,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

// The fake page of the board looks for it here.
pub use crate::board_fakes::failure;
use crate::play::{FakeWindow, read};

/// What each message is called in the original, and its parameters in their order.
const CALLS: [(&str, &str, &[&str]); 17] = [
    (config::Get::NAME, "config.get", &["projectId"]),
    (config::Set::NAME, "config.set", &["config"]),
    (dialog::SelectFolder::NAME, "dialog.selectFolder", &[]),
    (swimlanes::List::NAME, "swimlanes.list", &["projectId"]),
    (
        board_config::GetBoardProfiles::NAME,
        "boardConfig.getBoardProfiles",
        &["projectId"],
    ),
    (
        board_config::GetPrompts::NAME,
        "boardConfig.getPrompts",
        &["projectPath"],
    ),
    (
        tasks::ListPrChecks::NAME,
        "tasks.listPrChecks",
        &["taskId", "projectId"],
    ),
    (
        tasks::SendBoardPrompt::NAME,
        "tasks.sendBoardPrompt",
        &["taskId", "promptId", "projectId"],
    ),
    (
        sessions::SendBoardPrompt::NAME,
        "sessions.sendBoardPrompt",
        &["sessionId", "promptId"],
    ),
    (
        TrackFeatureUsed::NAME,
        "analytics.trackFeatureUsed",
        &["feature"],
    ),
    (
        sessions::CopyFileToHost::NAME,
        "sessions.copyFileToHost",
        &["sessionId", "localPath"],
    ),
    (SaveImage::NAME, "clipboard.saveImage", &["pngBytes"]),
    (
        sessions::Resize::NAME,
        "sessions.resize",
        &["sessionId", "cols", "rows"],
    ),
    (
        sessions::ResetTerminal::NAME,
        "sessions.resetTerminal",
        &["sessionId"],
    ),
    (
        sessions::OpenHistoryView::NAME,
        "sessions.openHistoryView",
        &["sessionId"],
    ),
    (
        sessions::CloseHistoryView::NAME,
        "sessions.closeHistoryView",
        &["sessionId"],
    ),
    (OpenExternal::NAME, "shell.openExternal", &["url"]),
];
/// The same for what the main process sends.
const PUSHES: [(&str, &str, &[&str]); 7] = [
    (
        sessions::OnPtyResized::CHANNEL,
        "sessions.onPtyResized",
        &["sessionId", "cols", "rows", "origin"],
    ),
    (
        projects::OnMoveProgress::CHANNEL,
        "projects.onMoveProgress",
        &["progress"],
    ),
    (
        board_config::OnPromptsChanged::CHANNEL,
        "boardConfig.onPromptsChanged",
        &["projectPath"],
    ),
    (
        board_config::OnChanged::CHANNEL,
        "boardConfig.onChanged",
        &["projectId"],
    ),
    (
        board_config::OnLocalApplied::CHANNEL,
        "boardConfig.onLocalApplied",
        &["projectId"],
    ),
    (ssh::OnHostsChanged::CHANNEL, "ssh.onHostsChanged", &[]),
    (
        task_detail_ownership::OnRemoteOwnersChanged::CHANNEL,
        "taskDetailOwnership.onRemoteOwnersChanged",
        &["owners"],
    ),
];

/// `patch` laid over `base`, group by group.
fn over(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                over(base.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (base, patch) => *base = patch.clone(),
    }
}

fn whole_config(patch: &Value) -> AppConfig {
    laid_over(&AppConfig::default(), patch)
}

fn laid_over<T: serde::Serialize + DeserializeOwned>(base: &T, patch: &Value) -> T {
    let mut whole = serde_json::to_value(base).unwrap();
    over(&mut whole, patch);
    read(&whole)
}

/// `whole` with `null` for each of the `nulls`, and `fields` over it.
fn filled<T: DeserializeOwned>(mut whole: Value, nulls: &[&str], fields: &Value) -> T {
    for name in nulls {
        whole[*name] = Value::Null;
    }
    over(&mut whole, fields);
    read(&whole)
}

pub fn swimlane(fields: &Value) -> Swimlane {
    let whole = json!({
        "id": "a", "name": "", "position": 0, "color": "", "is_archived": false, "is_ghost": false,
        "auto_spawn": false, "auto_command_mode": "", "first_message_enabled": false, "plan_approval": "",
        "handoff_context": false, "session_target": "", "session_spawn_strategy": "", "created_at": "",
    });
    let nulls = [
        "description",
        "role",
        "icon",
        "permission_mode",
        "auto_command",
        "first_message",
        "first_message_filter",
        "first_message_condition",
        "plan_exit_target_id",
        "agent_override",
        "model_override",
        "effort_override",
        "max_agents",
    ];
    filled(whole, &nulls, fields)
}

pub fn task(fields: &Value) -> Task {
    let whole = include_str!("../../../window-manager/examples/pages/task.json");
    filled(serde_json::from_str(whole).unwrap(), &[], fields)
}

pub fn session(fields: &Value) -> Session {
    let whole = json!({
        "id": "s1", "taskId": "t1", "projectId": "p", "pid": null, "status": "running", "shell": "sh",
        "cwd": "/", "startedAt": "", "exitCode": null, "resuming": false,
    });
    filled(whole, &["agentSessionId"], fields)
}

pub fn project(fields: &Value) -> Project {
    let whole = json!({
        "id": "", "name": "", "path": "", "default_agent": "", "position": 0, "last_opened": "",
        "created_at": "",
    });
    let nulls = ["github_url", "default_model", "default_effort", "group_id"];
    filled(whole, &nulls, fields)
}

/// The way to the main process.
struct FakeLink(Rc<FakeWindow>);

impl CoreLink for FakeLink {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let call = CALLS.iter().find(|(channel, ..)| *channel == name);
        let (_, method, names) = *call.expect("a known message");
        let arguments: Vec<Value> = names.iter().map(|name| params[*name].clone()).collect();
        let answer = self.0.call::<Value>(method, &arguments);
        Box::pin(async move {
            let answer = answer
                .await
                .map_err(|error| Failure::new(error.name.unwrap_or_default(), error.message))?;
            // A step names only the fields that matter.
            Ok(match method {
                "config.get" => serde_json::to_value(whole_config(&answer)).unwrap(),
                "swimlanes.list" => {
                    let lanes: Vec<Swimlane> =
                        answer.as_array().unwrap().iter().map(swimlane).collect();
                    serde_json::to_value(lanes).unwrap()
                }
                _ => answer,
            })
        })
    }

    fn follow(&self, _topic: &'static str, _hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        unreachable!("these hooks follow no topic")
    }
}

type Listeners<Heard> = Rc<RefCell<Vec<(u32, Rc<dyn Fn(Heard)>)>>>;

fn tell<Heard: Copy>(listeners: &Listeners<Heard>, heard: Heard) {
    let listeners = listeners.borrow().clone();
    listeners.iter().for_each(|(_, run)| run(heard));
}

/// The app around the hooks.
pub struct FakeApp {
    failures: Rc<RendererFailures>,
    pub window: Rc<FakeWindow>,
    pub leaves_settings: Cell<bool>,
    /// A window that is out of sight draws no frame.
    pub is_out_of_sight: Cell<bool>,
    toasts: Store<kangentic_ui_stores::toasts::ToastsState>,
    board: Store<kangentic_ui_stores_board::BoardState>,
    sessions: Store<SessionState>,
    toast_number: Cell<u32>,
    resizes: Listeners<()>,
    moves: Listeners<Point>,
    releases: Listeners<()>,
    last_listener: Cell<u32>,
}

impl FakeApp {
    pub fn new() -> Rc<Self> {
        let window = Rc::<FakeWindow>::default();
        let failures = RendererFailures::new(String::new);
        let notes = Rc::clone(&window);
        failures.set_sink(Some(Rc::new(move |failure| {
            notes.note(json!(["failure", failure.tags.area, failure.tags.op]));
        })));
        Rc::new(Self {
            failures: Rc::new(failures),
            window,
            leaves_settings: Cell::default(),
            is_out_of_sight: Cell::default(),
            toasts: Store::default(),
            board: Store::default(),
            sessions: Store::default(),
            toast_number: Cell::default(),
            resizes: Rc::default(),
            moves: Rc::default(),
            releases: Rc::default(),
            last_listener: Cell::default(),
        })
    }

    pub fn frame(self: &Rc<Self>) -> Frame {
        Frame::new(FrameParts {
            host: Rc::clone(self) as _,
            page: Rc::clone(self) as _,
            core: Core::new(FakeLink(Rc::clone(&self.window))),
            pushes: Rc::clone(self) as _,
            timers: Rc::clone(&self.window) as _,
            frames: Rc::clone(self) as _,
            board: self.board.clone(),
            sessions: self.sessions.clone(),
            configs: Store::default(),
            projects: Store::default(),
            toasts: self.toasts.clone(),
            updater: Store::default(),
            memory: FrameMemory::default(),
        })
    }

    pub fn resize(&self) {
        tell(&self.resizes, ());
    }

    /// Moves the pointer anywhere in the page.
    pub fn move_to(&self, x: f64) {
        tell(&self.moves, Point::new(x, 0.0));
    }

    pub fn release(&self) {
        tell(&self.releases, ());
    }

    fn listen<Heard: 'static>(
        &self,
        to: &Listeners<Heard>,
        run: Rc<dyn Fn(Heard)>,
    ) -> Subscription {
        self.last_listener.set(self.last_listener.get() + 1);
        let (id, listeners) = (self.last_listener.get(), Rc::clone(to));
        listeners.borrow_mut().push((id, run));
        Subscription::new(move || listeners.borrow_mut().retain(|(known, _)| *known != id))
    }

    /// Sends what the main process sends, to who hears it.
    pub fn push(&self, method: &str, values: &[Value]) {
        let push = PUSHES.iter().find(|(_, name, _)| *name == method);
        let (channel, _, names) = push.expect("a known push");
        let names = names.iter().map(|name| (*name).to_owned());
        let push: serde_json::Map<String, Value> = names.zip(values.iter().cloned()).collect();
        self.window.push(channel, &push.into());
    }

    pub fn key(&self, fields: &Value) {
        let mut key = json!({
            "key": "", "code": "", "ctrlKey": false, "metaKey": false, "shiftKey": false, "altKey": false,
            "repeat": false,
        });
        over(&mut key, fields);
        self.window.send(InputKind::KeyDown.name(), &key);
    }
}

impl Frames for FakeApp {
    fn request_frame(&self, run: Box<dyn FnOnce(f64)>) {
        if !self.is_out_of_sight.get() {
            self.window.request_frame(run);
        }
    }
}

impl Pushes for FakeApp {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        self.window
            .follow(channel, Rc::new(move |push| listener(push.clone())))
    }
}

impl FramePage for FakeApp {
    fn on_resize(&self, run: Box<dyn Fn()>) -> Subscription {
        self.listen(&self.resizes, Rc::new(move |()| run()))
    }

    fn set_body_cursor(&self, cursor: PanelCursor) {
        self.set_body_style("cursor", cursor.css());
    }

    fn resize_terminals(&self) {
        self.window.note(json!(["sends", "terminal-panel-resize"]));
    }
}

impl PanelDragPage for FakeApp {
    fn set_body_style(&self, name: &str, value: &str) {
        self.window.note(json!(["style", name, value]));
    }

    fn on_mouse_move(&self, run: Box<dyn Fn(Point)>) -> Subscription {
        self.listen(&self.moves, run.into())
    }

    fn on_mouse_up(&self, run: Box<dyn Fn()>) -> Subscription {
        self.listen(&self.releases, Rc::new(move |()| run()))
    }
}

impl FrameHost for FakeApp {
    fn now(&self) -> i64 {
        Clock::now(&*self.window)
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        Spawn::spawn(&*self.window, work);
    }

    fn add_toast(&self, toast: NewToast) -> String {
        self.toast_number.set(self.toast_number.get() + 1);
        let id = format!("toast-{}", self.toast_number.get());
        let toast = Toast::resolve(toast, id.clone(), Number::ZERO, Number::ZERO);
        let mut line =
            json!({ "title": toast.title, "message": toast.message, "variant": toast.variant });
        if toast.persistent {
            line["persistent"] = true.into();
        }
        if let Some(action) = &toast.action {
            line["action"] = json!([action.label, action.icon]);
            if let Some(tip) = &action.tip {
                line["action"] = json!([action.label, action.icon, tip]);
            }
        }
        if toast.variant == ToastVariant::Error {
            line["reported"] = toast.reported.into();
        }
        self.window.note(json!(["toast", line]));
        self.toasts.set(|toasts| toasts.add(toast, Number::from(9)));
        id
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        let contexts = HandledErrorContexts::default();
        self.failures
            .report_renderer_failure(area, operation, error, contexts);
    }

    fn leave_unhandled(&self, error: &CaughtError) {
        self.window.note(json!(["unhandled", error.message]));
    }

    fn set_active_view(&self, view: BoardView) {
        self.board.set(|state| state.active_view = view);
        if view == BoardView::Backlog {
            drop(
                self.window
                    .call::<Value>("analytics.trackFeatureUsed", &[json!("backlog")]),
            );
        }
    }

    fn update_config(&self, patch: ConfigPatch) -> Running<Result<ConfigSetResult, CaughtError>> {
        let saved = self.window.call("test.updateConfig", &[patch.0.into()]);
        start(|rest| FrameHost::spawn(self, rest), saved)
    }

    fn restart_to_update(&self) -> Running<Option<UpdateInstallAnswer>> {
        let asked = self.window.call("updater.installUpdate", &[]);
        let failures = Rc::clone(&self.failures);
        let answer = async move {
            match asked.await {
                Ok(answer) => Some(answer),
                Err(error) => {
                    let contexts = HandledErrorContexts::default();
                    failures.report_renderer_failure("updater", "install", &error, contexts);
                    None
                }
            }
        };
        start(|rest| FrameHost::spawn(self, rest), answer)
    }

    fn leave_settings(&self) -> bool {
        self.window.note(json!(["leaveSettings"]));
        self.leaves_settings.get()
    }

    fn load_ssh_hosts(&self) {
        self.window.note(json!(["loadHosts"]));
    }

    fn relocate_project(
        &self,
        id: &str,
        new_path: &str,
        options: ProjectRelocateOptions,
    ) -> Running<Result<ProjectRelocateResult, CaughtError>> {
        let arguments = [json!(id), json!(new_path), json!(options)];
        let moved = self
            .window
            .call::<Value>("test.relocateProject", &arguments);
        let moved = async move {
            moved.await.map(|result| ProjectRelocateResult {
                project: project(&result["project"]),
                warnings: read(&result["warnings"]),
            })
        };
        start(|rest| FrameHost::spawn(self, rest), moved)
    }

    fn set_divider_ratio(&self, task_id: &str, ratio: f64) {
        self.window
            .note(json!(["ratio", task_id, Number::new(ratio)]));
        lay_ratios(&self.sessions, &json!({ task_id: ratio }));
    }

    fn focus_top_board_terminal(&self) {
        let window = Rc::clone(&self.window);
        self.window.request_frame(Box::new(move |_| {
            window.note(json!(["focuses the top terminal"]));
        }));
    }
}

fn rows<T: PartialEq + 'static>(values: &Value, make: impl Fn(&Value) -> T) -> Vec<Shared<T>> {
    let values = values.as_array().unwrap();
    values
        .iter()
        .map(|value| Shared::new(make(value)))
        .collect()
}

fn lay_ratios(sessions: &Store<SessionState>, patch: &Value) {
    let ratios = laid_over(&*sessions.get().divider_ratio, patch);
    sessions.set(|state| state.divider_ratio = Shared::new(ratios));
}

/// Lays `patch` over what a store has. The names are those of the original's state.
pub fn lay(frame: &Frame, store: &str, patch: &Value) {
    for (key, value) in patch.as_object().unwrap() {
        match (store, key.as_str()) {
            ("sessions", "queueSnapshot") => {
                let snapshot: QueueSnapshot = read(value);
                frame
                    .sessions
                    .set(|state| state.queue_snapshot = Shared::new(snapshot));
            }
            ("sessions", "sessions") => {
                frame
                    .sessions
                    .set(|state| state.sessions = rows(value, session).into());
            }
            ("sessions", "sessionActivity") => {
                frame
                    .sessions
                    .set(|state| state.session_activity = Shared::new(read(value)));
            }
            ("sessions", "dividerRatio") => lay_ratios(&frame.sessions, value),
            ("projects", "currentProject") => {
                frame
                    .projects
                    .set(|state| state.current_project = Some(Shared::new(project(value))));
            }
            ("projects", "projects") => {
                frame
                    .projects
                    .set(|state| state.projects = rows(value, project).into());
            }
            ("board", "swimlanes") => {
                frame
                    .board
                    .set(|state| state.swimlanes = rows(value, swimlane).into());
            }
            ("board", "tasks") => {
                frame
                    .board
                    .set(|state| state.tasks = rows(value, task).into());
            }
            ("board", "openBoardId") => {
                frame.board.set(|state| state.open_board_id = read(value));
            }
            ("board", "boardProfiles") => {
                let profiles: Vec<BoardProfile> = read(value);
                frame
                    .board
                    .set(|state| state.board_profiles = Shared::new(profiles));
            }
            ("config", "config") => {
                let config = laid_over(&*frame.configs.get().config, value);
                frame
                    .configs
                    .set(|state| state.config = Shared::new(config));
            }
            ("config", "loading") => {
                frame.configs.set(|state| state.loading = value == true);
            }
            ("config", "appVersion") => {
                frame.configs.set(|state| state.app_version = read(value));
            }
            ("config", "onboardingStepsCompleted") => {
                let steps: indexmap::IndexMap<String, Vec<OnboardingStepKey>> = read(value);
                frame
                    .configs
                    .set(|state| state.onboarding_steps_completed = Shared::new(steps));
            }
            ("updater", "status") => {
                frame
                    .updater
                    .set(|state| state.status = Shared::new(read(value)));
            }
            ("updater", "landing") => {
                frame.updater.set(|state| state.landing = value == true);
            }
            ("updater", "pageOpen") => {
                frame.updater.set(|state| state.page_open = value == true);
            }
            other => unreachable!("no state {other:?}"),
        }
    }
}
