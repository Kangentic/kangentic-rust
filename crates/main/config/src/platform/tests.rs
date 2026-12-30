//! Repeats the lists of steps in `fixtures/record/platform.ts`, with its stand-ins for the system's calls and the
//! session manager.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use kangentic_port_fixtures::load;
use kangentic_shared_types::{ActivityState, Session};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use super::minimized::show_through;
use super::*;
use crate::outside::{
    ErrorReports, HandledReport, Later, ReportLevel, ReportTags, SessionEvent, SessionEvents,
};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// Everything that happened, in order. `broken` names the calls of the system that fail.
#[derive(Clone, Default)]
struct Events {
    seen: Arc<Mutex<Vec<Value>>>,
    broken: Arc<Mutex<HashSet<String>>>,
}

impl Events {
    fn push(&self, event: Value) {
        self.seen.lock().push(event);
    }

    fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.seen.lock())
    }

    fn breaks(&self, step: &[Value]) {
        *self.broken.lock() = step[1..].iter().map(|name| text(name).to_owned()).collect();
    }

    fn call(&self, name: &'static str, event: Value) -> Result<(), NativeCallError> {
        self.push(event);
        if self.broken.lock().contains(name) {
            return Err(NativeCallError(name));
        }
        Ok(())
    }

    fn log(&self) -> Box<dyn Fn(&'static str) + Send + Sync> {
        let events = self.clone();
        Box::new(move |line| events.push(json!(["log", line])))
    }
}

impl ErrorReports for Events {
    fn report(
        &self,
        source: &'static str,
        error: &CaughtError,
        tags: ReportTags,
        level: ReportLevel,
    ) {
        assert!(["app_nap", "stay_awake"].contains(&source));
        assert_eq!(level, ReportLevel::Error);
        self.push(json!(["report", error.name, tags["stage"]]));
    }

    fn send(&self, _: HandledReport) {}
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn session(value: &Value) -> Session {
    serde_json::from_value(value.clone()).unwrap()
}

impl AppNapCalls for Events {
    fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError> {
        self.call("begin", json!(["begin", ACTIVITY_OPTIONS, ACTIVITY_REASON]))?;
        Ok(Box::new(self.clone()))
    }
}

impl AppNapToken for Events {
    fn end(self: Box<Self>) -> Result<(), NativeCallError> {
        self.call("end", json!(["end"]))
    }
}

#[test]
fn knows_the_states_of_another_process() {
    for case in load(CRATE, "app-nap-states") {
        let state = serde_json::from_value::<ProcessAppNapState>(case.argument(0));
        case.assert_returns(&state.is_ok());
    }
}

#[test]
fn holds_one_activity_until_a_call_fails() {
    for case in load(CRATE, "app-nap-activity") {
        let events = Events::default();
        let calls =
            (case.argument::<String>(0) == "darwin").then(|| Box::new(events.clone()) as Box<_>);
        let told = events.clone();
        let activity = AppNapActivity::new(
            calls,
            app_nap_reporter(Arc::new(events.clone())),
            Some(Box::new(move |state| told.push(json!(["state", state])))),
        );
        let start = events.take();
        let mut steps = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(1) {
            let answer = match text(&step[0]) {
                "begin" => {
                    activity.begin();
                    json!(activity.state())
                }
                "end" => {
                    activity.end();
                    json!(activity.state())
                }
                "check" => json!(activity.self_check()),
                _ => {
                    events.breaks(&step);
                    Value::Null
                }
            };
            steps.push(json!([answer, events.take()]));
        }
        case.assert_returns(&json!([start, steps]));
    }
}

/// Every report is tagged with the state of the activity (`runStateTags`), so the reporter asks for it.
#[test]
fn a_reporter_can_ask_for_the_state() {
    let events = Events::default();
    events.breaks(&[json!("broken"), json!("begin")]);
    let asked = Arc::new(OnceLock::<Arc<AppNapActivity>>::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (activity_of, states) = (Arc::clone(&asked), Arc::clone(&seen));
    let activity = Arc::new(AppNapActivity::new(
        Some(Box::new(events)),
        Arc::new(move |_, _| states.lock().push(activity_of.get().unwrap().state())),
        None,
    ));
    asked.set(Arc::clone(&activity)).ok().unwrap();
    activity.begin();
    assert_eq!(*seen.lock(), [AppNapActivityState::Failed]);
}

/// The two edges of the switch that [`MirroredAppNap`] follows.
struct Edges(Events);

impl AppNapSwitch for Edges {
    fn begin(&self) {
        self.0.push(json!(["begin"]));
    }
    fn end(&self) {
        self.0.push(json!(["end"]));
    }
}

type Listener = Arc<dyn Fn(SessionEvent<'_>) + Send + Sync>;

/// The session manager, whose list and events come from the steps.
#[derive(Default)]
struct Sessions {
    events: Events,
    list: Mutex<Vec<Session>>,
    listeners: Arc<Mutex<Vec<Listener>>>,
}

struct Listening(Arc<Mutex<Vec<Listener>>>, Listener);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0
            .lock()
            .retain(|listener| !Arc::ptr_eq(listener, &self.1));
    }
}

impl SessionEvents for Sessions {
    fn list_sessions(&self) -> Vec<Session> {
        self.events.push(json!(["listed"]));
        self.list.lock().clone()
    }

