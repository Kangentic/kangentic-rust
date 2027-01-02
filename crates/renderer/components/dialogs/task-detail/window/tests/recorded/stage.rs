//! The page, the core and the app of a recorded scene, and the root its component is drawn in. The tests play a
//! scene in `play.rs`. `examples/pages/` shows one in a browser.
#![allow(dead_code, reason = "the example pages use a part of it")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigAutomation, Project, Session, SessionUsage, Swimlane, Task,
    TaskDetailBundleConfig, TaskMoveInput, TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_common::outside::{LinkOpener, Outside, use_outside_provider};
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::git::use_git_work_state::GitWorkStates;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_pop_out::app::use_pop_out_app_provider;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Rows, Running, Shared, Subscription, rows, start};
use kangentic_ui_stores_board::screen::caught;
use kangentic_ui_stores_board::sessions::build_session_by_task_id;
use kangentic_ui_task_detail::app::{TaskDetailPage, use_task_detail_app_provider};
use kangentic_ui_task_detail::task_detail_host::TaskDetailActions;
use kangentic_ui_task_detail::{TaskDetailHost, TaskDetailHostProvider};
use kangentic_ui_utils_board::git_branches::GitBranches;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_board::open::{self, FailureFields, TimedToastInput};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::look::icon_registry::{ICON_CATALOG_TEXT, IconCatalogSource};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::projects::project_probe::ProjectProbes;
use kangentic_ui_utils_text::registration::Registration;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::shared::{FakeApp, Host, call_line, sorted};

/// The app of a task's own window. Only its buttons ask for it here.
#[path = "../../../../../../pop-out/examples/pages/quiet_app.rs"]
mod quiet_app;

/// How a call ended, once a step has said so, and who waits for it.
#[derive(Default)]
struct Outcome {
    answer: RefCell<Option<Result<Value, Failure>>>,
    waits: RefCell<Option<Waker>>,
}

pub struct Timer {
    id: TimerId,
    pub at: f64,
    pub run: Box<dyn FnOnce()>,
}

/// The page and the core of a scene. Nothing in it moves by itself.
#[derive(Default)]
pub struct Scene {
    /// Shared with the log of `play.rs`, which has to be `Sync`.
    pub lines: Arc<Mutex<Vec<Value>>>,
    pub now: Cell<f64>,
    next_id: Cell<TimerId>,
    timers: RefCell<Vec<Timer>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    calls: RefCell<Vec<(Value, Rc<Outcome>)>>,
    /// Whether the board asks something before a move.
    asks_before_move: Cell<bool>,
    /// Sends the reports of the scenes that write them down.
    reports: RefCell<Option<RendererFailures>>,
    /// The find bar of a terminal, while the scene has one.
    pub find: RefCell<Option<Registration>>,
    /// The agents on this computer, and which of them names a task.
    pub agents: RefCell<(Vec<AgentDetectionInfo>, Option<AppConfigAutomation>)>,
}

type CallAnswer = LocalBoxFuture<'static, Result<Value, Failure>>;

impl Scene {
    pub fn note(&self, line: Value) {
        self.lines.lock().unwrap().push(sorted(line));
    }

    pub fn take_lines(&self) -> Vec<Value> {
        std::mem::take(&mut self.lines.lock().unwrap())
    }

    pub fn settle_call(&self, name: &Value, outcome: Result<Value, Failure>) {
        let mut calls = self.calls.borrow_mut();
        let waits = calls.iter().position(|(waits, _)| waits == name);
        let (_, call) = calls.remove(waits.unwrap());
        call.answer.replace(Some(outcome));
        // Work that the page itself runs goes on only when it is woken.
        if let Some(waits) = call.waits.take() {
            waits.wake();
        }
    }

