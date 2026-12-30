//! A screenshot of a pane nobody can see: it is kept drawing for as long as the capture runs, and a capture
//! that gets no frame ends by itself and says why.
//!
//! The cases are those of the original's `guest-capture-hold`, `browser-screenshot-timeout` and
//! `browser-capture-host-gap-mark` tests. The texts for the agent are in the recording `screenshot-timeout`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kangentic_browser_cdp::{
    CaptureDocumentCommits as Commits, CaptureHoldOutcome as Outcome, CaptureHostState as Host,
    CapturePageFact as Fact, CommandError, CpuSpeedLimit, DriverError, FrameOptions,
    HoldSettlement as Hold, MAX_CAPTURE_RESTARTS, PAGE_ANSWER_MIN_WAIT, PageDriver, PageEvent,
    SCREENSHOT_TIMEOUT, Screenshot, ScreenshotImage, ScreenshotNotCompositedError,
    ScreenshotOptions, Started, WindowState,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::sleep;

use super::fake_page::{FakePage, ReplyRule};

const VISIBLE: Option<WindowState> = Some(WindowState {
    minimized: false,
    visible: true,
});
const MINIMIZED: Option<WindowState> = Some(WindowState {
    minimized: true,
    visible: false,
});
const HIDDEN: Option<WindowState> = Some(WindowState {
    minimized: false,
    visible: false,
});
const AS_SHOWN: FrameOptions = FrameOptions {
    stay_hidden: false,
    stay_awake: false,
};
const AS_HIDDEN: FrameOptions = FrameOptions {
    stay_hidden: true,
    stay_awake: false,
};

type Shot = Started<Result<Option<Screenshot>, DriverError>>;

fn never() -> ReplyRule {
    ReplyRule {
        never: true,
        ..ReplyRule::default()
    }
}

fn refused(message: &str) -> ReplyRule {
    ReplyRule {
        refuse: Some(message.into()),
        ..ReplyRule::default()
    }
}

fn image(base64: &str) -> ReplyRule {
    ReplyRule {
        value: Some(json!({ "data": base64 })),
        ..ReplyRule::default()
    }
}

fn after(milliseconds: u64, rule: ReplyRule) -> ReplyRule {
    ReplyRule {
        after_ms: Some(milliseconds),
        ..rule
    }
}

fn milliseconds(count: u64) -> Duration {
    Duration::from_millis(count)
}

struct Pane {
    page: FakePage,
    driver: PageDriver,
}

/// Whether this is the question a capture asks to learn if the page answers at all.
fn is_question(method: &str, params: &Value) -> bool {
    method == "Runtime.evaluate" && params["expression"] == "1"
}

impl Pane {
    fn in_window(window: Option<WindowState>) -> Self {
        let page = FakePage::new(Vec::new());
        page.change(|state| state.window = window);
        let driver = PageDriver::new(
            Arc::new(page.clone()),
            Arc::new(page.clone()),
            Handle::current(),
        );
        assert!(driver.attach());
        Self { page, driver }
    }

    /// `attempt` answers each capture, numbered from 0. The page itself is idle and answers at once.
    fn capturing(
        window: Option<WindowState>,
        attempt: impl Fn(usize) -> ReplyRule + Send + Sync + 'static,
    ) -> Self {
        Self::asked(window, attempt, |_| ReplyRule::default())
    }

    /// `question` answers each question a capture asks the page, numbered from 0.
    fn asked(
        window: Option<WindowState>,
        attempt: impl Fn(usize) -> ReplyRule + Send + Sync + 'static,
        question: impl Fn(usize) -> ReplyRule + Send + Sync + 'static,
    ) -> Self {
        let pane = Self::in_window(window);
        let (attempts, questions) = (AtomicUsize::new(0), AtomicUsize::new(0));
        pane.page.change(|state| {
            state.script = Some(Arc::new(move |method, params| {
                if method == "Page.captureScreenshot" {
                    return Some(attempt(attempts.fetch_add(1, Ordering::Relaxed)));
                }
                is_question(method, params)
                    .then(|| question(questions.fetch_add(1, Ordering::Relaxed)))
            }));
        });
        pane
    }