    fn listen(
        &self,
        listener: Box<dyn Fn(SessionEvent<'_>) + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        let listener: Listener = listener.into();
        self.listeners.lock().push(Arc::clone(&listener));
        Box::new(Listening(Arc::clone(&self.listeners), listener))
    }
}

impl Sessions {
    fn set_list(&self, list: &Value) {
        *self.list.lock() = serde_json::from_value(list.clone()).unwrap();
    }

    /// `["emit", name, id, value]`
    fn emit(&self, step: &[Value]) {
        let session_id = step.get(2).map_or("", text);
        let changed;
        let event = match text(&step[1]) {
            "activity" => SessionEvent::Activity {
                session_id,
                activity: serde_json::from_value::<ActivityState>(step[3].clone()).unwrap(),
            },
            "session-changed" => {
                changed = session(&step[3]);
                SessionEvent::Changed {
                    session_id,
                    session: &changed,
                }
            }
            "exit" => SessionEvent::Exit { session_id },
            "session-removed" => SessionEvent::Removed { session_id },
            "pty-host-lost" => SessionEvent::PtyHostLost,
            "pty-host-restarted" => SessionEvent::PtyHostRestarted,
            other => panic!("no event {other}"),
        };
        let listeners = self.listeners.lock().clone();
        for listener in listeners {
            listener(event);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn holds_the_activity_while_a_session_works() {
    for case in load(CRATE, "app-nap-holder") {
        let events = Events::default();
        let is_following = Arc::new(AtomicBool::new(true));
        let (told, follows) = (events.clone(), Arc::clone(&is_following));
        let mirrored = MirroredAppNap {
            activity: Arc::new(Edges(events.clone())),
            follower: move |is_held| {
                if !follows.load(Ordering::Relaxed) {
                    return Err(caught("TypeError"));
                }
                told.push(json!(["told", is_held]));
                Ok(())
            },
            reporter: app_nap_reporter(Arc::new(events.clone())),
        };
        let holder = Arc::new(AppNapHolder::new(
            Box::new(mirrored),
            TAIL,
            Handle::current(),
        ));
        let sessions = Sessions::default();
        let mut listening = Some(attach_app_nap(Arc::clone(&holder), &sessions));
        let mut steps = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            match text(&step[0]) {
                "emit" => sessions.emit(&step),
                "follower" => is_following.store(step[1] == true, Ordering::Relaxed),
                "wait" => {
                    settle().await;
                    tokio::time::advance(Duration::from_millis(step[1].as_u64().unwrap())).await;
                }
                "detach" => drop(listening.take()),
                _ => holder.dispose(),
            }
            settle().await;
            steps.push(json!([null, events.take()]));
        }
        case.assert_returns(&steps);
    }
}

/// Lets every task run that can.
async fn settle() {
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
}

fn caught(name: &str) -> CaughtError {
    CaughtError {
        name: Some(name.to_owned()),
        ..CaughtError::default()
    }
}

/// What a process does with the request for its self-check, as the recording names it. None when it is absent.
fn requester(
    events: &Events,
    process: &'static str,
    answer: Value,
) -> Option<impl Fn(Duration) -> Later<Result<Option<AppNapCheckResult>, CaughtError>> + Send + Sync>
{
    let events = events.clone();
    if answer == "absent" {
        return None;
    }
    Some(
        move |timeout: Duration| -> Later<Result<Option<AppNapCheckResult>, CaughtError>> {
            events.push(json!(["ask", process, timeout.as_millis() as u64]));
            let answer = match &answer {
                Value::String(_) => Err(caught("RangeError")),
                answer => Ok(serde_json::from_value(answer.clone()).unwrap()),
            };
            Box::pin(async move { answer })
        },
    )
}

/// What the checks did, and whether they marked a process as failed.
async fn self_checks(main: Value, pty_host: Value, retrieval_worker: Value) -> (Vec<Value>, bool) {
    let events = Events::default();
    // An activity that gives the recorded answer.
    let quiet = Events::default();
    let name = main["errorName"].as_str().map(str::to_owned);
    if name.is_some() {
        quiet.broken.lock().insert("begin".to_owned());
    }
    let calls = (main["outcome"] != "unsupported").then(|| Box::new(quiet) as Box<dyn AppNapCalls>);
    let activity = AppNapActivity::new(calls, Arc::new(|_, _| {}), None);
    let pty_host = requester(&events, "pty host", pty_host);
    let retrieval_worker = requester(&events, "retrieval worker", retrieval_worker);
    let has_failed = AtomicBool::new(false);
    let checks = AppNapSelfChecks {
        activity: &activity,
        pty_host: pty_host
            .as_ref()
            .map(|request| request as AppNapCheckRequester<'_>),
        retrieval_worker: retrieval_worker
            .as_ref()
            .map(|request| request as AppNapCheckRequester<'_>),
        reporter: &app_nap_reporter(Arc::new(events.clone())),
        note_process_failure: &|| has_failed.store(true, Ordering::Relaxed),
        log: &|line| events.push(json!(["log", line])),
    };
    checks.run().await;
    (events.take(), has_failed.load(Ordering::Relaxed))
}

#[tokio::test]
async fn checks_every_process_and_logs_a_line_for_each() {
    for case in load(CRATE, "app-nap-self-checks") {
        let (events, _) = self_checks(case.argument(0), case.argument(1), case.argument(2)).await;
        case.assert_returns(&events);
    }
    for case in load(CRATE, "app-nap-process-failure") {
        let main = json!({ "outcome": "failed", "errorName": "Error" });
        let (_, has_failed) = self_checks(main, case.argument(0), case.argument(1)).await;
        case.assert_returns(&["held", if has_failed { "failed" } else { "held" }]);
    }
}

impl PowerRequests for Events {
    fn create(&self) -> Result<Box<dyn PowerRequest>, NativeCallError> {
        self.call("create", json!(["create", STAY_AWAKE_REASON]))?;
        Ok(Box::new(self.clone()))
    }
}

impl PowerRequest for Events {
    fn set(&self) -> Result<(), NativeCallError> {
        self.call("set", json!(["set"]))
    }
    fn clear(&self) -> Result<(), NativeCallError> {
        self.call("clear", json!(["clear"]))
    }
    fn close(self: Box<Self>) -> Result<(), NativeCallError> {
        self.call("close", json!(["close"]))
    }
}

struct FallbackHold(Events);

impl Drop for FallbackHold {
    fn drop(&mut self) {
        self.0.push(json!(["fallback stopped"]));
    }
}

impl PowerSaveBlocker for Events {
    fn start(&self) -> Hold {
        self.push(json!(["fallback started"]));
        Box::new(FallbackHold(self.clone()))
    }
}

#[test]
fn asks_windows_and_then_the_fallback() {
    for case in load(CRATE, "stay-awake-power-requests") {
        let events = Events::default();
        let blocker = PowerRequestBlocker::new(
            Box::new(events.clone()),
            Box::new(PlainBlocker::new(Box::new(events.clone()))),
            stay_awake_reporter(Arc::new(events.clone())),
        );
        let mut steps = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let answer = match text(&step[0]) {
                "hold" => {
                    blocker.hold();
                    json!(blocker.state())
                }
                "release" => {
                    blocker.release();
                    json!(blocker.state())
                }
                _ => {
                    events.breaks(&step);
                    Value::Null
                }
            };
            steps.push(json!([answer, events.take()]));
        }
        case.assert_returns(&steps);
    }
}

impl StayAwakeBlocker for Events {
    fn hold(&self) {
        self.push(json!(["hold"]));
    }
    fn release(&self) {
        self.push(json!(["release"]));
    }
    fn state(&self) -> StayAwakeBlockerState {
        StayAwakeBlockerState::None
    }
}

#[test]
fn stays_awake_while_an_agent_runs() {
    for case in load(CRATE, "stay-awake-holder") {
        let is_enabled: bool = case.argument(0);
        let events = Events::default();
        let source = Arc::new(Sessions {
            events: events.clone(),
            ..Sessions::default()
        });
        source.set_list(&case.argument(1));
        let sessions: Arc<dyn SessionEvents> = source.clone();
        let stay_awake = StayAwake::default();
        let start = || {
            stay_awake.start_once(&sessions, || {
                events.push(json!(["built"]));
                StayAwakeHolder::new(Box::new(events.clone()), is_enabled, events.log())
            })
        };
        stay_awake.apply_setting(!is_enabled);
        let holder = start();
        let begun = events.take();
        let mut steps = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(2) {
            let answer = match text(&step[0]) {
                "list" => {
                    source.set_list(&step[1]);
                    Value::Null
                }
                "emit" => {
                    source.emit(&step);
                    json!(holder.is_held())
                }
                "setting" => {
                    stay_awake.apply_setting(step[1] == true);
                    json!(holder.is_held())
                }
                _ => json!(Arc::ptr_eq(&start(), &holder)),
            };
            steps.push(json!([answer, events.take()]));
        }
        case.assert_returns(&json!([begun, steps]));
    }
}

/// A window that notes what it is asked.
#[derive(Default)]
struct Window {
    is_destroyed: AtomicBool,
    handle: Option<isize>,
    events: Mutex<Vec<String>>,
    restored: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
}

impl MinimizableWindow for Window {
    fn is_destroyed(&self) -> bool {
        self.is_destroyed.load(Ordering::Relaxed)
    }
    fn native_handle(&self) -> Option<isize> {
        self.handle
    }
    fn minimize(&self) {
        self.events.lock().push("minimize".to_owned());
    }
    fn show_inactive(&self) {
        self.events.lock().push("showInactive".to_owned());
    }
    fn once_restored(&self, work: Box<dyn FnOnce() + Send>) {
        self.events.lock().push("once restore".to_owned());
        self.restored.lock().push(work);
    }
}

impl Window {
    /// Restores the window, and gives everything it was asked.
    fn restore(&self) -> Vec<String> {
        for work in std::mem::take(&mut *self.restored.lock()) {
            work();
        }
        self.events.lock().clone()
    }
}

thread_local! {
    static SHOWN: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
}

/// The expectations of `tests/unit/show-minimized-inactive.test.ts`. The recorder refuses native code.
#[test]
fn windows_shows_a_window_minimized_without_taking_the_focus() {
    let show = |window: &Arc<Window>| show_through(window, Some(|handle| SHOWN.set(Some(handle))));

    let with_handle = || {
        Arc::new(Window {
            handle: Some(0x1234),
            ..Window::default()
        })
    };

    let destroyed = with_handle();
    destroyed.is_destroyed.store(true, Ordering::Relaxed);
    show(&destroyed);
    assert_eq!(SHOWN.take(), None);
    assert!(destroyed.restore().is_empty());

    let window = with_handle();
    show(&window);
    assert_eq!(SHOWN.take(), Some(0x1234));
    assert_eq!(*window.events.lock(), ["once restore"]);
    assert_eq!(window.restore(), ["once restore", "showInactive"]);

    let destroyed_later = with_handle();
    show(&destroyed_later);
    destroyed_later.is_destroyed.store(true, Ordering::Relaxed);
    assert_eq!(destroyed_later.restore(), ["once restore"]);

    // Windows cannot be asked, so the window is still minimized the plain way.
    SHOWN.take();
    let without_handle = Arc::new(Window::default());
    show(&without_handle);
    assert_eq!(SHOWN.take(), None);
    assert_eq!(without_handle.restore(), ["minimize"]);
}

#[test]
fn other_systems_minimize_a_window() {
    for case in load(CRATE, "show-minimized-elsewhere") {
        let window = Arc::new(Window::default());
        window
            .is_destroyed
            .store(case.argument(0), Ordering::Relaxed);
        show_through(&window, None);
        case.assert_returns(&window.restore());
    }
}

/// The real calls. They ask Windows to stay awake for a moment, and take that back.
#[cfg(windows)]
#[test]
fn windows_takes_and_gives_back_a_power_request() {
    let request = windows::SystemRequired.create().unwrap();
    request.set().unwrap();
    request.clear().unwrap();
    // Windows refuses to clear what is not set, so the set above was real.
    assert!(request.clear().is_err());
    request.close().unwrap();

    let blocker = PlainBlocker::new(Box::new(windows::ExecutionRequired));
    blocker.hold();
    assert_eq!(blocker.state(), StayAwakeBlockerState::Held);
    blocker.release();
    assert_eq!(blocker.state(), StayAwakeBlockerState::None);
    // No window has the handle 0.
    windows::show_minimized_not_activated(0);
}

/// Without this a preview window stays on the screen and takes the keyboard.
#[cfg(not(windows))]
#[test]
fn a_window_is_minimized_the_plain_way_where_there_is_no_windows() {
    let window = Arc::new(Window {
        handle: Some(0x1234),
        ..Window::default()
    });
    super::show_minimized_inactive(&window);
    assert_eq!(window.restore(), ["minimize"]);
}
