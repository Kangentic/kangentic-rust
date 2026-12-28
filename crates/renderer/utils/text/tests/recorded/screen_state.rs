//! The helpers that keep state or act on the window's stores, driven by the steps the original was driven by.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ProjectFolderLeft, ProjectPathProbe, Session, Swimlane, SwimlaneRole, WorkflowSummary,
};
use kangentic_ui_utils_board::browser_navigation_registry::BrowserNavigationTarget;
use kangentic_ui_utils_board::open::{PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_text::intent_keyboard_sensor::{
    FocusOrigin, FocusOriginEvent, FocusTarget, KeyboardActivation, KeyboardDrag, KeyboardIntent,
    next_focus_origin,
};
use kangentic_ui_utils_text::minute_clock::MinuteClock;
use kangentic_ui_utils_text::on_idle::on_idle;
use kangentic_ui_utils_text::open::{OpeningToast, OpeningToasts};
use kangentic_ui_utils_text::open_task_from_notification::{
    TaskWindows, open_task_from_notification,
};
use kangentic_ui_utils_text::page::{IdleCallbacks, Timers};
use kangentic_ui_utils_text::page_back_registry::PageBacks;
use kangentic_ui_utils_text::pane_focus::KEEPS_PANE_FOCUS_ATTRIBUTE;
use kangentic_ui_utils_text::pop_out_link_browser::{PopOutBrowsers, PopOutLinkBrowser};
use kangentic_ui_utils_text::project_folder_toast::toast_project_folder_left;
use kangentic_ui_utils_text::project_probe::{ProjectPaths, ProjectProbes};
use kangentic_ui_utils_text::push_to_talk_buttons::PUSH_TO_TALK_ACTION_ID;
use kangentic_ui_utils_text::rebind_state::RebindCapture;
use kangentic_ui_utils_text::registration::Registration;
use kangentic_ui_utils_text::session_toggle::{TaskSessions, run_session_toggle};
use kangentic_ui_utils_text::shared_resize_observer::{ResizeObserver, SharedResizeObserver};
use kangentic_ui_utils_text::spinner_wait::{SPINNER_STREAK_GAP_MS, SPINNER_WAIT_MS, SpinnerWaits};
use kangentic_ui_utils_text::tab_focus::TabFocus;
use kangentic_ui_utils_text::task_automations::{
    TaskAutomationWrites, TaskAutomationsContext, toggle_task_automations,
};
use kangentic_ui_utils_text::task_link_browser::{
    PENDING_TASK_LINK_MS, TaskBrowserStores, TaskLinkBrowsers,
};
use kangentic_ui_utils_text::terminal_links::link_targets::TerminalLinkBrowser;
use kangentic_ui_utils_text::window_closing::WindowClosing;
use kangentic_ui_utils_text::workflow_refusal::{
    TaskSessionNow, WorkflowStores, refuse_restore_if_locked, refused_board_move, refused_restore,
    task_stopped_now,
};
use serde_json::{Map, Value, json};

use crate::cases;
use crate::page::{
    FakeClock, FakeSpawn, FakeTimers, Log, drive, index, leave, logged_failures, number, step_name,
    text, texts, with_logged_lines,
};
use crate::samples::{IPC_ERROR_TEXTS, caught, probe, session, swimlane, task};

/// Places that leave while the thing they left is calling them.
type Places = Rc<RefCell<Vec<Option<Registration>>>>;

fn leave_place(places: &Places, index: usize) {
    let left = places.borrow_mut().get_mut(index).and_then(Option::take);
    drop(left);
}

fn none_as_null(value: Option<&str>) -> &str {
    value.unwrap_or("null")
}

// ---- The keyboard and the focus ----

/// An element named by its place, such as `a/pill` for one inside `a`.
#[derive(Clone, PartialEq)]
struct Place(String);

impl FocusTarget for Place {
    fn contains(&self, other: &Self) -> bool {
        let inside = other.0.strip_prefix(self.0.as_str());
        inside.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    fn is_body(&self) -> bool {
        self.0 == "body"
    }
}

fn place(value: &Value) -> Option<Place> {
    value.as_str().map(|name| Place(name.to_owned()))
}

struct IntentPage {
    timers: Rc<FakeTimers>,
    intent: Rc<KeyboardIntent<Place>>,
    log: Log,
    areas: Vec<Option<Registration>>,
    node: Rc<RefCell<Option<Place>>>,
    is_dragging: Rc<Cell<bool>>,
    drag: Option<Registration>,
}

impl IntentPage {
    fn begin(&mut self, node: &Value, cancel_codes: &Value) {
        // A drag begins only in a drag area, and only one at a time.
        if self.areas.iter().all(Option::is_none) || self.is_dragging.get() {
            return;
        }
        self.node.replace(place(node));
        self.is_dragging.set(true);
        let (node, stopped, log) = (
            Rc::clone(&self.node),
            Rc::clone(&self.is_dragging),
            self.log.clone(),
        );
        let codes = if cancel_codes.is_null() {
            vec!["Escape"]
        } else {
            texts(cancel_codes)
        };
        self.drag = Some(self.intent.begin_drag(KeyboardDrag {
            node: Box::new(move || node.borrow().clone()),
            cancel_codes: codes.into_iter().map(str::to_owned).collect(),
            stop_listening: Box::new(move || stopped.set(false)),
            on_cancel: Box::new(move || log.add("cancel")),
        }));
    }

    fn step(&mut self, step: &Value) -> bool {
        match step_name(step) {
            "connect" => self.areas.push(Some(self.intent.connect())),
            "leave" => leave(&mut self.areas, step),
            "key" => {
                let target = place(&step[3]);
                return self
                    .intent
                    .key_down(text(&step[1]), text(&step[2]), target.as_ref());
            }
            "focus" => self.intent.focus_in(place(&step[1])),
            "pointer" => self.intent.pointer_down(),
            "begin" => self.begin(&step[1], &step[2]),
            "gone" => drop(self.node.take()),
            "end" => {
                if self.is_dragging.replace(false) {
                    self.log.add("end");
                    self.drag = None;
                }
            }
            _ => self.timers.advance(number(&step[1])),
        }
        false
    }

    fn activation(&self, card: &str, target: &str, code: &str) -> &'static str {
        let (card, target) = (Place(card.to_owned()), Place(target.to_owned()));
        match self.intent.activation(&card, Some(&target), code) {
            KeyboardActivation::AskLibrary => "ask library",
            KeyboardActivation::Ignore => "ignore",
            KeyboardActivation::IgnoreAndPreventDefault => "ignore and prevent default",
        }
    }
}

#[test]
fn picks_up_a_card_only_when_the_keyboard_brought_the_focus() {
    for case in cases("keyboard-intent") {
        let (timers, log) = (FakeTimers::new(), Log::default());
        let mut page = IntentPage {
            intent: KeyboardIntent::new(Rc::clone(&timers) as Rc<dyn Timers>),
            timers,
            log: log.clone(),
            areas: Vec::new(),
            node: Rc::default(),
            is_dragging: Rc::default(),
            drag: None,
        };
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            let is_taken = page.step(step);
            json!([
                is_taken,
                page.is_dragging.get(),
                page.activation("a", "a", "Space"),
                page.activation("a", "a", "Enter"),
                page.activation("b", "b", "Space"),
                page.activation("a", "a/pill", "Space"),
            ])
        }));
    }
}