    fn shoot(&self) -> Shot {
        self.driver.screenshot(false, ScreenshotOptions::new(None))
    }

    fn captures_sent(&self) -> usize {
        self.page.sent("Page.captureScreenshot").len()
    }

    /// How often the window and the page were asked for a frame.
    fn frames(&self) -> (usize, usize) {
        self.page.change(|state| {
            let of_host = state.frames.iter().filter(|frame| frame.of_host).count();
            (of_host, state.frames.len() - of_host)
        })
    }

    /// Nothing of the capture is left running.
    async fn assert_let_go(&self) {
        assert_eq!(self.page.commit_listeners(), 0);
        let (frames, commands) = (self.frames(), self.page.commands().len());
        sleep(SCREENSHOT_TIMEOUT * 2).await;
        assert_eq!(
            (self.frames(), self.page.commands().len()),
            (frames, commands)
        );
    }
}

fn base64_of(result: Result<Option<Screenshot>, DriverError>) -> String {
    match result.unwrap().unwrap().image {
        ScreenshotImage::Inline { base64 } => base64,
        ScreenshotImage::File { .. } => panic!("the image went to a file"),
    }
}

async fn timeout_of(shot: Shot) -> ScreenshotNotCompositedError {
    match shot.await {
        Err(DriverError::ScreenshotNotComposited(error)) => *error,
        other => panic!("the capture did not time out: {other:?}"),
    }
}

/// One frame before the capture is the version that failed: it was over before the capture needed frames.
#[tokio::test(start_paused = true)]
async fn asks_both_sides_for_frames_until_it_is_dropped() {
    // A covered window still says it is visible.
    for (window, host_state) in [(MINIMIZED, Host::Minimized), (VISIBLE, Host::Visible)] {
        let pane = Pane::in_window(window);
        let hold = pane.driver.hold_guest_rendering();
        assert_eq!(
            (hold.outcome, hold.host_state),
            (Outcome::Armed, host_state)
        );
        assert_eq!(
            pane.frames(),
            (1, 1),
            "the first frames are asked for at once"
        );
        sleep(milliseconds(100)).await;
        let (of_host, of_page) = pane.frames();
        assert!(of_host > 3 && of_page > 3, "{of_host} and {of_page}");
        drop(hold);
        pane.assert_let_go().await;
        // Counting the window as shown flips its own visibility in the middle of the user's work.
        pane.page.change(|state| {
            for frame in &state.frames {
                assert_eq!(
                    frame.options,
                    if frame.of_host { AS_HIDDEN } else { AS_SHOWN }
                );
            }
        });
    }
}

