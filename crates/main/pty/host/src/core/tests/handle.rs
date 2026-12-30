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

#[tokio::test]
async fn another_thread_counts_what_runs_and_has_the_transcripts_written() {
    let log = Log::default();
    let _heard = log.hear();
    for keeps_transcripts in [true, false] {
        let core = PtyHostCore::start(move || {
            let terminals = Box::new(FakeTerminals::default());
            let mut parts = parts_with(no_events(), None, terminals);
            if !keeps_transcripts {
                parts.deps.transcripts = None;
            }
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
        core.finalize_transcripts();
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
