//! Whose turn it is on a page, and what its pane hears: the cases of `guest-drive-queue.test.ts`,
//! `agent-input-burst.test.ts`, `agent-input-arm-order.test.ts` and `guest-crash-state.test.ts`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_sessions::drive::agent_input::{
    AGENT_INPUT_ARM_WAIT, AGENT_INPUT_BURST_QUIET, AgentInputSignal,
};
use kangentic_browser_sessions::drive::drive_queue::{GUEST_DRIVE_WAIT_TIMEOUT, GuestDriveQueues};
use kangentic_browser_sessions::registry::guest_stores::GuestCrashes;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::{Instant, advance, sleep};

type Log = Arc<Mutex<Vec<&'static str>>>;

const SECOND: Duration = Duration::from_secs(1);

fn read(log: &Log) -> Vec<&'static str> {
    log.lock().unwrap().clone()
}

/// Lets every task that can run do so, with no time passing.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn runs_one_call_at_a_time_in_order_and_other_pages_beside_it() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    let (log, held) = (Log::default(), Arc::new(Notify::new()));
    let first = tokio::spawn({
        let (queues, log, held) = (queues.clone(), log.clone(), held.clone());
        async move {
            let body = async move {
                log.lock().unwrap().push("first starts");
                held.notified().await;
                log.lock().unwrap().push("first ends");
            };
            queues.run(7, GUEST_DRIVE_WAIT_TIMEOUT, body, || {}).await
        }
    });
    settle().await;
    let mut others = Vec::new();
    for (guest, name) in [(7, "second"), (7, "third"), (8, "other page")] {
        let (queues, log) = (queues.clone(), log.clone());
        others.push(tokio::spawn(async move {
            let body = async move { log.lock().unwrap().push(name) };
            queues
                .run(guest, GUEST_DRIVE_WAIT_TIMEOUT, body, || {})
                .await
        }));
        settle().await;
    }
    assert_eq!(read(&log), ["first starts", "other page"]);
    assert_eq!((queues.depth(7), queues.depth(8)), (3, 0));

    held.notify_one();
    first.await.unwrap().unwrap();
    for other in others {
        other.await.unwrap().unwrap();
    }
    settle().await;
    assert_eq!(
        read(&log),
        [
            "first starts",
            "other page",
            "first ends",
            "second",
            "third"
        ]
    );
    assert_eq!(queues.depth(7), 0);
}

#[tokio::test(start_paused = true)]
async fn refuses_a_call_that_waits_too_long_and_never_runs_it() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    let (log, held) = (Log::default(), Arc::new(Notify::new()));
    let holder = tokio::spawn({
        let (queues, held) = (queues.clone(), held.clone());
        async move {
            queues
                .run(7, SECOND, async move { held.notified().await }, || {})
                .await
        }
    });
    settle().await;
    let late = log.clone();
    let queued = queues
        .run(
            7,
            SECOND,
            async move { late.lock().unwrap().push("ran") },
            || {},
        )
        .await
        .unwrap_err();
    assert!(!queued.body_started);
    assert_eq!(queued.waited_ms, 1000);
    // The one that holds the page is told that it may still complete.
    assert!(holder.await.unwrap().unwrap_err().body_started);

    held.notify_one();
    settle().await;
    assert_eq!(read(&log), [""; 0]);
    assert_eq!(queues.depth(7), 0);
    assert_eq!(
        queues.run(7, SECOND, async { "after" }, || {}).await,
        Ok("after")
    );
}

#[tokio::test(start_paused = true)]
async fn finishes_a_call_whose_caller_went_away() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    let log = Log::default();
    let caller = tokio::spawn({
        let (queues, log) = (queues.clone(), log.clone());
        async move {
            let body = async move {
                sleep(SECOND).await;
                log.lock().unwrap().push("typed");
            };
            queues.run(7, GUEST_DRIVE_WAIT_TIMEOUT, body, || {}).await
        }
    });
    settle().await;
    caller.abort();
    queues
        .run(7, GUEST_DRIVE_WAIT_TIMEOUT, async {}, || {})
        .await
        .unwrap();
    assert_eq!(read(&log), ["typed"]);
}

#[tokio::test(start_paused = true)]
async fn drops_a_late_call_whose_caller_went_away() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    let log = Log::default();
    let holder = {
        let queues = queues.clone();
        tokio::spawn(async move {
            queues
                .run(7, GUEST_DRIVE_WAIT_TIMEOUT, sleep(SECOND * 3), || {})
                .await
        })
    };
    settle().await;
    for (limit, name) in [(SECOND, "late"), (GUEST_DRIVE_WAIT_TIMEOUT, "in time")] {
        let (queues, log) = (queues.clone(), log.clone());
        let caller = tokio::spawn(async move {
            let body = async move { log.lock().unwrap().push(name) };
            queues.run(7, limit, body, || {}).await
        });
        settle().await;
        caller.abort();
    }
    holder.await.unwrap().unwrap();
    settle().await;
    assert_eq!(read(&log), ["in time"]);
    assert_eq!(queues.depth(7), 0);
}