    /// Writes a call down. A step answers it.
    pub fn call(&self, line: Vec<Value>) -> CallAnswer {
        let outcome = Rc::<Outcome>::default();
        let call = (line[1].clone(), Rc::clone(&outcome));
        self.calls.borrow_mut().push(call);
        self.note(line.into());
        Box::pin(std::future::poll_fn(move |context| {
            outcome.waits.replace(Some(context.waker().clone()));
            outcome.answer.take().map_or(Poll::Pending, Poll::Ready)
        }))
    }

    /// Writes down what is reported from here on.
    pub fn listen_to_reports(self: &Rc<Self>) {
        let reports = RendererFailures::new(String::new);
        let scene = Rc::downgrade(self);
        reports.set_sink(Some(Rc::new(move |failure| {
            if let Some(scene) = scene.upgrade() {
                scene.note(json!(["reported", failure.tags.area, failure.tags.op]));
            }
        })));
        self.reports.replace(Some(reports));
    }

    pub fn work(&self) {
        let mut context = std::task::Context::from_waker(Waker::noop());
        let mut work = self.work.take();
        work.retain_mut(|work| work.as_mut().poll(&mut context).is_pending());
        self.work.borrow_mut().splice(0..0, work);
    }

    pub fn next_due(&self, end: f64) -> Option<Timer> {
        let mut timers = self.timers.borrow_mut();
        timers.sort_by(|left, right| left.at.total_cmp(&right.at).then(left.id.cmp(&right.id)));
        let is_due = timers.first().is_some_and(|timer| timer.at <= end);
        is_due.then(|| timers.remove(0))
    }
}

impl Host for Scene {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.set_timeout(f64::from(delay_ms), ring).into()
    }

    fn clear_timer(&self, timer: u64) {
        self.timers
            .borrow_mut()
            .retain(|waiting| u64::from(waiting.id) != timer);
    }
}

impl Timers for Scene {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let (id, at) = (self.next_id.get() + 1, self.now.get() + delay_ms);
        self.next_id.set(id);
        self.timers.borrow_mut().push(Timer { id, at, run });
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers
            .borrow_mut()
            .retain(|waiting| waiting.id != timer);
    }
}

impl TaskDetailPage for Scene {
    fn write_clipboard(&self, text: &str) {
        self.note(json!(["copied", text]));
    }

    fn copy_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.write_clipboard(text);
        Box::pin(std::future::ready(Ok(())))
    }

    fn refit_terminals(&self) {
        self.note(json!(["sent", "terminal-panel-resize"]));
    }

    /// A frame comes 16 ms after it was asked for. Nothing here calls one off once another step began.
    fn next_frame(&self, run: Box<dyn FnOnce()>) -> Subscription {
        let is_off = Rc::new(Cell::new(false));
        let off = Rc::clone(&is_off);
        self.set_timeout(
            16.0,
            Box::new(move || {
                if !is_off.get() {
                    run();
                }
            }),
        );
        Subscription::new(move || off.set(true))
    }
}

/// Writes a call down, and answers when a step says so.
pub struct SceneCore(pub Rc<Scene>);

impl CoreLink for SceneCore {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        self.0.call(call_line(name, &params))
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// What the components of `ui-common` ask, answered as the app does.
pub struct SceneOutside(pub Toasts, pub Rc<Scene>);

/// The icons a column can have.
struct Icons;

impl IconCatalogSource for Icons {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        Box::pin(std::future::ready(Ok(ICON_CATALOG_TEXT.to_owned())))
    }
}

