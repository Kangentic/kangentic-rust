//! Plays recorded steps on the port. `play` in `fixtures/record/page.ts` says what each one does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Wake, Waker};

use futures_util::future::LocalBoxFuture;
use jiff::tz::TimeZone;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::Locale;
use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::input::{Handler, InputEvent, InputKind, InputPage, InputTarget};
use kangentic_ui_hooks::window::{Answer, HooksWindow, WindowFocus};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastStay};
use kangentic_ui_utils_board::input::keybindings::{ComboEvent, PointerEventKind, PointerInput};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_text::page::{Frames, Microtasks, TimerId, Timers};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tracing::{Event, Metadata, Subscriber, span};

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

type Outcome = Rc<RefCell<Option<Result<Value, CaughtError>>>>;
type Listeners = Rc<RefCell<Vec<(TimerId, Rc<dyn Fn()>)>>>;
type Hear = Rc<dyn Fn(&Value)>;
type Push = (TimerId, String, Hear);
type Pushes = Rc<RefCell<Vec<Push>>>;

/// Who listens to keys and buttons.
struct InputListener {
    id: TimerId,
    target: InputTarget,
    kind: InputKind,
    first: bool,
    run: Handler,
}

/// A key or a button of a scene. The fields are those of the page.
struct SentEvent<'a> {
    window: &'a FakeWindow,
    input: SentInput,
    is_repeat: bool,
    is_stopped: Cell<bool>,
}

enum SentInput {
    Key(ComboKeyState),
    Pointer(PointerInput),
}

impl InputEvent for SentEvent<'_> {
    fn input(&self) -> ComboEvent<'_> {
        match &self.input {
            SentInput::Key(key) => ComboEvent::Key(key),
            SentInput::Pointer(pointer) => ComboEvent::Pointer(pointer),
        }
    }
    fn is_repeat(&self) -> bool {
        self.is_repeat
    }
    fn time_stamp(&self) -> f64 {
        self.window.now.get()
    }
    fn prevent_default(&self) {
        self.window.note(json!(["prevented"]));
    }
    fn stop_propagation(&self) {
        self.is_stopped.set(true);
        self.window.note(json!(["stopped"]));
    }
    fn page_event(&self) -> Option<&web_sys::Event> {
        None
    }
}

/// What kind of event a handler was given.
pub fn input_kind(event: &dyn InputEvent) -> InputKind {
    match event.input() {
        ComboEvent::Key(_) => InputKind::KeyDown,
        ComboEvent::Pointer(pointer) if pointer.kind == PointerEventKind::Move => {
            InputKind::PointerMove
        }
        ComboEvent::Pointer(_) => InputKind::PointerDown,
    }
}

/// The page and the main process of a scene. Nothing in it moves by itself.
#[derive(Default)]
pub struct FakeWindow {
    lines: RefCell<Vec<Value>>,
    pub project: RefCell<Option<String>>,
    now: Cell<f64>,
    next_id: Cell<TimerId>,
    timers: RefCell<Vec<Timer>>,
    microtasks: RefCell<Vec<Box<dyn FnOnce()>>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    calls: RefCell<Vec<(String, Outcome)>>,
    blur: Listeners,
    focus: Listeners,
    pushes: Pushes,
    inputs: Rc<RefCell<Vec<InputListener>>>,
    /// The groups of the sidebar, and whether each is folded.
    pub groups: RefCell<std::collections::HashMap<String, bool>>,
    /// What a click on the last toast does.
    on_open: RefCell<Option<Callback>>,
}

/// The value with sorted keys, and without the ones that are missing.
pub fn plain(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            members
                .into_iter()
                .map(|(key, member)| (key, plain(member)))
                .collect::<Map<_, _>>()
                .into()
        }
        other => other,
    }
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

/// A project or another id that can be missing.
pub fn maybe_text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

struct Awake;
impl Wake for Awake {
    fn wake(self: Arc<Self>) {}
}

impl FakeWindow {
    pub fn note(&self, line: Value) {
        self.lines.borrow_mut().push(plain(line));
    }

    /// What was written down in this step so far. [`Self::put_lines`] writes it again.
    pub fn take_lines(&self) -> Vec<Value> {
        self.lines.take()
    }