#[tokio::test]
async fn passes_a_panic_on_and_frees_the_page() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    let failed = tokio::spawn({
        let queues = queues.clone();
        async move {
            queues
                .run(7, SECOND, async { panic!("body failed") }, || {})
                .await
        }
    });
    assert!(failed.await.unwrap_err().is_panic());
    assert_eq!(
        queues.run(7, SECOND, async { "after" }, || {}).await,
        Ok("after")
    );
}

/// The page is the user's again once the last call is done, whatever its caller was told.
#[tokio::test(start_paused = true)]
async fn says_when_a_page_has_no_call_left() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    let log = Log::default();
    let say = |word: &'static str| {
        let log = log.clone();
        move || log.lock().unwrap().push(word)
    };
    let (first, second) = tokio::join!(
        queues.run(7, SECOND, sleep(SECOND / 2), say("after the first")),
        queues.run(7, SECOND, async {}, say("after the second")),
    );
    assert!(first.is_ok() && second.is_ok());
    assert_eq!(read(&log), ["after the second"]);

    // It follows the work and not the answer.
    let late = queues.run(7, SECOND, sleep(SECOND * 2), say("after the long one"));
    assert!(late.await.unwrap_err().body_started);
    assert_eq!(read(&log).len(), 1);
    sleep(SECOND + Duration::from_millis(1)).await;
    assert_eq!(read(&log).last(), Some(&"after the long one"));

    // One that never ran counts too: the one before it saw it waiting.
    let after_panic = say("after a panic");
    let failed = tokio::spawn({
        let queues = queues.clone();
        async move {
            let body = async { panic!("body failed") };
            queues.run(7, SECOND, body, after_panic).await
        }
    });
    assert!(failed.await.is_err());
    assert_eq!(read(&log).last(), Some(&"after a panic"));
    let holds = queues.run(7, SECOND * 3, sleep(SECOND * 2), say("after the holder"));
    let given_up = queues.run(7, SECOND, async {}, say("after the one that gave up"));
    let (held, refused) = tokio::join!(holds, given_up);
    assert!(held.is_ok() && !refused.unwrap_err().body_started);
    settle().await;
    assert_eq!(read(&log).last(), Some(&"after the one that gave up"));
    assert_eq!(read(&log).len(), 4);
}

#[tokio::test(start_paused = true)]
async fn works_on_a_page_only_while_it_has_no_call() {
    let queues = Arc::new(GuestDriveQueues::new(Handle::current()));
    assert_eq!(queues.while_idle(7, || "idle"), Some("idle"));
    let running = queues.run(7, SECOND, sleep(SECOND / 2), || {});
    let (_, (this, other)) = tokio::join!(running, async {
        settle().await;
        (
            queues.while_idle(7, || "idle"),
            queues.while_idle(8, || "idle"),
        )
    });
    assert_eq!((this, other), (None, Some("idle")));
    assert_eq!(queues.while_idle(7, || "idle"), Some("idle"));
}

struct Pane {
    signal: Arc<AgentInputSignal>,
    heard: Arc<Mutex<Vec<(u32, bool)>>>,
}

fn pane() -> Pane {
    let signal = Arc::new(AgentInputSignal::new(Handle::current()));
    let heard: Arc<Mutex<Vec<(u32, bool)>>> = Arc::default();
    let log = heard.clone();
    signal.set_sender(Some(Arc::new(move |guest, is_active| {
        log.lock().unwrap().push((guest, is_active));
    })));
    Pane { signal, heard }
}

impl Pane {
    fn call(&self, guest: u32) {
        drop(self.signal.begin(guest, false));
        self.signal.end(guest);
    }

    async fn pass(&self, time: Duration) {
        settle().await;
        advance(time).await;
        settle().await;
    }

    fn heard(&self) -> Vec<(u32, bool)> {
        self.heard.lock().unwrap().clone()
    }
}

#[tokio::test(start_paused = true)]
async fn tells_a_pane_about_a_burst_and_not_about_each_call() {
    let pane = pane();
    let millisecond = Duration::from_millis(1);
    for _ in 0..5 {
        pane.call(1);
        pane.pass(Duration::from_millis(200)).await;
    }
    assert_eq!(pane.heard(), [(1, true)]);
    pane.call(2);
    pane.pass(AGENT_INPUT_BURST_QUIET - millisecond).await;
    assert_eq!(pane.heard(), [(1, true), (2, true), (1, false)]);
    // The quiet end belongs to the burst: a key typed now still is the user's.
    assert!(pane.signal.is_driving(2));
    pane.pass(millisecond * 2).await;
    assert_eq!(pane.heard().last(), Some(&(2, false)));
    assert!(!pane.signal.is_driving(2));
}