#[test]
fn follows_where_the_focus_came_from() {
    for case in cases("focus-origin") {
        let (state, event): (Value, Value) = (case.argument(0), case.argument(1));
        let target = |value: &Value| value.as_str().map(str::to_owned);
        let state = FocusOrigin {
            keyboard_move_pending: state["keyboardMovePending"] == true,
            keyboard_focused: target(&state["keyboardFocused"]),
        };
        let event = match text(&event["type"]) {
            "keydown" => FocusOriginEvent::KeyDown {
                key: text(&event["key"]).to_owned(),
            },
            "pending-expired" => FocusOriginEvent::PendingExpired,
            "focusin" => FocusOriginEvent::FocusIn {
                target: target(&event["target"]),
            },
            _ => FocusOriginEvent::PointerDown,
        };
        let next = next_focus_origin(state, event);
        case.assert_returns(&json!({
            "keyboardMovePending": next.keyboard_move_pending, "keyboardFocused": next.keyboard_focused,
        }));
    }
}

#[test]
fn knows_that_tab_moved_the_focus() {
    for case in cases("tab-focus") {
        let timers = FakeTimers::new();
        let focus = TabFocus::new(Rc::clone(&timers) as Rc<dyn Timers>);
        let steps: Vec<Value> = case.argument(0);
        let run = |step: &Value| {
            match step_name(step) {
                "key" => focus.key_down(text(&step[1])),
                "pointer" => focus.pointer_down(),
                _ => timers.advance(number(&step[1])),
            }
            focus.focus_came_from_tab()
        };
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}

struct FakePane {
    can: (bool, bool),
    log: Log,
}

impl BrowserNavigationTarget for FakePane {
    fn is_active(&self) -> bool {
        true
    }
    fn web_contents_id(&self) -> Option<i64> {
        None
    }
    fn can_go_back(&self) -> bool {
        self.can.0
    }
    fn can_go_forward(&self) -> bool {
        self.can.1
    }
    fn go_back(&self) {
        self.log.add("pane back");
    }
    fn go_forward(&self) {
        self.log.add("pane forward");
    }
}

#[test]
fn goes_back_from_the_mouse() {
    for case in cases("page-backs") {
        let (backs, log, mut places) = (PageBacks::default(), Log::default(), Vec::new());
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| match step_name(step) {
            "register" => {
                let (log, index, goes) = (log.clone(), places.len(), step[1] == true);
                places.push(Some(backs.register(Rc::new(move || {
                    log.add(format!("page {index}"));
                    goes
                }))));
                Value::Null
            }
            "leave" => {
                leave(&mut places, step);
                Value::Null
            }
            _ => {
                let can: Option<(bool, bool)> = serde_json::from_value(step[1].clone()).unwrap();
                let pane = can.map(|can| FakePane {
                    can,
                    log: log.clone(),
                });
                let pane = pane
                    .as_ref()
                    .map(|pane| pane as &dyn BrowserNavigationTarget);
                let button = serde_json::from_value(step[0].clone()).unwrap();
                json!(backs.navigate_from_mouse(pane, button))
            }
        }));
    }
}

