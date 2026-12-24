//! Plays the recorded steps of a hook. `fixtures/record/scene.ts` says what each one does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Failure;
use kangentic_port_fixtures::load;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    Project, Task, TaskDetailBundleConfig, TaskMoveInput, TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_helpers_board::open::{self, TimedToastInput};
use kangentic_ui_helpers_text::page::{TimerId, Timers};
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Rows, Running, Shared, Subscription, start};
use kangentic_ui_stores_board::screen::{SESSIONS, show_store};
use kangentic_ui_task_detail::app::{TaskDetailPage, use_task_detail_app_provider};
use kangentic_ui_task_detail::task_detail_host::TaskDetailActions;
use kangentic_ui_task_detail::{TaskDetailHost, TaskDetailHostProvider};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tracing::{Level, Metadata, Subscriber, span};

use crate::shared::{FakeApp, Host, call_line, sorted};

type Outcome = Rc<RefCell<Option<Result<Value, Failure>>>>;

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

/// The page and the core of a scene. Nothing in it moves by itself.
#[derive(Default)]
pub struct Scene {
    /// Shared with [`Log`], which has to be `Sync`.
    lines: Arc<Mutex<Vec<Value>>>,
    now: Cell<f64>,
    next_id: Cell<TimerId>,
    timers: RefCell<Vec<Timer>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    calls: RefCell<Vec<(Value, Outcome)>>,
}

impl Scene {
    pub fn note(&self, line: Value) {
        self.lines.lock().unwrap().push(sorted(line));
    }

    fn take_lines(&self) -> Vec<Value> {
        std::mem::take(&mut self.lines.lock().unwrap())
    }

    fn settle_call(&self, name: &Value, outcome: Result<Value, Failure>) {
        let mut calls = self.calls.borrow_mut();
        let waits = calls.iter().position(|(waits, _)| waits == name);
        let (_, call) = calls.remove(waits.unwrap());
        call.replace(Some(outcome));
    }

    fn work(&self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut work = self.work.take();
        work.retain_mut(|work| work.as_mut().poll(&mut context).is_pending());
        self.work.borrow_mut().splice(0..0, work);
    }

    fn next_due(&self, end: f64) -> Option<Timer> {
        let mut timers = self.timers.borrow_mut();
        timers.sort_by(|left, right| left.at.total_cmp(&right.at).then(left.id.cmp(&right.id)));
        let is_due = timers.first().is_some_and(|timer| timer.at <= end);
        is_due.then(|| timers.remove(0))
    }
}

/// Writes down that something was logged, without its words: `["warning"]` or `["error"]`.
struct Log(Arc<Mutex<Vec<Value>>>);

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= Level::WARN && metadata.target().starts_with("kangentic")
    }

    fn event(&self, event: &tracing::Event<'_>) {
        let is_error = *event.metadata().level() == Level::ERROR;
        let line = json!([if is_error { "error" } else { "warning" }]);
        self.0.lock().unwrap().push(line);
    }

    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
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
        self.timers.borrow_mut().retain(|waiting| waiting.id != timer);
    }
}

impl TaskDetailPage for Scene {
    fn write_clipboard(&self, text: &str) {
        self.note(json!(["copied", text]));
    }

    fn refit_terminals(&self) {
        self.note(json!(["sent", "terminal-panel-resize"]));
    }
}

/// Writes a call down, and answers when a step says so.
struct SceneCore(Rc<Scene>);

