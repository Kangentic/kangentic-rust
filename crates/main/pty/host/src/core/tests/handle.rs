//! The core on a thread of its own, as other threads hold it.

use super::*;
use crate::test_log::Log;

fn no_events() -> EmitEvent {
    Arc::new(|_| {})
}

async fn asked(core: &PtyHostCore, method: &str, params: Value) -> Result<Value, RemoteError> {
    let answer = core.handle_request(method, params).await;
    answer.map(Option::unwrap_or_default)
}

/// Fails the way no terminal is meant to.
struct Breaks;

impl TerminalStarter for Breaks {
    fn start(&self, _start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
        panic!("the starter broke")
    }
}

const PRINTED: &str = "what it printed";

/// Starts a terminal that prints at once.
struct Prints(FakeTerminals);

impl TerminalStarter for Prints {
    fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
        let started = self.0.start(start)?;
        self.0.started.borrow().last().unwrap().print(PRINTED);
        Ok(started)
    }
}

/// The texts that were written, and `drained` each time somebody waited until they were. Another thread can
/// read it.
struct Written(Arc<Mutex<Vec<String>>>);

impl Transcripts for Written {
    fn append(&self, _project_id: &str, _session_id: &str, text: &str) {
        lock(&self.0).push(text.to_owned());
    }

    fn close_project(&self, _project_id: &str) -> LocalBoxFuture<'static, ()> {
        async {}.boxed_local()
    }

    fn drain(&self) -> LocalBoxFuture<'static, ()> {
        let written = Arc::clone(&self.0);
        async move { lock(&written).push("drained".to_owned()) }.boxed_local()
    }
}

#[tokio::test]
async fn another_thread_counts_what_runs_and_has_the_transcripts_written() {
    let log = Log::default();
    let _heard = log.hear();
    for keeps_transcripts in [true, false] {
        let written = Arc::<Mutex<Vec<String>>>::default();
        let on_core = Arc::clone(&written);
        let core = PtyHostCore::start(move || {
            let terminals = Box::new(Prints(FakeTerminals::default()));
            let mut parts = parts_with(no_events(), None, terminals);
            parts.deps.transcripts =
                keeps_transcripts.then(|| Rc::new(Written(on_core)) as Rc<dyn Transcripts>);
            parts
        })
        .unwrap();
        assert_eq!(core.live_child_count(), 0);
        // With nothing running a quit has only the transcripts to wait for.
        let waited = tokio::time::timeout(
            Duration::from_secs(30),
            core.wait_to_exit(Duration::from_secs(30)),
        );
        waited.await.unwrap();
        let started = asked(&core, "spawn", spawn_params(json!({}))).await;
        assert_eq!(started.unwrap()["ok"], true);
        assert_eq!(core.live_child_count(), 1);
        // What the session shows is also what waits to be written.
        let printed = async {
            loop {
                let session = json!({ "sessionId": "session-1" });
                let shown = asked(&core, "getRawScrollback", session).await;
                if text(&shown.unwrap()).contains(PRINTED) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        };
        let printed = tokio::time::timeout(Duration::from_secs(30), printed);
        printed.await.unwrap();
        lock(&written).clear();
        core.finalize_transcripts();
        let expected: &[&str] = if keeps_transcripts {
            &[PRINTED, "drained"]
        } else {
            &[]
        };
        assert_eq!(*lock(&written), expected);
    }
    assert_eq!(log.about("transcripts"), [""; 0]);
}

/// The app goes on, and so do the other terminals.
#[tokio::test]
async fn a_call_that_fails_is_lost_alone_and_said_in_the_log() {
    let log = Log::default();
    let on_core = log.clone();
    let core = PtyHostCore::start(move || {
        // For as long as the thread lives.
        std::mem::forget(on_core.hear());
        parts_with(no_events(), None, Box::new(Breaks))
    })
    .unwrap();
    let lost = asked(&core, "spawn", spawn_params(json!({}))).await;
    assert!(lost.is_err(), "{lost:?}");
    assert_eq!(asked(&core, "ping", json!({})).await.unwrap(), "pong");
    assert_eq!(
        log.about("panicked"),
        [
            "ERROR [pty-host] a call to the terminals panicked, and nothing came of it: the starter \
             broke"
        ]
    );
}

#[tokio::test]
async fn a_core_that_ended_answers_so_and_says_that_the_transcripts_may_be_short() {
    let log = Log::default();
    let on_core = log.clone();
    let core = PtyHostCore::start(move || -> CoreParts<ScreenGrid> {
        // For as long as the thread lives.
        std::mem::forget(on_core.hear());
        panic!("no parts")
    })
    .unwrap();
    let _heard = log.hear();
    let answer = asked(&core, "ping", json!({})).await;
    assert_eq!(answer.unwrap_err().message, "The pty host core has ended");
    assert_eq!(core.live_child_count(), 0);
    core.finalize_transcripts();
    assert_eq!(
        log.about("transcripts"),
        ["WARN [pty-host] the transcripts were not all written when the app quit"]
    );
    // The thread says why after it has let go of the calls.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while log.about("ended on a panic").is_empty() {
        assert!(std::time::Instant::now() < deadline, "{:?}", log.lines());
        std::thread::yield_now();
    }
    assert_eq!(
        log.about("ended on a panic"),
        ["ERROR [pty-host] the terminals ended on a panic: no parts"]
    );
}