// ---- Clocks and observers ----

/// The time of day of a page that opened at `start`.
struct PageDay {
    start: i64,
    timers: Rc<FakeTimers>,
}

impl Clock for PageDay {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "whole milliseconds, and few"
    )]
    fn now(&self) -> i64 {
        self.start + self.timers.now() as i64 - 1000
    }
}

#[test]
fn ticks_with_the_minute() {
    for case in cases("minute-clock") {
        let (timers, log, places) = (FakeTimers::new(), Log::default(), Places::default());
        let day = PageDay {
            start: case.argument(0),
            timers: Rc::clone(&timers),
        };
        let clock = MinuteClock::new(Rc::new(day), Rc::clone(&timers) as Rc<dyn Timers>);
        let steps: Vec<Value> = case.argument(1);
        case.assert_returns(&drive(&steps, &log, |step| {
            match step_name(step) {
                "subscribe" => {
                    let index = places.borrow().len();
                    let (own, log, all) = (Rc::clone(&clock), log.clone(), Rc::clone(&places));
                    let leaves_at_once = step[1] == true;
                    let place = clock.subscribe(move || {
                        log.add(format!("{index} at {}", own.minute_now()));
                        if leaves_at_once {
                            leave_place(&all, index);
                        }
                    });
                    places.borrow_mut().push(Some(place));
                }
                "leave" => leave_place(&places, index(&step[1])),
                _ => timers.advance(number(&step[1])),
            }
            json!(clock.minute_now())
        }));
    }
}

#[derive(Default)]
struct FakeIdle(RefCell<Vec<Box<dyn FnOnce()>>>);

impl IdleCallbacks for FakeIdle {
    fn request_idle_callback(&self, run: Box<dyn FnOnce()>) {
        self.0.borrow_mut().push(run);
    }
}

#[test]
fn waits_until_the_window_is_idle() {
    for case in cases("on-idle") {
        let (timers, idle, runs) = (
            FakeTimers::new(),
            FakeIdle::default(),
            Rc::new(Cell::new(0)),
        );
        let has_idle: bool = case.argument(0);
        let counter = Rc::clone(&runs);
        on_idle(
            has_idle.then_some(&idle as &dyn IdleCallbacks),
            &*timers,
            move || {
                counter.set(counter.get() + 1);
            },
        );
        let ran = || vec!["ran"; runs.get()];
        let before = ran();
        timers.advance(0.0);
        let at_once = ran();
        timers.advance(1.0);
        let later = ran();
        idle.0.take().into_iter().for_each(|run| run());
        case.assert_returns(&json!({
            "before": before, "atOnce": at_once, "later": later, "whenIdle": ran(),
        }));
    }
}