impl Outside for SceneOutside {
    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Icons)
    }

    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        self.0.add_toast(NewToast::timed(
            match toast.variant {
                open::ToastVariant::Warning => ToastVariant::Warning,
                open::ToastVariant::Error => ToastVariant::Error,
                _ => ToastVariant::Info,
            },
            toast.title,
            message,
        ));
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.1.agents.borrow().0.clone()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.1.agents.borrow().1.clone()
    }

    fn current_project_id(&self) -> Option<String> {
        Some("p1".to_owned())
    }

    fn failure_toast_fields(&self, error: &CaughtError, reason_fallback: &str) -> FailureFields {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, Some(reason_fallback), None);
        FailureFields {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        if let Some(reports) = &*self.1.reports.borrow() {
            reports.report_renderer_failure(
                area,
                operation,
                error,
                HandledErrorContexts::default(),
            );
        }
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        let (scene, task_id) = (Rc::clone(&self.1), task_id.map(str::to_owned));
        LinkOpener {
            rows: vec![TooltipRow {
                label: "Open in browser".to_owned(),
                keys: vec!["Click".to_owned()],
                icon: None,
                id: Some("default".to_owned()),
            }],
            open: use_callback(move |(url, held): (String, ClickModifiers)| {
                scene.note(json!(["opened", task_id, url, held.ctrl_key]));
            }),
        }
    }
}

/// The functions of the host. What asks the core in the app is a call to `host.<name>` here.
struct SceneActions(Rc<Scene>);

impl SceneActions {
    fn ask<Answer: 'static>(
        &self,
        name: &str,
        values: &[Value],
        read: impl FnOnce(Value) -> Answer + 'static,
    ) -> Running<Result<Answer, CaughtError>> {
        let mut line = vec!["call".into(), format!("host.{name}").into()];
        line.extend_from_slice(values);
        let answer = self.0.call(line);
        let scene = Rc::clone(&self.0);
        start(move |work| Host::spawn(&*scene, work), async {
            answer.await.map(read).map_err(caught)
        })
    }
}

/// The answer of the functions that say whether the board took it.
fn is_ok(answer: Value) -> bool {
    answer["ok"] == true
}

