//! Plays recorded steps on the port. `fixtures/record/scene.ts` says what each one does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_artifact_viewer::bridge::messages::browser::{OnPaneCloseRequest, OnPaneOpenRequest};
use kangentic_artifact_viewer::bridge::messages::git::OnDiffChanged;
use kangentic_artifact_viewer::bridge::messages::sessions::{
    OnCommandTerminalHistoryChanged, OnExit, OnRemoved,
};
use kangentic_core_link::Failure;
use kangentic_shared_types::{AppConfig, BrowserCrashKind, Number, Session};
use kangentic_ui_command_terminal::command_terminal_page::{
    CommandTerminalMemory, CommandTerminalPage, use_command_terminal_page_provider,
};
use kangentic_ui_helpers_board::page::Clock;
use kangentic_ui_helpers_board::terminal_grid_registry::TerminalTrace;
use kangentic_ui_helpers_text::page::{Microtasks, TimerId, Timers};
use kangentic_ui_helpers_text::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_helpers_text::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_kit::link::Answer;
use kangentic_ui_stores_board::pop_out::app::Pushes;
use kangentic_ui_stores_board::sessions::{TransientSessionEntry, build_session_by_task_id, transient_key};
use kangentic_ui_stores_board::{Ids, Shared, Subscription};
use kangentic_ui_windows::WindowManagers;
use kangentic_ui_windows::terminal::browser::BrowserWindow;
use kangentic_ui_windows::terminal::manager_resize_gate::{
    GateEvent, GatePage, GatePointer, ManagerResizeGate,
};
use kangentic_ui_windows::terminal::resize_coalescer::WindowTerminalResizes;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::shared::others::StandIns;
use crate::shared::{Ground, NoViews, Outside, fake_page, plain, project};