#[test]
fn holds_a_spinner_back() {
    for case in cases("spinner-waits") {
        let waits = SpinnerWaits::default();
        let steps: Vec<Value> = case.argument(0);
        let run = |step: &Value| {
            let now = number(&step[1]);
            match step_name(step) {
                "begin" => return waits.begin(now),
                "end" => waits.end(now),
                _ => {}
            }
            waits.remaining_ms(now)
        };
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}

struct FakeResizeObserver(Log);

impl ResizeObserver<String> for FakeResizeObserver {
    fn observe(&self, element: &String) {
        self.0.add(format!("observe {element}"));
    }
    fn unobserve(&self, element: &String) {
        self.0.add(format!("unobserve {element}"));
    }
}

#[test]
fn shares_one_resize_observer() {
    for case in cases("shared-resize-observer") {
        let (log, places) = (Log::default(), Places::default());
        let shared = SharedResizeObserver::new(Rc::new(FakeResizeObserver(log.clone())));
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            match step_name(step) {
                "observe" => {
                    let index = places.borrow().len();
                    let (log, all, leaves_at_once) =
                        (log.clone(), Rc::clone(&places), step[2] == true);
                    let place =
                        shared.observe_resize(&text(&step[1]).to_owned(), move |width: &u32| {
                            log.add(format!("{index} sees {width}"));
                            if leaves_at_once {
                                leave_place(&all, index);
                            }
                        });
                    places.borrow_mut().push(Some(place));
                }
                "leave" => leave_place(&places, index(&step[1])),
                _ => {
                    let entries: Vec<(String, u32)> =
                        serde_json::from_value(step[1].clone()).unwrap();
                    shared.resized(entries.iter().map(|(element, width)| (element, width)));
                }
            }
            Value::Null
        }));
    }
}

// ---- Tasks, projects and links ----

/// The toasts since the last look, with what a click on each opens.
#[derive(Default)]
struct SeenToasts(RefCell<Vec<(TimedToastInput, Option<OpeningToast>)>>);

impl Toasts for SeenToasts {
    fn add_toast(&self, toast: TimedToastInput) {
        self.0.borrow_mut().push((toast, None));
    }

    fn add_persistent_toast(&self, _toast: PersistentToastInput) -> String {
        unreachable!("nothing here raises one")
    }

    fn dismiss_toast(&self, _id: &str) {
        unreachable!("nothing here takes one down")
    }

    fn is_toast_shown(&self, _id: &str) -> bool {
        unreachable!("nothing here asks")
    }
}

impl OpeningToasts for SeenToasts {
    fn add_opening_toast(&self, toast: OpeningToast) {
        self.0.borrow_mut().push((toast.toast.clone(), Some(toast)));
    }
}

impl SeenToasts {
    fn take(&self, log: &Log, spawn: &FakeSpawn) -> Vec<Value> {
        let show = |(toast, opening): (TimedToastInput, Option<OpeningToast>)| {
            let opens = opening.as_ref().map(|opening| {
                (opening.on_open)();
                spawn.run();
                log.take()
            });
            let mut shown = Map::new();
            shown.insert("title".to_owned(), json!(toast.title));
            shown.insert("message".to_owned(), json!(toast.message));
            shown.insert("variant".to_owned(), json!(toast.variant));
            if toast.reported == Some(true) {
                shown.insert("reported".to_owned(), json!(true));
            }
            let is_persistent = opening.is_some_and(|opening| opening.is_persistent);
            shown.insert("persistent".to_owned(), json!(is_persistent));
            shown.insert("opens".to_owned(), json!(opens));
            Value::Object(shown)
        };
        self.0.take().into_iter().map(show).collect()
    }
}

struct FakeWindows {
    log: Log,
    is_pop_out: bool,
    current: Option<String>,
    opens: String,
}

impl TaskWindows for FakeWindows {
    fn is_pop_out_window(&self) -> bool {
        self.is_pop_out
    }
    fn reveal_task(&self, project_id: &str, task_id: &str) {
        self.log.add(format!("reveal {project_id} {task_id}"));
    }
    fn request_hide_command_bar(&self) {
        self.log.add("hide command bar");
    }
    fn current_project_id(&self) -> Option<String> {
        self.current.clone()
    }
    fn set_detail_task_id(&self, task_id: &str) {
        self.log.add(format!("detail {task_id}"));
    }
    fn set_pending_open_task_id(&self, task_id: Option<&str>) {
        self.log.add(format!("pending {}", none_as_null(task_id)));
    }
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        self.log.add(format!("open {project_id}"));
        ready(self.opens == "opened").boxed_local()
    }
}