impl CoreLink for SceneCore {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let line = call_line(name, &params);
        let outcome = Outcome::default();
        self.0
            .calls
            .borrow_mut()
            .push((line[1].clone(), Rc::clone(&outcome)));
        self.0.note(line.into());
        Box::pin(std::future::poll_fn(move |_| {
            outcome
                .take()
                .map_or(std::task::Poll::Pending, std::task::Poll::Ready)
        }))
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// What the components of `ui-common` ask, answered as the app does.
struct SceneOutside(Toasts);

impl Outside for SceneOutside {
    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        self.0.add_toast(NewToast::timed(
            match toast.variant {
                open::ToastVariant::Warning => ToastVariant::Warning,
                _ => ToastVariant::Info,
            },
            toast.title,
            message,
        ));
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

/// The functions of the host. A scene uses only the count of the files.
struct SceneActions(Rc<Scene>);

fn done<Outcome: 'static>(outcome: Outcome) -> Running<Outcome> {
    start(|_| (), std::future::ready(outcome))
}

fn unused<Outcome: 'static>() -> Running<Result<Outcome, CaughtError>> {
    done(Err(CaughtError::default()))
}

impl TaskDetailActions for SceneActions {
    fn update_task(&self, _: TaskUpdateInput) -> Running<Result<Shared<Task>, CaughtError>> {
        unused()
    }
    fn delete_task(&self, _: &str) -> Running<Result<(), CaughtError>> {
        unused()
    }
    fn move_task(&self, _: TaskMoveInput, _: bool) -> Running<Result<bool, CaughtError>> {
        unused()
    }
    fn unarchive_task(&self, _: TaskUnarchiveInput) -> Running<Result<bool, CaughtError>> {
        unused()
    }
    fn send_to_backlog(&self, _: &str) -> Running<Result<(), CaughtError>> {
        unused()
    }
    fn archive_task(&self, _: &str) {}
    fn update_attachment_count(&self, task_id: &str, delta: i32) {
        self.0.note(json!(["count", task_id, delta]));
    }
    fn refresh(&self) -> Running<()> {
        done(())
    }
    fn is_move_confirm_pending(&self) -> bool {
        false
    }
    fn open_column_manager(&self, _: &str) {}
    fn use_live_task_title(&self, _: &str) -> Option<String> {
        None
    }
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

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
}

/// The app of a scene.
#[derive(Clone)]
pub struct Stage {
    pub scene: Rc<Scene>,
    pub fake: Rc<FakeApp>,
}

impl Stage {
    /// The toasts on screen, as the recorder reads them.
    pub fn toasts(&self) -> Value {
        let toasts = self.fake.toasts.get();
        let toasts = toasts.toasts.iter();
        let toasts = toasts
            .map(|toast| json!({ "message": toast.message, "title": toast.title, "variant": toast.variant }));
        toasts.collect()
    }
}

type Drawn = Rc<RefCell<Option<Drawing>>>;

#[derive(Clone)]
struct RootProps {
    stage: Stage,
    played: Played,
    drawn: Drawn,
    signals: Rc<Cell<Option<Signals>>>,
}

#[derive(Clone, Copy)]
struct Signals {
    props: Signal<Option<Value>>,
    host: Signal<TaskDetailHost>,
}

fn root(given: RootProps) -> Element {
    let fake = given.stage.fake.clone();
    use_task_detail_app_provider(|| fake.app.clone());
    use_outside_provider(|| Rc::new(SceneOutside(fake.toasts.clone())));
    let host = use_signal(|| host(&given.stage.scene));
    let props = use_signal(|| None::<Value>);
    given.signals.set(Some(Signals { props, host }));
    use_context_provider(|| given.clone());
    rsx! {
        TaskDetailHostProvider { value: host(),
            if let Some(props) = props() {
                Draws { with: props }
            }
        }
    }
}

#[component]
fn Draws(with: Value) -> Element {
    let given = use_context::<RootProps>();
    let drawn = (given.played.hook)(&with, &given.stage);
    given.drawn.replace(Some(drawn));
    rsx! {}
}