    pub fn put_lines(&self, lines: Vec<Value>) {
        self.lines.borrow_mut().extend(lines);
    }

    /// Hears a push of the main process, by the name of the method that asks for it.
    pub fn follow(&self, name: &str, hear: Hear) -> Subscription {
        let (id, pushes) = (self.id(), Rc::clone(&self.pushes));
        pushes.borrow_mut().push((id, name.to_owned(), hear));
        Subscription::new(move || pushes.borrow_mut().retain(|(known, ..)| *known != id))
    }

    pub fn push(&self, name: &str, value: &Value) {
        let pushes = self.pushes.borrow().clone();
        for (_, _, hear) in pushes.iter().filter(|(_, known, _)| known == name) {
            hear(value);
        }
    }

    /// Sends an event down from the window to the document and up again.
    pub fn send(&self, name: &str, fields: &Value) {
        let kinds = [
            InputKind::KeyDown,
            InputKind::KeyUp,
            InputKind::PointerDown,
            InputKind::PointerMove,
            InputKind::PointerUp,
            InputKind::PointerCancel,
            InputKind::MouseDown,
            InputKind::MouseMove,
            InputKind::MouseUp,
        ];
        let kind = kinds.into_iter().find(|kind| kind.name() == name).unwrap();
        let pointer = |kind| {
            SentInput::Pointer(PointerInput {
                kind,
                button: read(&fields["button"]),
                buttons: read(&fields["buttons"]),
                is_mouse: fields["pointerType"] == "mouse",
            })
        };
        let event = SentEvent {
            window: self,
            input: match kind {
                InputKind::KeyDown | InputKind::KeyUp => SentInput::Key(read(fields)),
                InputKind::PointerDown | InputKind::MouseDown => pointer(PointerEventKind::Down),
                InputKind::PointerMove | InputKind::MouseMove => pointer(PointerEventKind::Move),
                InputKind::PointerUp | InputKind::MouseUp => pointer(PointerEventKind::Up),
                InputKind::PointerCancel => pointer(PointerEventKind::Cancel),
            },
            is_repeat: fields["repeat"] == true,
            is_stopped: Cell::new(false),
        };
        let (window, document) = (InputTarget::Window, InputTarget::Document);
        for (target, first) in [
            (window, true),
            (document, true),
            (document, false),
            (window, false),
        ] {
            if event.is_stopped.get() {
                return;
            }
            let listeners: Vec<_> = {
                let inputs = self.inputs.borrow();
                let hears = |known: &&InputListener| {
                    (known.target, known.kind, known.first) == (target, kind, first)
                };
                inputs
                    .iter()
                    .filter(hears)
                    .map(|known| Rc::clone(&known.run))
                    .collect()
            };
            listeners.into_iter().for_each(|run| run(&event));
        }
    }

    /// Writes down who listens to keys and pointers. The recorder leaves the mouse events out too.
    pub fn note_listeners(&self) {
        let mut names: Vec<String> = self
            .inputs
            .borrow()
            .iter()
            .filter(|known| {
                !matches!(
                    known.kind,
                    InputKind::MouseDown | InputKind::MouseMove | InputKind::MouseUp
                )
            })
            .map(|known| {
                let target = match known.target {
                    InputTarget::Window => "window",
                    InputTarget::Document => "document",
                };
                let first = if known.first { " first" } else { "" };
                format!("{target} {}{first}", known.kind.name())
            })
            .collect();
        names.sort();
        self.note(json!(["listeners", names]));
    }

    fn id(&self) -> TimerId {
        self.next_id.set(self.next_id.get() + 1);
        self.next_id.get()
    }