#[test]
fn opens_a_task_from_a_notification() {
    for case in cases("open-task-from-notification") {
        let (log, spawn) = (Log::default(), FakeSpawn::default());
        let windows: Rc<dyn TaskWindows> = Rc::new(FakeWindows {
            log: log.clone(),
            is_pop_out: case.argument(0),
            current: case.argument(1),
            opens: case.argument(2),
        });
        let (project, task): (String, String) = (case.argument(3), case.argument(4));
        open_task_from_notification(&windows, &spawn, &project, &task);
        spawn.run();
        case.assert_returns(&log.take());
    }
}

/// Answers each link from the list, and says it got there when that is empty.
struct FakePopOuts {
    log: Log,
    answers: RefCell<std::vec::IntoIter<String>>,
}

impl PopOutBrowsers for FakePopOuts {
    fn navigate_pop_out(
        &self,
        project_id: &str,
        owner_key: &str,
        url: &str,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>> {
        self.log
            .add(format!("relay {project_id} {owner_key} {url}"));
        let answer = match self.answers.borrow_mut().next().as_deref() {
            Some("fails") => Err(caught("TypeError", "gone")),
            answer => Ok(answer != Some("no window")),
        };
        ready(answer).boxed_local()
    }
}

#[test]
fn opens_a_link_in_a_window_of_its_own() {
    for case in cases("pop-out-links") {
        let (log, spawn) = (Log::default(), Rc::new(FakeSpawn::default()));
        let answers: Vec<String> = case.argument(0);
        let count = answers.len();
        let external = log.clone();
        let browser = PopOutLinkBrowser {
            browsers: Rc::new(FakePopOuts {
                log: log.clone(),
                answers: RefCell::new(answers.into_iter()),
            }),
            spawn: Rc::clone(&spawn) as Rc<dyn Spawn>,
            failures: logged_failures(&log),
            project_id: "p".to_owned(),
            owner_key: "t1".to_owned(),
            open_external: Rc::new(move |url| external.add(format!("external {url}"))),
        };
        for index in 0..count {
            browser.open(&format!("https://x.test/{index}"));
            spawn.run();
        }
        case.assert_returns(&log.take());
    }
}

#[test]
fn says_that_a_project_folder_is_left() {
    for case in cases("project-folder-left") {
        let (log, toasts) = (Log::default(), SeenToasts::default());
        let left: ProjectFolderLeft = case.argument(0);
        let shown = log.clone();
        toast_project_folder_left(
            &left,
            &toasts,
            Rc::new(move |path| shown.add(format!("show {path}"))),
        );
        case.assert_returns(&toasts.take(&log, &FakeSpawn::default()));
    }
}

type ProbeResult = Result<ProjectPathProbe, CaughtError>;

struct FakePaths {
    log: Log,
    asks: RefCell<Vec<Option<oneshot::Sender<ProbeResult>>>>,
}

impl ProjectPaths for FakePaths {
    fn probe_path(&self, project_path: &str) -> LocalBoxFuture<'static, ProbeResult> {
        self.log.add(format!("ask {project_path}"));
        let (answer, answered) = oneshot::channel();
        self.asks.borrow_mut().push(Some(answer));
        answered.map(Result::unwrap).boxed_local()
    }
}

#[test]
fn asks_about_a_folder_once() {
    for case in cases("project-probes") {
        let (log, spawn, clock) = (
            Log::default(),
            Rc::new(FakeSpawn::default()),
            Rc::new(FakeClock::default()),
        );
        clock.0.set(1000);
        let paths = Rc::new(FakePaths {
            log: log.clone(),
            asks: RefCell::default(),
        });
        let probes = ProjectProbes::new(
            Rc::clone(&paths) as Rc<dyn ProjectPaths>,
            Rc::clone(&clock) as Rc<dyn Clock>,
            Rc::clone(&spawn) as Rc<dyn Spawn>,
        );
        let mut fetches = 0;
        let steps: Vec<Value> = case.argument(0);
        let mut run = |step: &Value| {
            match step_name(step) {
                "fetch" => {
                    let (log, index) = (log.clone(), fetches);
                    fetches += 1;
                    let say = move |answer| match answer {
                        Ok(probe) => {
                            let probe: Rc<ProjectPathProbe> = probe;
                            log.add(format!("{index} has {}", probe.suggested_name));
                        }
                        Err(error) => {
                            let error: Rc<CaughtError> = error;
                            log.add(format!("{index} failed: {}", error.message));
                        }
                    };
                    spawn.spawn(probes.fetch(text(&step[1])).map(say).boxed_local());
                }
                "ask" => drop(probes.fetch(text(&step[1]))),
                "answer" => {
                    let ask = index(&step[1]);
                    let waiting = paths.asks.borrow_mut().get_mut(ask).and_then(Option::take);
                    if let Some(waiting) = waiting {
                        let answer = if step[2] == true {
                            Ok(probe(&format!("answer {ask}")))
                        } else {
                            Err(caught("Error", &format!("no answer {ask}")))
                        };
                        // Nobody may be waiting any more.
                        drop(waiting.send(answer));
                    }
                }
                "wait" => clock.0.set(clock.0.get() + step[1].as_i64().unwrap()),
                _ => probes.invalidate(),
            }
            spawn.run();
            log.take()
        };
        case.assert_returns(&steps.iter().map(&mut run).collect::<Vec<_>>());
    }
}