pub type Step = Vec<Value>;
type Outcome = Rc<RefCell<Option<Result<Value, Failure>>>>;
type Listener = (TimerId, &'static str, Rc<dyn Fn(Value)>);

/// The pushes, and their parameters in their order.
const PUSHES: [(&str, &str, &[&str]); 6] = [
    (
        OnRemoved::METHOD,
        OnRemoved::CHANNEL,
        &["sessionId", "session", "projectId"],
    ),
    (OnDiffChanged::METHOD, OnDiffChanged::CHANNEL, &["worktreePath"]),
    (
        OnExit::METHOD,
        OnExit::CHANNEL,
        &["sessionId", "exitCode", "projectId", "intentional"],
    ),
    (
        OnPaneOpenRequest::METHOD,
        OnPaneOpenRequest::CHANNEL,
        &["projectId", "taskId", "purpose"],
    ),
    (
        OnPaneCloseRequest::METHOD,
        OnPaneCloseRequest::CHANNEL,
        &["projectId", "taskIds"],
    ),
    (
        OnCommandTerminalHistoryChanged::METHOD,
        OnCommandTerminalHistoryChanged::CHANNEL,
        &["projectId"],
    ),
];

/// The value a step has at this place. One that is not there is `null`.
pub fn read<T: DeserializeOwned>(values: &[Value], index: usize) -> T {
    let value = values.get(index).cloned().unwrap_or_default();
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{index} of {values:?}: {error}"))
}

struct Awake;
impl Wake for Awake {
    fn wake(self: Arc<Self>) {}
}

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

/// The page and the main process of a scene. Nothing in it moves by itself.
#[derive(Default)]
pub struct Scene {
    lines: RefCell<Vec<Value>>,
    now: Cell<f64>,
    last_id: Cell<TimerId>,
    timers: RefCell<Vec<Timer>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    calls: RefCell<Vec<(&'static str, Outcome)>>,
    pushes: Rc<RefCell<Vec<Listener>>>,
    /// What each part said last.
    said: RefCell<IndexMap<String, Value>>,
}

impl Scene {
    pub fn note(&self, line: Value) {
        self.lines.borrow_mut().push(plain(line));
    }

    fn id(&self) -> TimerId {
        self.last_id.set(self.last_id.get() + 1);
        self.last_id.get()
    }

    /// Writes a part down when it changed.
    fn say(&self, name: &str, value: Value) {
        if self.said.borrow().get(name) != Some(&value) {
            self.said.borrow_mut().insert(name.to_owned(), value.clone());
            self.note(json!([name, value]));
        }
    }

    fn settle_call(&self, method: &str, outcome: Result<Value, Failure>) {
        let mut calls = self.calls.borrow_mut();
        let place = calls.iter().position(|(waits, _)| *waits == method);
        let (_, waits) = calls.remove(place.unwrap_or_else(|| panic!("nothing waits for {method}")));
        waits.replace(Some(outcome));
    }

    fn push(&self, method: &str, values: &[Value]) {
        let push = PUSHES.iter().find(|(name, ..)| *name == method);
        let (_, channel, names) = push.expect("a known push");
        let names = names.iter().map(|name| (*name).to_owned());
        let push: Map<String, Value> = names.zip(values.iter().cloned()).collect();
        let listeners = self.pushes.borrow().clone();
        for (_, _, hear) in listeners.iter().filter(|(_, hears, _)| hears == channel) {
            hear(push.clone().into());
        }
    }

    fn work(&self) {
        let waker = Waker::from(Arc::new(Awake));
        let mut work = self.work.take();
        work.retain_mut(|work| work.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
        self.work.borrow_mut().splice(0..0, work);
    }
}

impl Timers for Scene {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let (id, at) = (self.id(), self.now.get() + delay_ms);
        self.timers.borrow_mut().push(Timer { id, at, run });
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers.borrow_mut().retain(|waiting| waiting.id != timer);
    }
}

impl Clock for Scene {
    fn now(&self) -> i64 {
        Outside::now(self)
    }
}

impl Microtasks for Scene {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        self.work.borrow_mut().push(Box::pin(async move { run() }));
    }
}

impl GatePage for Scene {
    fn listen(&self, _: GateEvent, _: Box<dyn Fn(Option<GatePointer>)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn resize_terminals(&self) {
        self.note(json!(["resize terminals"]));
    }
}

impl Pushes for Scene {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let (id, pushes) = (self.id(), Rc::clone(&self.pushes));
        pushes.borrow_mut().push((id, channel, listener.into()));
        Subscription::new(move || pushes.borrow_mut().retain(|(known, ..)| *known != id))
    }
}

impl Outside for Scene {
    fn call(&self, method: &'static str, arguments: Vec<Value>) -> Answer {
        let line = [json!("call"), json!(method)].into_iter().chain(arguments);
        self.note(line.collect());
        let outcome = Outcome::default();
        self.calls.borrow_mut().push((method, Rc::clone(&outcome)));
        Box::pin(std::future::poll_fn(move |_| {
            outcome.take().map_or(Poll::Pending, Poll::Ready)
        }))
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    #[expect(clippy::cast_possible_truncation, reason = "a scene waits whole milliseconds")]
    fn now(&self) -> i64 {
        self.now.get() as i64
    }

    fn report(&self, area: &'static str, operation: &'static str) {
        self.note(json!(["report", area, operation]));
    }

    fn note(&self, line: Value) {
        Self::note(self, line);
    }
}

/// What a scene starts from, and what a `state` step changes.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct World {
    #[serde(deserialize_with = "given")]
    project: Option<Option<String>>,
    sessions: Option<Vec<Session>>,
    pairs: Option<Vec<Pair>>,
    open: Option<Vec<String>>,
    held: Option<Vec<String>>,
    guests: Option<Vec<String>>,
    offscreen: Option<Vec<String>>,
    crashed: Option<Vec<(String, BrowserCrashKind)>>,
    changes: Option<Vec<String>>,
    shell: Option<Vec<String>>,
    ratio: Option<IndexMap<String, Number>>,
    is_visible: Option<bool>,
    popped_out: Option<Vec<String>>,
    config: Option<Value>,
    updates: Option<Updates>,
    usage_page: Option<bool>,
}

/// Tells `null` from a value that is not there.
fn given<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(source: D) -> Result<Option<T>, D::Error> {
    T::deserialize(source).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    project_id: String,
    slot: String,
    session_id: String,
    branch: Option<String>,
}

impl Pair {
    pub fn keyed(self) -> (String, Shared<TransientSessionEntry>) {
        let key = transient_key(&self.project_id, &self.slot);
        let entry = TransientSessionEntry {
            project_id: self.project_id,
            slot: self.slot,
            session_id: self.session_id,
            branch: self.branch,
        };
        (key, Shared::new(entry))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Updates {
    launch_checked: Option<bool>,
    landing: Option<bool>,
    page_open: Option<bool>,
}

/// The settings with some of them changed.
fn merged(config: &AppConfig, change: &Value) -> Shared<AppConfig> {
    let mut whole = serde_json::to_value(config).unwrap();
    let change = change.as_object().unwrap().clone();
    whole.as_object_mut().unwrap().extend(change);
    Shared::new(serde_json::from_value(whole).unwrap())
}

fn change(page: &CommandTerminalPage, world: World) {
    if let Some(id) = &world.project {
        page.projects
            .set(|state| state.current_project = id.as_deref().map(project));
    }
    page.sessions.set(|state| {
        let put = |ids: &mut Ids, value: Option<Vec<String>>| {
            if let Some(value) = value {
                *ids = Shared::new(value.into_iter().collect());
            }
        };
        if let Some(sessions) = world.sessions {
            let sessions: Vec<_> = sessions.into_iter().map(Shared::new).collect();
            state.session_by_task_id = build_session_by_task_id(&sessions);
            state.sessions = Shared::new(sessions);
        }
        if let Some(pairs) = world.pairs {
            state.transient_sessions = Shared::new(pairs.into_iter().map(Pair::keyed).collect());
        }
        put(&mut state.browser_open_tasks, world.open);
        put(&mut state.browser_held_tasks, world.held);
        put(&mut state.browser_offscreen_tasks, world.offscreen);
        put(&mut state.changes_open_tasks, world.changes);
        put(&mut state.shell_open_entities, world.shell);
        if let Some(guests) = world.guests {
            state.browser_guest_tasks = Shared::new(guests.into_iter().map(|id| (id, 1)).collect());
        }
        if let Some(crashed) = world.crashed {
            state.browser_crashed_tasks = Shared::new(crashed.into_iter().collect());
        }
        if let Some(ratio) = world.ratio {
            state.divider_ratio = Shared::new(ratio);
        }
        if let Some(is_visible) = world.is_visible {
            state.command_bar_visible = is_visible;
        }
    });
    if let Some(open) = world.popped_out {
        page.windows.pop_outs.set(|state| state.set_open(open));
    }
    if let Some(config) = world.config {
        page.configs.set(|state| {
            state.config = merged(&state.config, &config);
            state.global_config = merged(&state.global_config, &config);
        });
    }
    if let Some(updates) = world.updates {
        page.pages.updater.set(|state| {
            state.launch_checked = updates.launch_checked.unwrap_or(state.launch_checked);
            state.landing = updates.landing.unwrap_or(state.landing);
            state.page_open = updates.page_open.unwrap_or(state.page_open);
        });
    }
    if let Some(is_open) = world.usage_page {
        page.pages.usage.set(|state| state.stats_open = is_open);
    }
}

/// The parts a scene shows.
fn parts(page: &CommandTerminalPage) -> Vec<(&'static str, Value)> {
    let state = page.sessions.get();
    let configs = page.configs.get();
    let pairs = state.transient_sessions.values();
    let pairs = pairs.map(|pair| json!([pair.slot, pair.session_id, pair.branch]));
    let sessions = state.sessions.iter().map(|session| json!(session.id));
    let layer = page.windows.layers.command.get();
    let windows = layer.windows.values();
    let windows = windows.map(|window| json!([window.id, window.anchor]));
    let resumes = state.pending_command_terminal_resumes.iter();
    let resumes = resumes.map(|(key, asked)| (key.clone(), json!(asked.agent_session_id)));
    vec![
        ("open", json!(*state.browser_open_tasks)),
        ("held", json!(*state.browser_held_tasks)),
        ("changes", json!(*state.changes_open_tasks)),
        ("shell", json!(*state.shell_open_entities)),
        ("ratio", json!(*state.divider_ratio)),
        ("refreshes", json!(*state.browser_url_refresh_tokens)),
        ("pairs", pairs.collect()),
        ("sessions", sessions.collect()),
        ("opening", json!(state.command_bar_opening)),
        ("isVisible", json!(state.command_bar_visible)),
        ("opens", json!(state.pending_open_command_terminal)),
        ("hides", json!(state.command_bar_hide_nonce)),
        ("rail", json!(configs.config.command_terminal_rail)),
        (
            "openProject",
            json!(configs.global_config.command_terminal_open_project_id),
        ),
        ("windows", windows.collect()),
        ("focused", json!(layer.focused_window_id)),
        ("expanded", json!(layer.expanded_window_id)),
        ("resumes", resumes.collect::<Map<String, Value>>().into()),
        ("prompts", json!(*state.pending_command_terminal_prompts)),
    ]
}

/// What a hook gives, as a line shows it. A hook also keeps here what a `use` step calls.
#[derive(Clone, Default)]
pub struct Given {
    pub scene: Rc<Scene>,
    pub shows: Rc<RefCell<Value>>,
    pub uses: Rc<RefCell<Option<Use>>>,
}

type Use = Rc<dyn Fn(&str, &[Value])>;

/// Calls a hook by its name with the values of a step.
pub type UseHook = fn(&str, &[Value], &Given);

#[derive(Clone)]
struct Mount {
    page: CommandTerminalPage,
    name: String,
    values: Rc<RefCell<Vec<Value>>>,
    given: Given,
    call: UseHook,
}

fn mounted() -> Element {
    let mount = use_context::<Mount>();
    use_command_terminal_page_provider(|| mount.page.clone());
    let values = mount.values.borrow().clone();
    (mount.call)(&mount.name, &values, &mount.given);
    VNode::empty()
}

struct Mounted {
    mount: Mount,
    dom: VirtualDom,
}

/// An app in a scene, and the hooks that are mounted in it.
pub struct Play {
    pub scene: Rc<Scene>,
    pub page: CommandTerminalPage,
    mounts: RefCell<IndexMap<String, Mounted>>,
    call: UseHook,
}

impl Play {
    pub fn new(world: Value, call: UseHook) -> Self {
        let scene = Rc::new(Scene::default());
        let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&scene) as _));
        let gate = ManagerResizeGate::new(
            Rc::clone(&scene) as _,
            Rc::clone(&scene) as _,
            Rc::clone(&scene) as _,
            Rc::clone(&trace),
        );
        let frames = Rc::new(BrowserWindow);
        let find_bars = TerminalFindRegistry::default();
        let others = StandIns::new(Rc::clone(&scene) as _, find_bars.clone(), Rc::new(|_, _| true));
        let page = fake_page(Ground {
            outside: Rc::clone(&scene) as _,
            pushes: Rc::clone(&scene) as _,
            timers: Rc::clone(&scene) as _,
            resizes: WindowTerminalResizes::new(gate, Rc::clone(&scene) as _, Rc::clone(&scene) as _),
            layouts: TerminalLayouts::new(Rc::clone(&scene) as _, frames, trace, Box::new(|| false)),
            layers: WindowManagers::default(),
            views: Rc::new(NoViews),
            memory: CommandTerminalMemory::default(),
            others: Rc::new(others),
            find_bars,
        });
        change(&page, serde_json::from_value(world).unwrap());
        Self {
            scene,
            page,
            mounts: RefCell::default(),
            call,
        }
    }

    /// Lets everything go on that can.
    fn settle(&self) {
        for _ in 0..8 {
            self.scene.work();
            for mounted in self.mounts.borrow_mut().values_mut() {
                mounted.dom.process_events();
                mounted.dom.render_immediate(&mut NoOpMutations);
            }
        }
    }

    fn wait(&self, milliseconds: f64) {
        let scene = &self.scene;
        let end = scene.now.get() + milliseconds;
        loop {
            let due = {
                let mut timers = scene.timers.borrow_mut();
                timers.sort_by(|left, right| left.at.total_cmp(&right.at).then(left.id.cmp(&right.id)));
                let is_due = timers.first().is_some_and(|timer| timer.at <= end);
                is_due.then(|| timers.remove(0))
            };
            let Some(timer) = due else {
                break;
            };
            scene.now.set(timer.at);
            (timer.run)();
            self.settle();
        }
        scene.now.set(end);
    }

    fn mount(&self, name: String, values: &[Value]) {
        let mount = Mount {
            page: self.page.clone(),
            name: name.clone(),
            values: Rc::new(RefCell::new(values.to_vec())),
            given: Given {
                scene: Rc::clone(&self.scene),
                ..Given::default()
            },
            call: self.call,
        };
        let mut dom = VirtualDom::new(mounted).with_root_context(mount.clone());
        dom.rebuild_in_place();
        self.mounts.borrow_mut().insert(name, Mounted { mount, dom });
    }

    fn look(&self) {
        for (name, value) in parts(&self.page) {
            self.scene.say(name, value);
        }
        for (name, mounted) in self.mounts.borrow().iter() {
            let shows = mounted.mount.given.shows.borrow().clone();
            self.scene.say(&format!("gives {name}"), shows);
        }
    }

    fn step(&self, step: &Step, act: &dyn Fn(&str, &[Value])) {
        let (name, values) = step.split_first().expect("a step starts with its name");
        let first = || read::<String>(values, 0);
        match name.as_str().expect("a name") {
            "wait" => self.wait(read(values, 0)),
            "answer" => self.scene.settle_call(&first(), Ok(values[1].clone())),
            "fail" => {
                let failure = Failure::new("Error", read::<String>(values, 1));
                self.scene.settle_call(&first(), Err(failure));
            }
            "state" => change(&self.page, read(values, 0)),
            "push" => self.scene.push(&first(), &values[1..]),
            "closing" => self.page.windows.closing.mark(),
            "mount" => self.mount(first(), &values[1..]),
            "update" => {
                let mut mounts = self.mounts.borrow_mut();
                let mounted = mounts.get_mut(&first()).expect("a mounted hook");
                mounted.mount.values.replace(values[1..].to_vec());
                mounted.dom.mark_dirty(ScopeId::APP);
            }
            "unmount" => drop(self.mounts.borrow_mut().shift_remove(&first())),
            "use" => {
                let uses = {
                    let mounts = self.mounts.borrow();
                    let uses = mounts[&first()].mount.given.uses.borrow().clone();
                    uses.expect("a hook that gives something to call")
                };
                uses(&read::<String>(values, 1), &values[2..]);
            }
            name => act(name, values),
        }
    }

    /// Gives the lines written down in each step, and in the look after it.
    pub fn play(&self, steps: &[Step], act: impl Fn(&str, &[Value])) -> Vec<Vec<Value>> {
        self.settle();
        self.look();
        let mut left = vec![self.scene.lines.take()];
        for step in steps {
            self.step(step, &act);
            self.settle();
            left.push(self.scene.lines.take());
            self.look();
            left.push(self.scene.lines.take());
        }
        left
    }
}
