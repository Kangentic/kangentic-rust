//! Which window gets a session's text. The cases are those of the original's
//! `dictation-session-owners` test.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use kangentic_shared_types::{DictationEngineId, DictationStartOutcome, DictationStartResult};
use kangentic_transcription::owners::{
    DictationSessions, DictationWindow, OTHER_WINDOW_HOLD_LIMIT, SessionOwners,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

type Left = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct WindowState {
    gone: AtomicBool,
    sent: Mutex<Vec<&'static str>>,
    left: Mutex<Vec<Left>>,
}

#[derive(Clone, Default)]
struct FakeWindow(Arc<WindowState>);

impl PartialEq for FakeWindow {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl DictationWindow for FakeWindow {
    type Message = &'static str;

    fn is_gone(&self) -> bool {
        self.0.gone.load(Ordering::Relaxed)
    }

    fn send(&self, message: &'static str) {
        self.0.sent.lock().unwrap().push(message);
    }

    fn on_left(&self, left: Left) {
        self.0.left.lock().unwrap().push(left);
    }
}

impl FakeWindow {
    fn sent(&self) -> Vec<&'static str> {
        self.0.sent.lock().unwrap().clone()
    }

    fn leave(&self) {
        for left in self.0.left.lock().unwrap().iter() {
            left();
        }
    }
}

#[derive(Default)]
struct FakeSessions {
    active: Mutex<Vec<String>>,
    cancelled: Mutex<Vec<String>>,
}

impl DictationSessions for FakeSessions {
    fn is_active(&self, id: &str) -> bool {
        self.active
            .lock()
            .unwrap()
            .iter()
            .any(|active| active == id)
    }

    fn cancel(&self, id: &str) {
        self.end(id);
        self.cancelled.lock().unwrap().push(id.to_owned());
    }
}

impl FakeSessions {
    fn end(&self, id: &str) {
        self.active.lock().unwrap().retain(|active| active != id);
    }

    fn cancelled(&self) -> Vec<String> {
        self.cancelled.lock().unwrap().clone()
    }

    fn begin(&self, id: &str) -> DictationStartResult {
        self.active.lock().unwrap().push(id.to_owned());
        DictationStartResult {
            dictation_session_id: id.to_owned(),
            engine_id: DictationEngineId::Stub,
            model_id: None,
            needs_download: false,
            sentence_case_final: false,
        }
    }
}

fn setup() -> (Arc<FakeSessions>, Arc<SessionOwners<FakeWindow>>) {
    let sessions = Arc::new(FakeSessions::default());
    (
        Arc::clone(&sessions),
        Arc::new(SessionOwners::new(sessions)),
    )
}

/// Starts a session at once, and gives the answer as the window gets it.
async fn start(
    owners: &SessionOwners<FakeWindow>,
    sessions: &FakeSessions,
    window: &FakeWindow,
    id: &str,
) -> Value {
    let outcome = owners
        .start(window, async || Ok::<_, String>(sessions.begin(id)))
        .await;
    serde_json::to_value(outcome.unwrap()).unwrap()
}

fn refused() -> Value {
    json!({"refused": "other-window"})
}

#[tokio::test]
async fn the_text_goes_to_the_window_that_started_the_session() {
    let (sessions, owners) = setup();
    let (main, pop_out) = (FakeWindow::default(), FakeWindow::default());
    assert_eq!(
        start(&owners, &sessions, &pop_out, "d1").await["dictationSessionId"],
        "d1"
    );
    owners.send_to_owner("d1", "hello");
    assert_eq!((pop_out.sent(), main.sent()), (vec!["hello"], vec![]));

    owners.release("d1");
    owners.send_to_owner("d1", "late");
    assert_eq!(pop_out.sent(), ["hello"]);
}

#[tokio::test]
async fn another_window_is_refused_until_the_session_ends() {
    let (sessions, owners) = setup();
    let (first, second) = (FakeWindow::default(), FakeWindow::default());
    start(&owners, &sessions, &first, "d1").await;
    assert_eq!(start(&owners, &sessions, &second, "d2").await, refused());
    assert!(!sessions.is_active("d2"));
    // The window that has the session may start again: a release can come before its start is done.
    assert_eq!(
        start(&owners, &sessions, &first, "d3").await["dictationSessionId"],
        "d3"
    );

    // The service ends them by itself, and nobody calls release.
    sessions.end("d1");
    sessions.end("d3");
    assert!(!owners.held_by_another_window(&first));
    owners.send_to_owner("d1", "late");
    assert_eq!(first.sent(), Vec::<&str>::new());
    assert_eq!(
        start(&owners, &sessions, &second, "d2").await["dictationSessionId"],
        "d2"
    );
}

#[tokio::test]
async fn a_start_that_waits_for_the_engine_keeps_other_windows_out() {
    let (sessions, owners) = setup();
    let (first, second) = (FakeWindow::default(), FakeWindow::default());
    let (finish, finished) = oneshot::channel::<Result<DictationStartResult, String>>();
    let starting = tokio::spawn({
        let (owners, first) = (Arc::clone(&owners), first.clone());
        async move { owners.start(&first, async || finished.await.unwrap()).await }
    });
    tokio::task::yield_now().await;
    assert_eq!(start(&owners, &sessions, &second, "d2").await, refused());
    // A window that closed holds nobody back.
    first.0.gone.store(true, Ordering::Relaxed);
    assert!(!owners.held_by_another_window(&second));
    first.0.gone.store(false, Ordering::Relaxed);

    finish.send(Err("engine failed".to_owned())).unwrap();
    assert_eq!(starting.await.unwrap().unwrap_err(), "engine failed");
    assert!(!owners.held_by_another_window(&second));
}

#[tokio::test]
async fn a_window_that_goes_away_ends_its_sessions() {
    let (sessions, owners) = setup();
    let (pop_out, other) = (FakeWindow::default(), FakeWindow::default());
    start(&owners, &sessions, &pop_out, "d1").await;
    start(&owners, &sessions, &pop_out, "d2").await;
    assert_eq!(pop_out.0.left.lock().unwrap().len(), 1);
    pop_out.leave();
    assert_eq!(sessions.cancelled(), ["d1", "d2"]);
    assert!(!owners.held_by_another_window(&other));

    // Another window presses between its close and the word of it.
    start(&owners, &sessions, &pop_out, "d0").await;
    pop_out.0.gone.store(true, Ordering::Relaxed);
    assert!(!owners.held_by_another_window(&other));
    pop_out.leave();
    assert_eq!(sessions.cancelled(), ["d1", "d2", "d0"]);

    // It closes while the engine starts.
    pop_out.0.gone.store(false, Ordering::Relaxed);
    let begin = async || {
        pop_out.0.gone.store(true, Ordering::Relaxed);
        Ok::<_, String>(sessions.begin("d3"))
    };
    let outcome = owners.start(&pop_out, begin).await.unwrap();
    assert!(matches!(
        outcome,
        DictationStartOutcome::DictationStartResult(_)
    ));
    assert_eq!(sessions.cancelled(), ["d1", "d2", "d0", "d3"]);
}

#[tokio::test]
async fn a_stuck_session_stops_blocking_other_windows() {
    let sessions = Arc::new(FakeSessions::default());
    let clock = Arc::new(Mutex::new(SystemTime::UNIX_EPOCH));
    let now = Arc::clone(&clock);
    let owners = SessionOwners::with_clock(Arc::<FakeSessions>::clone(&sessions), move || {
        *now.lock().unwrap()
    });
    let pass = |time: Duration| *clock.lock().unwrap() += time;
    let (stuck, other) = (FakeWindow::default(), FakeWindow::default());
    start(&owners, &sessions, &stuck, "d1").await;
    pass(OTHER_WINDOW_HOLD_LIMIT);
    assert!(owners.held_by_another_window(&other));
    pass(Duration::from_millis(1));
    assert!(!owners.held_by_another_window(&other));
    owners.send_to_owner("d1", "late");
    assert_eq!(stuck.sent(), ["late"]);
}

#[tokio::test]
async fn a_window_that_leaves_after_the_app_let_go_of_dictation_cancels_nothing() {
    let (sessions, owners) = setup();
    let window = FakeWindow::default();
    start(&owners, &sessions, &window, "one").await;
    drop(owners);
    window.leave();
    assert_eq!(sessions.cancelled(), Vec::<String>::new());
}