struct FakeSessions {
    log: Log,
    prior: Option<String>,
    outcome: Value,
}

impl FakeSessions {
    fn answer(&self) -> LocalBoxFuture<'static, Result<Option<Session>, CaughtError>> {
        let returned = &self.outcome["session"];
        let answer = match self.outcome["error"].as_str() {
            Some(message) => Err(caught("Error", message)),
            None => Ok((!returned.is_null()).then(|| session(returned))),
        };
        ready(answer).boxed_local()
    }
}

impl TaskSessions for FakeSessions {
    fn session_id_of_task(&self, _task_id: &str) -> Option<String> {
        self.prior.clone()
    }

    fn suspend_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let project = none_as_null(project_id);
        self.log.add(format!("suspend {task_id} {project}"));
        self.answer().map(|answer| answer.map(drop)).boxed_local()
    }

    fn resume_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<Option<Session>, CaughtError>> {
        let project = none_as_null(project_id);
        self.log
            .add(format!("resume {task_id} no prompt {project}"));
        self.answer()
    }
}

#[test]
fn pauses_and_resumes_a_task() {
    for case in cases("session-toggle") {
        let (log, toasts) = (Log::default(), SeenToasts::default());
        let project: Option<String> = case.argument(1);
        let sessions = FakeSessions {
            log: log.clone(),
            prior: case.argument(2),
            outcome: case.argument(3),
        };
        let succeeded = log.clone();
        let toggling = run_session_toggle(
            "t1",
            case.argument(0),
            project.as_deref(),
            &sessions,
            &toasts,
            &IPC_ERROR_TEXTS,
            move || succeeded.add("succeeded"),
        );
        with_logged_lines(&log, || toggling.now_or_never()).unwrap();
        let lines = log.take();
        let toasts = toasts.take(&log, &FakeSpawn::default());
        case.assert_returns(&json!({ "log": lines, "toasts": toasts }));
    }
}

struct FakeWrites {
    log: Log,
    resynced: Log,
    error: Option<String>,
}

impl FakeWrites {
    fn answer(&self, call: String) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.log.add(call);
        let answer = match &self.error {
            Some(message) => Err(caught("Error", message)),
            None => Ok(()),
        };
        ready(answer).boxed_local()
    }
}

impl TaskAutomationWrites for FakeWrites {
    fn update_on_board(
        &self,
        task_id: &str,
        disabled: bool,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.answer(format!("board {task_id} {disabled}"))
    }

    fn update_in_project(
        &self,
        task_id: &str,
        disabled: bool,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.answer(format!("main {task_id} {disabled} {project_id}"))
    }

    fn resync_board(&self, project_id: &str) {
        self.resynced.add(project_id);
    }
}