#[tokio::test(start_paused = true)]
async fn ends_no_burst_while_a_call_runs() {
    let pane = pane();
    pane.signal.end(1);
    drop(pane.signal.begin(1, false));
    drop(pane.signal.begin(1, false));
    pane.signal.end(1);
    pane.pass(AGENT_INPUT_BURST_QUIET * 2).await;
    assert_eq!(pane.heard(), [(1, true)]);
    pane.signal.end(1);
    pane.pass(AGENT_INPUT_BURST_QUIET * 2).await;
    assert_eq!(pane.heard(), [(1, true), (1, false)]);
}

#[tokio::test(start_paused = true)]
async fn does_what_was_asked_for_after_the_burst_once() {
    let pane = pane();
    let ran = Log::default();
    let say = |word: &'static str| {
        let ran = ran.clone();
        move || ran.lock().unwrap().push(word)
    };
    assert!(!pane.signal.after_burst(1, say("no burst")));
    drop(pane.signal.begin(1, false));
    assert!(pane.signal.after_burst(1, say("the first")));
    assert!(pane.signal.after_burst(1, say("the last")));
    assert!(!pane.signal.after_burst(2, say("another page")));
    pane.signal.end(1);
    pane.pass(AGENT_INPUT_BURST_QUIET / 2).await;
    // A call in the quiet end goes on with the burst, and with what waits for its end.
    pane.call(1);
    pane.pass(AGENT_INPUT_BURST_QUIET * 3 / 4).await;
    assert_eq!(read(&ran), [""; 0]);
    pane.pass(AGENT_INPUT_BURST_QUIET).await;
    assert_eq!(read(&ran), ["the last"]);
    assert_eq!(pane.heard(), [(1, true), (1, false)]);

    pane.call(1);
    pane.pass(AGENT_INPUT_BURST_QUIET * 2).await;
    assert_eq!(read(&ran), ["the last"]);
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_pane_once_a_burst_and_two_seconds_at_most() {
    let pane = pane();
    assert!(
        pane.signal.begin(1, false).is_none(),
        "a hidden page has no pane to answer"
    );

    let began = Instant::now();
    let silent = pane.signal.begin(2, true).unwrap();
    silent.wait().await;
    assert_eq!(began.elapsed(), AGENT_INPUT_ARM_WAIT);

    let began = Instant::now();
    let answered = pane.signal.begin(3, true).unwrap();
    pane.signal.note_armed(3);
    answered.wait().await;
    assert_eq!(began.elapsed(), Duration::ZERO);
    assert!(
        pane.signal.begin(3, true).is_none(),
        "a burst is announced once"
    );

    pane.signal.set_sender(None);
    assert!(pane.signal.begin(4, true).is_none(), "nobody was told");
}

#[test]
fn remembers_why_a_page_stopped_and_says_each_change() {
    let crashes = GuestCrashes::default();
    let changes = Arc::new(AtomicUsize::new(0));
    let count = changes.clone();
    crashes.set_listener(Some(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    })));
    crashes.note_cleared(1);
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    crashes.note_stopped(1, "oom");
    assert_eq!(crashes.reason(1).as_deref(), Some("oom"));
    crashes.note_cleared(1);
    assert_eq!(crashes.reason(1), None);
    assert_eq!(changes.load(Ordering::SeqCst), 2);
}

/// A pane that hears of the next page while it still takes the last news would get an end before its start.
#[tokio::test(start_paused = true)]
async fn news_of_a_page_waits_until_the_news_before_it_is_taken() {
    let signal = Arc::new(AgentInputSignal::new(Handle::current()));
    let heard = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let (hears, again) = (Arc::clone(&heard), Arc::downgrade(&signal));
    signal.set_sender(Some(Arc::new(move |guest, _| {
        hears.lock().unwrap().push(format!("{guest} starts"));
        if let Some(signal) = again.upgrade().filter(|_| guest == 1) {
            drop(signal.begin(2, false));
        }
        hears.lock().unwrap().push(format!("{guest} ends"));
    })));
    drop(signal.begin(1, false));
    assert_eq!(
        *heard.lock().unwrap(),
        ["1 starts", "1 ends", "2 starts", "2 ends"]
    );
}

#[test]
fn a_call_given_up_before_its_turn_came_up_never_runs() {
    // The calls run on a runtime that stands still until it is driven, so the caller gives up first.
    let pages = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let caller = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let queues = GuestDriveQueues::new(pages.handle().clone());
    let log = Log::default();
    let late = log.clone();
    let wait = Duration::from_millis(1);
    let body = async move { late.lock().unwrap().push("ran") };
    let refused = caller.block_on(queues.run(7, wait, body, || {}));
    assert!(!refused.unwrap_err().body_started);
    // Now the call is taken up.
    pages.block_on(async {
        while queues.depth(7) > 0 {
            tokio::task::yield_now().await;
        }
    });
    assert_eq!(read(&log), [""; 0]);
}

#[test]
fn a_call_sent_while_the_app_ends_is_answered() {
    let ended = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let queues = GuestDriveQueues::new(ended.handle().clone());
    drop(ended);
    let caller = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let refused = caller.block_on(queues.run(7, SECOND, async {}, || {}));
    assert!(!refused.unwrap_err().body_started);
}