pub fn host(scene: &Rc<Scene>) -> TaskDetailHost {
    TaskDetailHost {
        project_id: "p1".to_owned(),
        project_path: "/mock/project".to_owned(),
        default_agent: None,
        swimlanes: Rows::default(),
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

fn change_host(host: &mut TaskDetailHost, change: &Value) {
    for (name, value) in change.as_object().unwrap() {
        match name.as_str() {
            "projectId" => host.project_id = read(value),
            other => unreachable!("{other}"),
        }
    }
}

struct Stand {
    dom: VirtualDom,
    stage: Stage,
    drawn: Drawn,
    signals: Signals,
    played: Played,
    _shown: Subscription,
}

impl Stand {
    fn new(played: Played) -> Self {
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
        let stage = Stage { scene, fake };
        let (drawn, signals) = (Drawn::default(), Rc::new(Cell::new(None)));
        let mut dom = VirtualDom::new_with_props(
            root,
            RootProps {
                stage: stage.clone(),
                played,
                drawn: drawn.clone(),
                signals: signals.clone(),
            },
        );
        let shown = dom.in_scope(ScopeId::ROOT, || {
            show_store(stage.fake.app.replica.store(), &SESSIONS)
        });
        dom.rebuild_in_place();
        let signals = signals.get().unwrap();
        Self {
            dom,
            stage,
            drawn,
            signals,
            played,
            _shown: shown,
        }
    }

    /// Lets everything go on that can.
    fn settle(&mut self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..8 {
            self.stage.scene.work();
            while std::pin::pin!(self.dom.wait_for_work())
                .poll(&mut context)
                .is_ready()
            {
                self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
            }
        }
    }

    fn wait(&mut self, milliseconds: f64) {
        let scene = Rc::clone(&self.stage.scene);
        let end = scene.now.get() + milliseconds;
        while let Some(timer) = scene.next_due(end) {
            scene.now.set(timer.at);
            // Outside of every component, as the browser's.
            (timer.run)();
            self.settle();
        }
        scene.now.set(end);
    }

    fn step(&mut self, step: &[Value]) {
        let scene = Rc::clone(&self.stage.scene);
        let (name, values) = (step[0].as_str().unwrap(), &step[1..]);
        let Signals { mut props, mut host } = self.signals;
        match name {
            "wait" => self.wait(values[0].as_f64().unwrap()),
            "answer" => scene.settle_call(&values[0], Ok(values.get(1).cloned().unwrap_or_default())),
            "fail" => scene.settle_call(
                &values[0],
                Err(Failure::new("Error", values[1].as_str().unwrap())),
            ),
            "draw" => self
                .dom
                .in_scope(ScopeId::ROOT, || props.set(Some(values[0].clone()))),
            "gone" => self.dom.in_scope(ScopeId::ROOT, || props.set(None)),
            "host" => self
                .dom
                .in_scope(ScopeId::ROOT, || change_host(&mut host.write(), &values[0])),
            "read" => {
                let (view, _) = self.drawn.borrow().clone().unwrap();
                let view = self.dom.in_scope(ScopeId::ROOT, || view());
                scene.note(json!([view]));
            }
            "do" => {
                let (_, act) = self.drawn.borrow().clone().unwrap();
                self.dom
                    .in_scope(ScopeId::ROOT, || act(values[0].as_str().unwrap(), &values[1..]));
            }
            other => (self.played.step)(&self.stage, other, values),
        }
        self.settle();
    }
}

/// Plays every scene of a recording, and compares what was written down in each step.
pub fn check(fixture: &str, played: Played) {
    for (index, case) in load(env!("CARGO_MANIFEST_DIR"), fixture).iter().enumerate() {
        let steps: Vec<Vec<Value>> = case.argument(0);
        println!("{fixture} case {index}");
        let mut stand = Stand::new(played);
        let log = Log(Arc::clone(&stand.stage.scene.lines));
        let answers: Vec<Value> = tracing::subscriber::with_default(log, || {
            let answers = steps.iter().map(|step| {
                stand.step(step);
                stand.stage.scene.take_lines().into()
            });
            answers.collect()
        });
        case.assert_returns(&answers);
    }
}