    /// Sends a message to the main process, which answers when a step says so.
    pub fn call<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        arguments: &[Value],
    ) -> Answer<T> {
        let line: Vec<Value> = [json!("call"), json!(name)]
            .into_iter()
            .chain(arguments.iter().cloned())
            .collect();
        self.note(line.into());
        let outcome = Outcome::default();
        self.calls
            .borrow_mut()
            .push((name.to_owned(), Rc::clone(&outcome)));
        Box::pin(std::future::poll_fn(move |_| match outcome.take() {
            Some(outcome) => std::task::Poll::Ready(outcome.map(|value| read(&value))),
            None => std::task::Poll::Pending,
        }))
    }

    /// Leaves every question so far without an answer.
    pub fn forget_calls(&self) {
        self.calls.take();
    }

    fn settle_call(&self, name: &str, outcome: Result<Value, CaughtError>) {
        let mut calls = self.calls.borrow_mut();
        let place = calls.iter().position(|(waits, _)| waits == name).unwrap();
        calls.remove(place).1.replace(Some(outcome));
    }

    /// Lets everything go on that can.
    fn settle(&self) {
        let waker = Waker::from(Arc::new(Awake));
        for _ in 0..8 {
            let microtasks = self.microtasks.take();
            microtasks.into_iter().for_each(|run| run());
            let mut work = self.work.take();
            work.retain_mut(|work| {
                work.as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            });
            self.work.borrow_mut().extend(work);
        }
    }

    pub fn wait(&self, milliseconds: f64) {
        let end = self.now.get() + milliseconds;
        loop {
            let due = {
                let mut timers = self.timers.borrow_mut();
                timers.sort_by(|left, right| {
                    left.at.total_cmp(&right.at).then(left.id.cmp(&right.id))
                });
                let is_due = timers.first().is_some_and(|timer| timer.at <= end);
                is_due.then(|| timers.remove(0))
            };
            let Some(timer) = due else {
                break;
            };
            self.now.set(timer.at);
            (timer.run)();
            self.settle();
        }
        self.now.set(end);
    }

    pub fn blur(&self) {
        tell(&self.blur);
    }

    pub fn focus(&self) {
        tell(&self.focus);
    }

    /// Clicks on the last toast.
    pub fn click_toast(&self) {
        let on_open = self.on_open.borrow().clone();
        if let Some(on_open) = on_open {
            on_open.run();
        }
    }

    /// Gives what asks for `draw`, which then runs once when everything else of the moment is done.
    pub fn redraws(self: &Rc<Self>, draw: impl Fn() + 'static) -> Rc<dyn Fn()> {
        let (window, draw, waits) = (Rc::clone(self), Rc::new(draw), Rc::new(Cell::new(false)));
        Rc::new(move || {
            if waits.replace(true) {
                return;
            }
            let (draw, waits) = (Rc::clone(&draw), Rc::clone(&waits));
            window.queue_microtask(Box::new(move || {
                waits.set(false);
                draw();
            }));
        })
    }

    fn listen_to(&self, listeners: &Listeners, run: Box<dyn Fn()>) -> Subscription {
        let (id, listeners) = (self.id(), Rc::clone(listeners));
        listeners.borrow_mut().push((id, run.into()));
        Subscription::new(move || {
            let ended = {
                let mut listeners = listeners.borrow_mut();
                let place = listeners.iter().position(|(known, _)| *known == id);
                place.map(|place| listeners.remove(place))
            };
            drop(ended);
        })
    }
}

fn tell(listeners: &Listeners) {
    let listeners: Vec<Rc<dyn Fn()>> = {
        let listeners = listeners.borrow();
        listeners.iter().map(|(_, run)| Rc::clone(run)).collect()
    };
    listeners.into_iter().for_each(|run| run());
}

/// The time the recordings hold the clock at. It goes on with the scene.
const HELD_AT: i64 = 1_791_115_200_000;

impl Clock for FakeWindow {
    fn now(&self) -> i64 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a scene waits whole milliseconds"
        )]
        let waited = self.now.get() as i64;
        HELD_AT + waited
    }
}

impl Timers for FakeWindow {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let (id, at) = (self.id(), self.now.get() + delay_ms);
        self.timers.borrow_mut().push(Timer { id, at, run });
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers
            .borrow_mut()
            .retain(|waiting| waiting.id != timer);
    }
}

/// A frame comes 16 ms after it was asked for.
impl Frames for FakeWindow {
    fn request_frame(&self, run: Box<dyn FnOnce(f64)>) {
        let now = self.now.get() + 16.0;
        self.set_timeout(16.0, Box::new(move || run(now)));
    }
}

impl Spawn for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }
}