impl TaskDetailActions for SceneActions {
    fn update_task(&self, input: TaskUpdateInput) -> Running<Result<Shared<Task>, CaughtError>> {
        self.ask("updateTask", &[json!(input)], |task| {
            Shared::new(read(&task))
        })
    }
    fn delete_task(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        self.ask("deleteTask", &[json!(task_id)], |_| ())
    }
    fn move_task(
        &self,
        input: TaskMoveInput,
        skips_confirm: bool,
    ) -> Running<Result<bool, CaughtError>> {
        self.ask("moveTask", &[json!(input), json!(skips_confirm)], is_ok)
    }
    fn unarchive_task(&self, input: TaskUnarchiveInput) -> Running<Result<bool, CaughtError>> {
        self.ask("unarchiveTask", &[json!(input)], is_ok)
    }
    fn send_to_backlog(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        self.ask("sendToBacklog", &[json!(task_id)], |_| ())
    }
    fn archive_task(&self, task_id: &str) {
        self.0.note(json!(["archived", task_id]));
    }
    fn update_attachment_count(&self, task_id: &str, delta: i32) {
        self.0.note(json!(["count", task_id, delta]));
    }
    fn refresh(&self) -> Running<()> {
        let refreshed = self.ask("refresh", &[], |_| ());
        let scene = Rc::clone(&self.0);
        start(move |work| Host::spawn(&*scene, work), async {
            drop(refreshed.await)
        })
    }
    fn is_move_confirm_pending(&self) -> bool {
        self.0.asks_before_move.get()
    }
    fn open_column_manager(&self, swimlane_id: &str) {
        self.0.note(json!(["column manager", swimlane_id]));
    }
    fn use_live_task_title(&self, task_id: &str) -> Option<String> {
        (task_id == "renamed").then(|| "The new title".to_owned())
    }
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

/// The step that says which sessions there are, and with a second value what they do.
pub fn put_sessions(stage: &Stage, values: &[Value]) {
    let sessions: Vec<Session> = read(&values[0]);
    let sessions: Vec<_> = sessions.into_iter().map(Shared::new).collect();
    let known = |name: &str| values.get(1).and_then(|known| known.get(name)).cloned();
    let activity = known("activity").unwrap_or_else(|| json!({}));
    let progress = known("progress").unwrap_or_else(|| json!({}));
    let usage: IndexMap<String, SessionUsage> =
        known("usage").map(|usage| read(&usage)).unwrap_or_default();
    let usage = usage
        .into_iter()
        .map(|(id, usage)| (id, Shared::new(usage)));
    stage.fake.app.replica.set(|state| {
        state.session_by_task_id = build_session_by_task_id(&sessions);
        state.sessions = Shared::new(sessions);
        state.session_activity = Shared::new(read(&activity));
        state.spawn_progress = Shared::new(read(&progress));
        state.session_usage = Shared::new(usage.collect());
    });
}

/// The moment the scenes of a component start at.
const NOW: i64 = 1_792_519_200_000;

/// Calls a function of the hook by its name.
pub type Act = Rc<dyn Fn(&str, &[Value])>;

/// What a `read` writes down, and the functions of the hook.
pub type Drawing = (Rc<dyn Fn() -> Value>, Act);

/// A hook of a scene.
#[derive(Clone, Copy)]
pub struct Played {
    /// Draws the hook. What comes back gives what a `read` writes down, and calls the hook's functions.
    pub hook: fn(&Value, &Stage) -> Drawing,
    /// Steps that only this hook knows.
    pub step: fn(&Stage, &str, &[Value]),
    /// The window it is in.
    pub host: fn(&Stage) -> TaskDetailHost,
}

/// A component of a scene.
#[derive(Clone, Copy)]
pub struct Shown {
    pub view: fn(&Value) -> Element,
    /// Steps that only this component knows.
    pub step: fn(&Stage, &str, &[Value]),
}

#[derive(Clone, Copy)]
pub enum Subject {
    Hook(Played),
    Component(Shown),
}

/// The app of a scene.
#[derive(Clone)]
pub struct Stage {
    pub scene: Rc<Scene>,
    pub fake: Rc<FakeApp>,
}

impl Stage {
    pub fn new() -> Self {
        let scene = Rc::new(Scene::default());
        let core = Core::new(SceneCore(Rc::clone(&scene)));
        let fake = Rc::new(FakeApp::around(scene.clone(), core, scene.clone()));
        let project: Project = serde_json::from_value(json!({
            "id": "p1", "name": "p1", "path": "/mock/project", "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": null, "position": 0,
            "last_opened": "2026-04-30T00:00:00Z", "created_at": "2026-04-30T00:00:00Z",
        }))
        .unwrap();
        fake.app
            .projects
            .set(|projects| projects.current_project = Some(Shared::new(project)));
        Self { scene, fake }
    }

    /// Starts the clock a component's scene has, and writes down what the stand-ins are told.
    pub fn listen(&self) {
        let scene = &self.scene;
        let hears = Rc::clone(scene);
        self.fake.window.now.set(NOW);
        let elsewhere = &self.fake.elsewhere;
        elsewhere
            .note
            .replace(Some(Rc::new(move |line| hears.note(line))));
        self.listen_to_opened_tasks();
    }

    pub fn listen_to_opened_tasks(&self) {
        let hears = Rc::clone(&self.scene);
        let opened =
            move |project: &str, task: &str| hears.note(json!(["opened task", project, task]));
        self.fake.window.opened.replace(Some(Rc::new(opened)));
    }

    /// The toasts on screen, as the recorder reads them.
    pub fn toasts(&self) -> Value {
        let toasts = self.fake.toasts.get();
        let toasts = toasts.toasts.iter();
        let toasts = toasts
            .map(|toast| json!({ "message": toast.message, "reported": toast.reported, "title": toast.title, "variant": toast.variant }));
        toasts.collect()
    }