#[test]
fn pauses_a_tasks_automations() {
    for case in cases("task-automations") {
        let (log, resynced, toasts) = (Log::default(), Log::default(), SeenToasts::default());
        let fake_spawn = Rc::new(FakeSpawn::default());
        let spawn: Rc<dyn Spawn> = Rc::clone(&fake_spawn) as Rc<dyn Spawn>;
        let project: Option<String> = case.argument(1);
        let windows: Rc<dyn TaskWindows> = Rc::new(FakeWindows {
            log: log.clone(),
            is_pop_out: false,
            current: case.argument(2),
            opens: "opened".to_owned(),
        });
        let writes = FakeWrites {
            log: log.clone(),
            resynced: resynced.clone(),
            error: case.argument(3),
        };
        let context = TaskAutomationsContext {
            writes: &writes,
            windows: &windows,
            spawn: &spawn,
            toasts: &toasts,
            texts: &IPC_ERROR_TEXTS,
        };
        let task = task(&case.argument(0));
        let toggling = toggle_task_automations(&task, project.as_deref(), context);
        let is_done = toggling.now_or_never().unwrap();
        let lines = log.take();
        case.assert_returns(&json!({
            "isDone": is_done, "resynced": resynced.take(), "log": lines,
            "toasts": toasts.take(&log, &fake_spawn),
        }));
    }
}

struct FakeBrowserStores {
    log: Log,
    now: RefCell<Value>,
}

impl TaskBrowserStores for FakeBrowserStores {
    fn is_pop_out_window(&self) -> bool {
        self.now.borrow()["popOut"] == true
    }
    fn is_browser_enabled(&self) -> bool {
        self.now.borrow()["browser"] != false
    }
    fn has_open_project(&self) -> bool {
        !self.now.borrow()["project"].is_null()
    }
    fn running_session_project_id(&self, task_id: &str) -> Option<String> {
        let is_running = texts(&self.now.borrow()["running"]).contains(&task_id);
        is_running.then(|| format!("of {task_id}"))
    }
    fn is_popped_out(&self, instance_key: &str) -> bool {
        texts(&self.now.borrow()["poppedOut"]).contains(&instance_key)
    }
    fn set_detail_task_id(&self, task_id: &str) {
        self.log.add(format!("detail {task_id}"));
    }
}

struct NumberedBrowser {
    index: usize,
    log: Log,
}

impl TerminalLinkBrowser for NumberedBrowser {
    fn open(&self, url: &str) {
        self.log.add(format!("browser {} {url}", self.index));
    }
}

#[test]
fn opens_a_link_in_its_tasks_browser() {
    for case in cases("task-link-browsers") {
        let (log, timers, spawn) = (
            Log::default(),
            FakeTimers::new(),
            Rc::new(FakeSpawn::default()),
        );
        let quiet = json!({ "popOut": false, "browser": null, "project": "p", "running": ["t1"], "poppedOut": [] });
        let stores = Rc::new(FakeBrowserStores {
            log: log.clone(),
            now: RefCell::new(quiet),
        });
        let pop_outs = Rc::new(FakePopOuts {
            log: log.clone(),
            answers: RefCell::new(Vec::new().into_iter()),
        });
        let links = TaskLinkBrowsers::new(
            Rc::clone(&stores) as Rc<dyn TaskBrowserStores>,
            pop_outs,
            Rc::clone(&timers) as Rc<dyn Timers>,
            Rc::clone(&spawn) as Rc<dyn Spawn>,
            logged_failures(&log),
        );
        let (mut browsers, mut listeners) = (Vec::new(), Vec::new());
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&drive(&steps, &log, |step| {
            let mut is_opened = None;
            match step_name(step) {
                "register" => {
                    let browser = NumberedBrowser {
                        index: browsers.len(),
                        log: log.clone(),
                    };
                    browsers.push(Some(links.register(text(&step[1]), Rc::new(browser))));
                }
                "leave" => leave(&mut browsers, step),
                "open" => {
                    let external = log.clone();
                    let open_external =
                        Rc::new(move |url: &str| external.add(format!("external {url}")));
                    is_opened = Some(links.open(text(&step[1]), text(&step[2]), open_external));
                }
                "subscribe" => {
                    let (log, index) = (log.clone(), listeners.len());
                    listeners.push(Some(
                        links.subscribe(move || log.add(format!("changed {index}"))),
                    ));
                }
                "unsubscribe" => leave(&mut listeners, step),
                "stores" => {
                    stores.now.replace(step[1].clone());
                }
                _ => timers.advance(number(&step[1])),
            }
            spawn.run();
            json!([
                is_opened,
                links.is_available(Some("t1")),
                links.is_available(Some("t2")),
                links.is_available(Some("")),
                links.is_available(None),
            ])
        }));
    }
}

// ---- A workflow's lock ----

struct FakeWorkflowStores {
    log: Log,
    project: Option<String>,
    summaries: Rc<Vec<WorkflowSummary>>,
    home_summaries: Rc<IndexMap<String, Vec<WorkflowSummary>>>,
    session: Option<TaskSessionNow>,
    is_starting: bool,
}