impl InputPage for FakeWindow {
    fn listen(
        &self,
        target: InputTarget,
        kind: InputKind,
        first: bool,
        run: Handler,
    ) -> Subscription {
        let (id, inputs) = (self.id(), Rc::clone(&self.inputs));
        inputs.borrow_mut().push(InputListener {
            id,
            target,
            kind,
            first,
            run,
        });
        Subscription::new(move || {
            let ended = {
                let mut inputs = inputs.borrow_mut();
                let place = inputs.iter().position(|known| known.id == id);
                place.map(|place| inputs.remove(place))
            };
            drop(ended);
        })
    }
}

impl Microtasks for FakeWindow {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        self.microtasks.borrow_mut().push(run);
    }
}

impl WindowFocus for FakeWindow {
    fn on_blur(&self, run: Box<dyn Fn()>) -> Subscription {
        self.listen_to(&self.blur, run)
    }

    fn on_focus(&self, run: Box<dyn Fn()>) -> Subscription {
        self.listen_to(&self.focus, run)
    }
}

impl HooksWindow for FakeWindow {
    fn current_project_id(&self) -> Option<String> {
        self.project.borrow().clone()
    }

    fn add_toast(&self, toast: NewToast) {
        let mut line =
            json!({ "title": toast.title, "message": toast.message, "variant": toast.variant });
        if toast.variant == kangentic_ui_stores::window::ToastVariant::Error {
            line["reported"] = toast.reported.into();
        }
        match toast.stay {
            ToastStay::Timed { duration_ms: None } => {}
            ToastStay::Timed { duration_ms } => line["durationMs"] = json!(duration_ms),
            ToastStay::Persistent { .. } => line["persistent"] = true.into(),
        }
        for (name, text) in [("titleTag", toast.title_tag), ("since", toast.since)] {
            if let Some(text) = text {
                line[name] = text.into();
            }
        }
        self.note(json!(["toast", line]));
        self.on_open.replace(toast.on_open);
        self.click_toast();
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        self.note(json!(["opens", project_id, task_id]));
    }

    /// The time the recordings hold the clock at.
    fn local_time(&self) -> LocalTime {
        LocalTime {
            now: 1_791_115_200_000.0,
            zone: TimeZone::UTC,
            locale: Locale::En,
        }
    }
}

thread_local! {
    /// The window whose lines a warning goes to. A subscriber has to be `Sync`, which a window is not.
    static WARNED: RefCell<Option<Rc<FakeWindow>>> = const { RefCell::new(None) };
}

struct Warnings;
impl Subscriber for Warnings {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() == tracing::Level::WARN
    }
    fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}
    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}
    fn event(&self, _event: &Event<'_>) {
        WARNED.with_borrow(|window| window.as_ref().unwrap().note(json!(["warning"])));
    }
    fn enter(&self, _span: &span::Id) {}
    fn exit(&self, _span: &span::Id) {}
}

/// Gives the lines written down in each step. `act` does the steps the play has of its own.
pub fn play(
    window: &Rc<FakeWindow>,
    steps: &[Vec<Value>],
    act: impl Fn(&str, &[Value]),
) -> Vec<Vec<Value>> {
    WARNED.set(Some(Rc::clone(window)));
    kangentic_port_fixtures::keep_every_line();
    let answers: Vec<Vec<Value>> = tracing::subscriber::with_default(Warnings, || {
        let answer = |step: &Vec<Value>| {
            let (name, values) = step.split_first().unwrap();
            match name.as_str().unwrap() {
                "wait" => window.wait(values[0].as_f64().unwrap()),
                "answer" => window.settle_call(values[0].as_str().unwrap(), Ok(values[1].clone())),
                "fail" => {
                    // A thrown value that is no error has no name.
                    let (name, message) = match values[1].as_str() {
                        Some(message) => (Some("Error".to_owned()), message),
                        None => (None, "refused"),
                    };
                    let error = CaughtError {
                        name,
                        message: message.to_owned(),
                        ..CaughtError::default()
                    };
                    window.settle_call(values[0].as_str().unwrap(), Err(error));
                }
                name => act(name, values),
            }
            window.settle();
            window.lines.take()
        };
        steps.iter().map(answer).collect()
    });
    WARNED.set(None);
    answers
}