    /// The same, with what a click on one does.
    pub fn toasts_in_full(&self) -> Value {
        let shown = self.fake.toasts.get();
        let toasts = shown.toasts.iter().map(|toast| {
            json!({
                "message": toast.message,
                "opens": toast.on_open.is_some(),
                "reported": toast.reported,
                "title": toast.title,
                "variant": toast.variant,
            })
        });
        toasts.collect()
    }
}

pub type Drawn = Rc<RefCell<Option<Drawing>>>;

#[derive(Clone)]
pub struct RootProps {
    pub stage: Stage,
    pub outside: Rc<dyn Outside>,
    pub subject: Subject,
    pub drawn: Drawn,
    pub signals: Rc<Cell<Option<Signals>>>,
}

#[derive(Clone, Copy)]
pub struct Signals {
    pub props: Signal<Option<Value>>,
    pub host: Signal<TaskDetailHost>,
}

pub fn root(given: RootProps) -> Element {
    let fake = given.stage.fake.clone();
    use_task_detail_app_provider(|| fake.app.clone());
    use_outside_provider(|| given.outside.clone());
    use_core_provider(|| fake.app.core.clone());
    use_context_provider(|| GitWorkStates::new(fake.window.clone(), given.stage.scene.clone()));
    let base_refs = use_context_provider(|| BaseRefs::new(fake.window.clone()));
    use_context_provider(|| BranchSettingsPage {
        window: fake.window.clone(),
        branches: Rc::new(GitBranches::new(
            fake.window.clone(),
            fake.window.clone(),
            fake.window.clone(),
        )),
        probes: ProjectProbes::new(
            fake.window.clone(),
            fake.window.clone(),
            fake.window.clone(),
        ),
        base_refs,
    });
    use_pop_out_app_provider(quiet_app::quiet_app);
    use_context_provider(|| given.stage.scene.clone());
    use_context_provider(|| fake.veil.clone());
    use_context_provider(|| fake.elsewhere.panes());
    let host = use_signal(|| match given.subject {
        Subject::Hook(played) => (played.host)(&given.stage),
        Subject::Component(_) => host(&given.stage.scene),
    });
    let props = use_signal(|| None::<Value>);
    given.signals.set(Some(Signals { props, host }));
    use_context_provider(|| given.clone());
    rsx! {
        TaskDetailHostProvider { value: host(),
            ErrorBoundary { handle_error: |_| rsx! { p { "failed" } },
                if let Some(props) = props() {
                    Draws { with: props }
                }
            }
        }
    }
}

#[component]
fn Draws(with: Value) -> Element {
    let given = use_context::<RootProps>();
    match given.subject {
        Subject::Hook(played) => {
            given
                .drawn
                .replace(Some((played.hook)(&with, &given.stage)));
            rsx! {}
        }
        Subject::Component(shown) => (shown.view)(&with),
    }
}

/// The window's host of a scene, for a component that gives its own.
pub fn scene_host() -> TaskDetailHost {
    host(&use_context::<Rc<Scene>>())
}

pub fn host(scene: &Rc<Scene>) -> TaskDetailHost {
    TaskDetailHost {
        project_id: "p1".to_owned(),
        project_path: "/mock/project".to_owned(),
        default_agent: None,
        swimlanes: Rows::default(),
        boards: Vec::new(),
        shortcuts: Shared::new(Vec::new()),
        config: Rc::new(TaskDetailBundleConfig {
            label_colors: IndexMap::new(),
            default_base_branch: "main".to_owned(),
            worktrees_enabled: true,
            agent_execution: IndexMap::new(),
            browser_enabled: true,
        }),
        shortcuts_suppressed: false,
        can_open_conversation: true,
        has_column_manager: false,
        actions: Rc::new(SceneActions(Rc::clone(scene))),
    }
}

pub fn change_host(scene: &Scene, host: &mut TaskDetailHost, change: &Value) {
    for (name, value) in change.as_object().unwrap() {
        match name.as_str() {
            "projectId" => host.project_id = read(value),
            "swimlanes" => host.swimlanes = rows(read::<Vec<Swimlane>>(value)).into(),
            "asksBeforeMove" => scene.asks_before_move.set(read(value)),
            other => unreachable!("{other}"),
        }
    }
}