/// A frame asked for there never comes, and keeps its count until the window is back.
#[tokio::test(start_paused = true)]
async fn asks_nothing_of_a_window_hidden_outright() {
    for (window, host_state) in [(HIDDEN, Host::Hidden), (None, Host::None)] {
        let pane = Pane::in_window(window);
        let hold = pane.driver.hold_guest_rendering();
        sleep(milliseconds(100)).await;
        assert_eq!(
            (hold.outcome, hold.host_state),
            (Outcome::SkippedHidden, host_state)
        );
        assert_eq!(pane.frames(), (0, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn stops_asking_a_side_that_does_not_answer() {
    let pane = Pane::in_window(VISIBLE);
    pane.page.change(|state| {
        state.host_draws = false;
        state.page_draws = false;
    });
    let _hold = pane.driver.hold_guest_rendering();
    sleep(milliseconds(1000)).await;
    assert_eq!(pane.frames(), (2, 2));
}

#[tokio::test(start_paused = true)]
async fn holds_a_page_with_its_own_window_only_while_that_is_minimized() {
    for window in [None, VISIBLE, HIDDEN] {
        let pane = Pane::in_window(window);
        pane.page.change(|state| state.has_host = false);
        let hold = pane.driver.hold_guest_rendering();
        sleep(milliseconds(100)).await;
        assert_eq!(
            (hold.outcome, hold.host_state),
            (Outcome::NoHost, Host::None)
        );
        assert_eq!(pane.frames(), (0, 0));
    }

    let pane = Pane::in_window(MINIMIZED);
    pane.page.change(|state| state.has_host = false);
    let hold = pane.driver.hold_guest_rendering();
    sleep(milliseconds(100)).await;
    assert_eq!(
        (hold.outcome, hold.host_state),
        (Outcome::Armed, Host::Minimized)
    );
    let settlement = hold.settlement();
    assert_eq!(
        (settlement.host, settlement.guest),
        (Hold::Settled, Hold::None)
    );
    pane.page.change(|state| {
        assert!(state.frames.len() > 3);
        assert!(state.frames.iter().all(|frame| frame.options == AS_HIDDEN));
    });
    drop(hold);
    pane.assert_let_go().await;
}

#[tokio::test(start_paused = true)]
async fn holds_the_pane_for_the_length_of_a_capture() {
    let pane = Pane::capturing(MINIMIZED, |_| after(60, image("UE5H")));
    assert_eq!(base64_of(pane.shoot().await), "UE5H");
    let commands = pane.page.commands();
    let capture = commands
        .iter()
        .position(|command| command["method"] == "Page.captureScreenshot")
        .unwrap();
    pane.page.change(|state| {
        assert!(state.frames[0].commands_before <= capture);
        assert!(
            state
                .frames
                .iter()
                .filter(|frame| frame.commands_before > capture)
                .count()
                > 3
        );
    });
    pane.assert_let_go().await;
}

#[tokio::test(start_paused = true)]
async fn ends_with_the_newest_attempt_when_it_fails() {
    let pane = Pane::capturing(VISIBLE, |_| refused("detached"));
    let shot = pane.shoot();
    assert_eq!(shot.await.unwrap_err().to_string(), "detached");
    assert_eq!(pane.page.at(), 0);
    pane.assert_let_go().await;

    // The one it replaced never answers.
    let pane = Pane::capturing(VISIBLE, |attempt| {
        if attempt == 0 {
            never()
        } else {
            refused("target gone")
        }
    });
    let shot = pane.shoot();
    sleep(milliseconds(5)).await;
    pane.page.commit_document();
    assert_eq!(shot.await.unwrap_err().to_string(), "target gone");
    assert_eq!((pane.page.at(), pane.captures_sent()), (5, 2));
    pane.assert_let_go().await;
}

/// A capture under way when the page commits a new document never answers.
#[tokio::test(start_paused = true)]
async fn takes_the_capture_again_when_a_new_document_comes() {
    // The replaced attempt hangs, or fails once its document is gone. Neither ends the capture.
    for replaced in [never(), after(10, refused("target closed"))] {
        let pane = Pane::capturing(VISIBLE, move |attempt| {
            if attempt == 0 {
                replaced.clone()
            } else {
                after(50, image("QUZU"))
            }
        });
        let shot = pane.shoot();
        sleep(milliseconds(7)).await;
        pane.page.commit_document();
        assert_eq!(base64_of(shot.await), "QUZU");
        assert_eq!((pane.page.at(), pane.captures_sent()), (57, 2));
        pane.assert_let_go().await;
    }
}

#[tokio::test(start_paused = true)]
async fn stops_starting_over_past_the_cap() {
    for (documents, expected) in [
        (0, Commits::None),
        (1, Commits::Restarted),
        (MAX_CAPTURE_RESTARTS, Commits::Restarted),
        (MAX_CAPTURE_RESTARTS + 1, Commits::OverCap),
        (MAX_CAPTURE_RESTARTS + 3, Commits::OverCap),
    ] {
        let pane = Pane::capturing(VISIBLE, |_| never());
        let shot = pane.shoot();
        for _ in 0..documents {
            sleep(milliseconds(100)).await;
            pane.page.commit_document();
        }
        assert_eq!(
            timeout_of(shot).await.diagnostics.document_commits,
            expected
        );
        assert_eq!(pane.page.at(), 5000, "new documents share the one limit");
        let sent = usize::try_from(1 + documents.min(MAX_CAPTURE_RESTARTS)).unwrap();
        assert_eq!(pane.captures_sent(), sent);
        pane.assert_let_go().await;
    }
}

/// The question goes out after the capture, so it never holds one up, and once more halfway.
#[tokio::test(start_paused = true)]
async fn asks_the_page_beside_a_capture() {
    let pane = Pane::capturing(VISIBLE, |_| never());
    timeout_of(pane.shoot()).await;
    let commands = pane.page.commands();
    let is_capture = |command: &Value| command["method"] == "Page.captureScreenshot";
    let capture = commands.iter().position(is_capture).unwrap();
    let question = |at: u64| {
        json!({
            "at": at, "session": "", "method": "Runtime.evaluate",
            "params": { "expression": "1", "returnByValue": true },
        })
    };
    let expected = [
        json!({
            "at": 0, "session": "", "method": "Page.captureScreenshot",
            "params": { "format": "png", "captureBeyondViewport": false },
        }),
        question(0),
        question(2500),
    ];
    assert_eq!(commands[capture..], expected);
}

/// The agent is told what to do next from these.
#[tokio::test(start_paused = true)]
async fn says_what_the_page_was_doing() {
    let torn_down = || Err(CommandError::new("Object has been destroyed"));
    type Question = fn(usize) -> ReplyRule;
    let answers: Question = |_| ReplyRule::default();
    let cases: [(Result<bool, CommandError>, Question, Fact, Fact); 6] = [
        (Ok(false), answers, Fact::No, Fact::Yes),
        (Ok(true), answers, Fact::Yes, Fact::Yes),
        (Ok(false), |_| never(), Fact::No, Fact::No),
        // The page has just answered when a capture starts. The question halfway catches the rest.
        (
            Ok(false),
            |question| {
                if question == 0 {
                    ReplyRule::default()
                } else {
                    never()
                }
            },
            Fact::No,
            Fact::No,
        ),
        (
            Ok(false),
            |_| refused("target closed"),
            Fact::No,
            Fact::Unknown,
        ),
        (
            torn_down(),
            |_| refused("Object has been destroyed"),
            Fact::Unknown,
            Fact::Unknown,
        ),
    ];
    for (loading, question, page_loading, page_answered) in cases {
        let pane = Pane::asked(VISIBLE, |_| never(), question);
        pane.page.change(|state| state.loading = loading);
        let diagnostics = timeout_of(pane.shoot()).await.diagnostics;
        assert_eq!(pane.page.at(), 5000);
        assert_eq!(
            (diagnostics.page_loading, diagnostics.page_answered),
            (page_loading, page_answered)
        );
        pane.assert_let_go().await;
    }
}

/// A slow computer needs a while to answer, so a new document's silence counts only once it is old enough.
#[tokio::test(start_paused = true)]
async fn gives_a_new_document_time_to_answer() {
    for (before_the_limit, expected) in [
        (PAGE_ANSWER_MIN_WAIT - milliseconds(1), Fact::Unknown),
        (PAGE_ANSWER_MIN_WAIT, Fact::No),
    ] {
        // The document it replaced answered both times.
        let pane = Pane::asked(
            VISIBLE,
            |_| never(),
            |question| {
                if question < 2 {
                    ReplyRule::default()
                } else {
                    never()
                }
            },
        );
        let shot = pane.shoot();
        sleep(SCREENSHOT_TIMEOUT - before_the_limit).await;
        pane.page.commit_document();
        let diagnostics = timeout_of(shot).await.diagnostics;
        assert_eq!(
            (diagnostics.document_commits, diagnostics.page_answered),
            (Commits::Restarted, expected)
        );
    }
}

/// Tells a window that stopped drawing from a capture that hung by itself.
#[tokio::test(start_paused = true)]
async fn says_which_side_gave_frames() {
    let (settled, nothing) = (Hold::Settled, Hold::None);
    for (window, host_draws, page_draws, expected) in [
        (
            VISIBLE,
            false,
            false,
            (Outcome::Armed, Host::Visible, nothing, nothing),
        ),
        (
            VISIBLE,
            true,
            true,
            (Outcome::Armed, Host::Visible, settled, settled),
        ),
        (
            VISIBLE,
            false,
            true,
            (Outcome::Armed, Host::Visible, nothing, settled),
        ),
        (
            VISIBLE,
            true,
            false,
            (Outcome::Armed, Host::Visible, settled, nothing),
        ),
        (
            MINIMIZED,
            false,
            true,
            (Outcome::Armed, Host::Minimized, nothing, settled),
        ),
        // Both would answer, so this can only come from never asking.
        (
            HIDDEN,
            true,
            true,
            (Outcome::SkippedHidden, Host::Hidden, nothing, nothing),
        ),
        (
            None,
            true,
            true,
            (Outcome::SkippedHidden, Host::None, nothing, nothing),
        ),
    ] {
        let pane = Pane::capturing(window, |_| never());
        pane.page.change(|state| {
            state.host_draws = host_draws;
            state.page_draws = page_draws;
        });
        let found = timeout_of(pane.shoot()).await.diagnostics;
        assert_eq!(
            (
                found.hold,
                found.host_state,
                found.host_hold,
                found.guest_hold
            ),
            expected
        );
    }
}

#[tokio::test(start_paused = true)]
async fn blames_a_slowed_processor_for_a_page_with_no_window() {
    let pane = Pane::capturing(None, |_| never());
    pane.page.change(|state| {
        state.has_host = false;
        state.cpu_speed_limit = CpuSpeedLimit::Under50;
    });
    let error = timeout_of(pane.shoot()).await;
    assert_eq!(error.diagnostics.hold, Outcome::NoHost);
    assert!(error.diagnostics.is_cpu_limited());
    assert!(
        error
            .to_string()
            .contains("limiting the processor to under half its speed")
    );
}

/// A mark taken at the timeout would cover no time at all, and always say the app was running.
#[tokio::test(start_paused = true)]
async fn marks_the_start_of_the_capture() {
    let pane = Pane::capturing(VISIBLE, |_| never());
    pane.page.change(|state| state.gap = 3);
    let shot = pane.shoot();
    sleep(SCREENSHOT_TIMEOUT - milliseconds(1)).await;
    pane.page.change(|state| state.gap = 9);
    let error = timeout_of(shot).await;
    assert_eq!(error.host_gap_mark.0.downcast_ref::<u64>(), Some(&3));
    pane.page.change(|state| assert_eq!(state.gap_marks, 1));
}

/// Chromium may never answer a capture it lost. Waiting on for that answer would keep the page, and its
/// connection, for as long as the app runs.
#[tokio::test(start_paused = true)]
async fn lets_the_page_go_after_a_capture_that_was_never_answered() {
    let pane = Pane::asked(VISIBLE, |_| never(), |_| never());
    let page = Arc::new(pane.page.clone());
    let left = Arc::downgrade(&page);
    let driver = PageDriver::new(page, Arc::new(pane.page.clone()), Handle::current());
    assert!(driver.attach());
    let shot = driver.screenshot(false, ScreenshotOptions::new(None));
    sleep(milliseconds(100)).await;
    pane.page.commit_document();
    timeout_of(shot).await;
    drop(driver);
    sleep(milliseconds(1)).await;
    assert!(left.upgrade().is_none());
}

/// The browser can tell of a new document while the picture is being handed over.
#[tokio::test(start_paused = true)]
async fn a_document_that_comes_after_the_picture_asks_for_no_other() {
    let pane = Pane::capturing(VISIBLE, |_| after(50, image("QUZU")));
    let shot = pane.shoot();
    sleep(milliseconds(7)).await;
    let told = pane.page.commit_listener().unwrap();
    assert_eq!(base64_of(shot.await), "QUZU");
    told();
    assert_eq!(pane.captures_sent(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_late_word_of_an_old_connection_leaves_the_new_one_attached() {
    let pane = Pane::in_window(VISIBLE);
    let old = pane.page.listener().unwrap();
    pane.driver.detach();
    assert!(pane.driver.attach());
    old(PageEvent::Detached);
    assert!(pane.driver.is_attached());
}