impl WorkflowStores for FakeWorkflowStores {
    fn current_project_id(&self) -> Option<String> {
        self.project.clone()
    }
    fn summaries(&self) -> Rc<Vec<WorkflowSummary>> {
        Rc::clone(&self.summaries)
    }
    fn home_summaries(&self) -> Rc<IndexMap<String, Vec<WorkflowSummary>>> {
        Rc::clone(&self.home_summaries)
    }
    fn session_of_task(&self, _task_id: &str) -> Option<TaskSessionNow> {
        self.session
    }
    fn is_starting(&self, _task_id: &str) -> bool {
        self.is_starting
    }
    fn open_workflow(&self, home_project_id: &str, workflow_id: &str, task_id: Option<&str>) {
        let task = none_as_null(task_id);
        self.log
            .add(format!("workflow {home_project_id} {workflow_id} {task}"));
    }
    fn show_links(&self, task_id: &str, home_project_id: &str, workflow_id: &str) {
        self.log
            .add(format!("links {task_id} {home_project_id} {workflow_id}"));
    }
}

#[test]
fn refuses_a_move_the_workflow_does_not_allow() {
    let lanes: Vec<Swimlane> = [
        ("todo", json!("todo")),
        ("doing", Value::Null),
        ("review", Value::Null),
        ("done", json!("done")),
    ]
    .iter()
    .map(|(id, role)| swimlane(&json!({ "id": id, "role": role })))
    .collect();
    for case in cases("workflow-lock") {
        let (log, toasts) = (Log::default(), SeenToasts::default());
        let mut world: Value = case.argument(2);
        let session = world["session"].take();
        let stores: Rc<dyn WorkflowStores> = Rc::new(FakeWorkflowStores {
            log: log.clone(),
            project: serde_json::from_value(world["project"].take()).unwrap(),
            summaries: Rc::new(serde_json::from_value(world["summaries"].take()).unwrap()),
            home_summaries: Rc::new(serde_json::from_value(world["homeSummaries"].take()).unwrap()),
            session: (!session.is_null()).then(|| TaskSessionNow {
                status: serde_json::from_value(session["status"].clone()).unwrap(),
                activity: serde_json::from_value(session["activity"].clone()).unwrap(),
            }),
            is_starting: world["isStarting"] == true,
        });
        let task = task(&case.argument(0));
        let target: String = case.argument(1);
        let lane = lanes.iter().find(|lane| lane.id == target);
        let stopped = [Some(SwimlaneRole::Todo), Some(SwimlaneRole::Done), None]
            .map(|role| task_stopped_now(&task.id, role, &*stores));
        let is_refused = refuse_restore_if_locked(&task, lane, &stores, &toasts);
        let lines = log.take();
        case.assert_returns(&json!({
            "move": refused_board_move(&task, &target, &lanes, &*stores),
            "restore": refused_restore(&task, lane, &*stores),
            "stopped": stopped,
            "isRefused": is_refused,
            "log": lines,
            "toasts": toasts.take(&log, &FakeSpawn::default()),
        }));
    }
}

// ---- The small ones ----

#[test]
fn marks_a_window_that_closes() {
    for case in cases("window-closing") {
        let (log, closing) = (Log::default(), WindowClosing::default());
        let before = closing.is_closing();
        closing.close_this_window(|| log.add(format!("close, marked {}", closing.is_closing())));
        case.assert_returns(&json!({
            "before": before, "log": log.take(), "after": closing.is_closing(),
        }));
    }
}

#[test]
fn knows_when_the_hotkeys_tab_listens() {
    for case in cases("rebind-capture") {
        let capture = RebindCapture::default();
        let mut answers = vec![capture.is_active()];
        for is_active in case.argument::<Vec<bool>>(0) {
            capture.set_active(is_active);
            answers.push(capture.is_active());
        }
        case.assert_returns(&answers);
    }
}

#[test]
fn has_the_constants_of_the_original() {
    for case in cases("screen-constants") {
        case.assert_returns(&json!({
            "keepsPaneFocus": KEEPS_PANE_FOCUS_ATTRIBUTE,
            "spinnerWaitMs": SPINNER_WAIT_MS,
            "spinnerStreakGapMs": SPINNER_STREAK_GAP_MS,
            "pushToTalk": PUSH_TO_TALK_ACTION_ID,
            "pendingTaskLinkMs": PENDING_TASK_LINK_MS,
        }));
    }
}
