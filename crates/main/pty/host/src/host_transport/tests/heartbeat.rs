//! The heartbeat and what is reported about it, with the cases of `error-reporting-pty-behavior.test.ts` too.

use kangentic_agent_common::utility_process::stderr_tail::DEFAULT_STDERR_TAIL_BYTES;
use serde_json::Value;

use super::*;

/// How late the timer was in the report that led to the check for it.
const LATE_MS: i64 = 18_658;
const SLEPT_MS: i64 = 16 * 60 * 60 * 1_000;
const NO_HOLD: &str = "with no hold in the host";
const NOT_RUN: &str = "the OS did not run it";

/// A host that was just asked whether it still answers.
struct Beating {
    rig: Rig,
    ping: u64,
}

impl Beating {
    async fn with(setup: Setup) -> Self {
        let rig = Rig::ready(setup);
        settle().await;
        pass(5_000).await;
        let ping = rig.host().last_request();
        Self { rig, ping }
    }

    async fn new() -> Self {
        Self::with(Setup::default()).await
    }

    fn answers(&self) {
        self.rig.host().answers(self.ping, json!("pong"));
    }

    fn app_nap(&self, state: ProcessAppNapState) {
        self.rig.host().event(HostEvent::AppNapState { state });
    }

    /// The timer that finds the stall fires this much too late.
    async fn overdue_late(&self, late_ms: i64) {
        pass(5_000).await;
        self.rig.clock.jump(late_ms);
        pass(6_000).await;
    }

    /// The host says it holds off App Nap, and answers half a second after the stall was found.
    async fn held_host_answers_late(setup: Setup) -> Self {
        let beating = Self::with(setup).await;
        beating.app_nap(ProcessAppNapState::Held);
        pass(11_500).await;
        beating.answers();
        settle().await;
        beating
    }
}

#[tokio::test(start_paused = true)]
async fn an_answered_stall_says_how_late_it_was_and_what_held_the_host() {
    let beating = Beating::new().await;
    let rig = &beating.rig;
    for request in [exec(), HostRequest::GetDiagnostics {}, exec()] {
        rig.ask(request, Duration::from_secs(60));
    }
    pass(6_000).await;
    rig.host().writes(HELD);
    pass(5_000).await;
    assert!(has_logged("has not answered a heartbeat for 11 s"));
    assert!(rig.stalls().is_empty());
    pass(1_000).await;
    beating.answers();
    let (outcome, stall) = rig.only_stall();
    assert_eq!(outcome, "answered");
    assert_eq!(stall["unansweredMs"], 11_000);
    assert_eq!(stall["answeredAfterMs"], 12_000);
    assert_eq!(stall["neverAnswered"], false);
    assert_eq!(stall["inFlight"], json!(["exec", "getDiagnostics"]));
    assert_eq!(stall["heldStep"], HELD);
    let stderr = &rig.stalls()[0].contexts["utility_process"]["stderrTail"];
    assert_eq!(*stderr, format!("{EARLIER}\n{HELD}"));
}

#[tokio::test(start_paused = true)]
async fn a_host_that_never_answers_is_reported_when_the_question_runs_out() {
    let beating = Beating::new().await;
    beating.app_nap(ProcessAppNapState::None);
    beating.app_nap(ProcessAppNapState::Held);
    pass(6_000).await;
    // Lines about the operating system change nothing, because the host never came back.
    beating.rig.host().writes(NOT_SCHEDULED);
    beating.rig.host().writes(HELD);
    pass(9_000).await;
    let (outcome, stall) = beating.rig.only_stall();
    assert_eq!(outcome, "no_answer");
    assert_eq!(stall["answeredAfterMs"], Value::Null);
    assert_eq!(stall["neverAnswered"], true);
    assert_eq!(stall["timerLateMs"], 0);
    assert_eq!(stall["heldStep"], HELD);
    assert_eq!(stall["hostAppNapActivity"], "held");
    assert!(lock(&beating.rig.events).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_host_that_never_answers_is_reported_whatever_the_system_did() {
    let beating = Beating::new().await;
    beating.app_nap(ProcessAppNapState::Held);
    pass(6_000).await;
    beating.rig.host().writes(NOT_SCHEDULED);
    pass(9_000).await;
    let (outcome, stall) = beating.rig.only_stall();
    assert_eq!(outcome, "no_answer");
    assert_eq!(stall["heldStep"], Value::Null);
    assert!(!has_logged(NOT_RUN));
}

#[tokio::test(start_paused = true)]
async fn the_next_host_has_not_said_anything_about_app_nap() {
    let beating = Beating::new().await;
    beating.app_nap(ProcessAppNapState::Held);
    beating.rig.host().exits(1);
    pass(1).await;
    assert_eq!(beating.rig.starts(), 2);
    beating.rig.host().says(FromHost::Ready);
    settle().await;
    pass(20_000).await;
    let (_, stall) = beating.rig.only_stall();
    assert_eq!(stall["hostAppNapActivity"], "unreported");
}

#[tokio::test(start_paused = true)]
async fn an_exit_is_reported_once_the_host_s_last_lines_are_read() {
    let beating = Beating::new().await;
    pass(11_000).await;
    let stderr = beating.rig.host().keeps_stderr_open();
    beating.rig.host().exits(1);
    settle().await;
    assert!(beating.rig.stalls().is_empty());
    stderr.append_text(HELD);
    stderr.mark_stream_ended();
    settle().await;
    let (outcome, stall) = beating.rig.only_stall();
    assert_eq!(outcome, "host_exited");
    assert_eq!(stall["neverAnswered"], true);
    assert_eq!(stall["heldStep"], HELD);
}

#[tokio::test(start_paused = true)]
async fn a_line_from_before_the_stall_names_no_step() {
    let rig = Rig::ready(Setup::default());
    rig.host().writes(HELD);
    settle().await;
    pass(20_000).await;
    let (_, stall) = rig.only_stall();
    assert_eq!(stall["heldStep"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn an_answer_in_time_is_no_stall_and_a_second_stall_is_not_told() {
    let beating = Beating::new().await;
    let rig = &beating.rig;
    pass(10_000).await;
    beating.answers();
    settle().await;
    assert!(rig.stalls().is_empty());
    for _ in 0..2 {
        pass(5_000).await;
        let ping = rig.host().last_request();
        pass(12_000).await;
        rig.host().answers(ping, json!("pong"));
        settle().await;
    }
    assert_eq!(rig.stalls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_error_to_the_question_is_reported_as_one_and_is_no_stall() {
    for waited_ms in [0, 12_000] {
        let beating = Beating::new().await;
        pass(waited_ms).await;
        let error = RemoteError::named("TypeError", "the handler broke");
        beating.rig.host().refuses(beating.ping, error.clone());
        settle().await;
        assert_eq!(*lock(&beating.rig.ping_failures), [error]);
        assert!(beating.rig.stalls().is_empty());
    }
    let beating = Beating::new().await;
    beating.rig.host().exits(1);
    settle().await;
    assert!(lock(&beating.rig.ping_failures).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_timer_a_little_late_is_named() {
    let beating = Beating::new().await;
    pass(10_999).await;
    beating.rig.clock.jump(700);
    pass(1).await;
    beating.answers();
    let (_, stall) = beating.rig.only_stall();
    assert_eq!(stall["timerLateMs"], 700);
}

#[tokio::test(start_paused = true)]
async fn a_question_that_spans_a_sleep_is_not_measured() {
    let beating = Beating::new().await;
    beating.overdue_late(SLEPT_MS).await;
    assert!(has_logged(
        "a heartbeat spanned 57600 s with main not running; not measured"
    ));
    beating.answers();
    pass(1_000).await;
    assert!(beating.rig.stalls().is_empty());
    assert!(!has_logged("answered a heartbeat after"));
    assert!(!has_logged("has not answered a heartbeat"));
}

#[tokio::test(start_paused = true)]
async fn a_host_still_frozen_after_the_sleep_is_found_by_the_next_question() {
    let beating = Beating::new().await;
    beating.overdue_late(SLEPT_MS).await;
    pass(24_000).await;
    let (outcome, stall) = beating.rig.only_stall();
    assert_eq!(outcome, "no_answer");
    assert_eq!(stall["timerLateMs"], 0);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_kept_at_quit_for_a_question_that_spans_a_sleep() {
    let beating = Beating::new().await;
    beating.overdue_late(SLEPT_MS).await;
    beating.rig.transport.shut_down(None);
    beating.rig.host().exits(0);
    settle().await;
    assert_eq!(beating.rig.stall_at_quit(), None);
    assert!(beating.rig.stalls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn up_to_a_minute_late_is_still_measured() {
    for (late_ms, reports) in [(61_000, 0), (59_000, 1)] {
        let beating = Beating::new().await;
        beating.overdue_late(late_ms).await;
        beating.rig.host().writes(HELD);
        beating.answers();
        pass(1_000).await;
        assert_eq!(beating.rig.stalls().len(), reports, "{late_ms}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_timer_without_a_hold_in_the_host_is_this_process_s_own() {
    // Whether the host answers, and how late the timer is, and whether it is reported.
    let cases = [
        (false, LATE_MS, false),
        (true, 8_000, false),
        (false, 5_001, false),
        (false, 5_000, true),
    ];
    for (answers, late_ms, is_reported) in cases {
        let beating = Beating::new().await;
        beating.overdue_late(late_ms).await;
        if answers {
            beating.answers();
        }
        pass(5_000).await;
        assert_eq!(!beating.rig.stalls().is_empty(), is_reported, "{late_ms}");
        assert_eq!(has_logged(NO_HOLD), !is_reported, "{late_ms}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_timer_with_a_hold_in_the_host_is_reported_once_its_line_had_time() {
    let beating = Beating::new().await;
    beating.overdue_late(LATE_MS).await;
    pass(4_000).await;
    assert!(beating.rig.stalls().is_empty());
    beating.rig.host().writes(HELD);
    pass(1_000).await;
    let (outcome, stall) = beating.rig.only_stall();
    assert_eq!(outcome, "no_answer");
    assert_eq!(stall["timerLateMs"], LATE_MS);
    assert_eq!(stall["heldStep"], HELD);
}

#[tokio::test(start_paused = true)]
async fn after_an_exit_the_end_of_the_stderr_decides_about_a_late_timer() {
    for is_held in [false, true] {
        let beating = Beating::new().await;
        beating.overdue_late(LATE_MS).await;
        let stderr = beating.rig.host().keeps_stderr_open();
        beating.rig.host().exits(1);
        if is_held {
            stderr.append_text(HELD);
        }
        pass(400).await;
        assert!(beating.rig.stalls().is_empty());
        stderr.mark_stream_ended();
        settle().await;
        assert_eq!(!beating.rig.stalls().is_empty(), is_held);
        assert_eq!(has_logged(NO_HOLD), !is_held);
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_line_since_the_question_is_a_hold_in_the_host() {
    let filler = format!("{}\n", "x".repeat(99)).repeat(DEFAULT_STDERR_TAIL_BYTES / 100);
    // What the host writes during the question, and whether the stall is reported.
    let cases = [
        ("", false),
        (HELD, true),
        (&format!("{filler}{HELD}"), true),
    ];
    for (written, is_reported) in cases {
        let rig = Rig::ready(Setup::default());
        rig.host().writes(HELD);
        settle().await;
        pass(5_000).await;
        let ping = rig.host().last_request();
        let beating = Beating { rig, ping };
        beating.overdue_late(LATE_MS).await;
        beating.rig.host().writes(written);
        // The old line is gone where the new one came with a lot of other text.
        let kept = beating.rig.host().stderr_text().matches(HELD).count();
        assert_eq!(kept, if written == HELD { 2 } else { 1 });
        pass(5_000).await;
        assert_eq!(!beating.rig.stalls().is_empty(), is_reported);
    }
}

#[tokio::test(start_paused = true)]
async fn a_stall_that_is_open_at_quit_is_reported_by_the_next_start() {
    let beating = Beating::new().await;
    let rig = &beating.rig;
    pass(6_000).await;
    rig.host().writes(HELD);
    pass(5_000).await;
    rig.transport.shut_down(None);
    rig.host().exits(0);
    settle().await;
    assert!(rig.stalls().is_empty());
    rig.read_stall_of_last_run();
    let (outcome, stall) = rig.only_stall();
    assert_eq!(outcome, "shutdown");
    assert_eq!(stall["heldStep"], HELD);
    assert_eq!(rig.stall_at_quit(), None);
}

#[tokio::test(start_paused = true)]
async fn a_quit_without_a_stall_keeps_nothing() {
    let beating = Beating::new().await;
    pass(3_000).await;
    beating.rig.transport.shut_down(None);
    assert_eq!(beating.rig.stall_at_quit(), None);
    // One that would begin after the quit is no stall either.
    pass(9_000).await;
    beating.rig.host().exits(0);
    settle().await;
    assert_eq!(beating.rig.stall_at_quit(), None);
    assert!(beating.rig.stalls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_quit_while_a_late_timer_is_looked_into_keeps_only_a_hold_in_the_host() {
    for is_held in [true, false] {
        let beating = Beating::new().await;
        beating.overdue_late(LATE_MS).await;
        if is_held {
            beating.rig.host().writes(HELD);
        }
        pass(4_000).await;
        beating.rig.transport.shut_down(None);
        pass(1_000).await;
        assert!(beating.rig.stalls().is_empty());
        let kept = beating.rig.stall_at_quit();
        assert_eq!(kept.is_some(), is_held);
        assert!(kept.is_none_or(|stall| stall["outcome"] == "no_answer"));
    }

    // The question is still open, and nothing says the host was held.
    let open = Beating::new().await;
    open.overdue_late(LATE_MS).await;
    open.rig.transport.shut_down(None);
    assert_eq!(open.rig.stall_at_quit(), None);
}

#[tokio::test(start_paused = true)]
async fn a_stall_that_cannot_be_written_does_not_stop_the_shutdown() {
    let beating = Beating::with(Setup {
        stall_file: "no-such-folder/stall.json",
        ..Setup::default()
    })
    .await;
    pass(11_000).await;
    beating.rig.transport.shut_down(None);
    assert_eq!(beating.rig.host().posted().last().unwrap(), "shutdown");
    assert!(has_logged(
        "could not record a heartbeat stall for the next launch"
    ));
    assert!(beating.rig.folder.path().exists());
}

#[tokio::test(start_paused = true)]
async fn a_host_the_system_did_not_run_is_counted_and_not_reported() {
    let beating = Beating::held_host_answers_late(Setup::default()).await;
    let rig = &beating.rig;
    rig.host().writes(NOT_SCHEDULED);
    pass(1_000).await;
    assert!(rig.stalls().is_empty());
    assert!(has_logged(
        "answered a heartbeat after 11500 ms; the OS did not run it"
    ));
    assert!(has_logged("(1 this run)"));

    // A later stall of the same run that was the host's own is still reported.
    pass(5_000).await;
    let ping = rig.host().last_request();
    pass(6_000).await;
    rig.host().writes(HELD);
    pass(6_000).await;
    rig.host().answers(ping, json!("pong"));
    pass(1_000).await;
    let (_, stall) = rig.only_stall();
    assert_eq!(stall["heldStep"], HELD);
}

#[tokio::test(start_paused = true)]
async fn an_app_in_front_or_a_held_host_is_not_the_system() {
    let cases: [(bool, &[&str]); 3] = [
        (false, &[NOT_SCHEDULED, HELD]),
        (false, &[]),
        (true, &[NOT_SCHEDULED]),
    ];
    for (is_focused, lines) in cases {
        let setup = Setup {
            is_focused,
            ..Setup::default()
        };
        let beating = Beating::held_host_answers_late(setup).await;
        for line in lines {
            beating.rig.host().writes(line);
        }
        pass(10_000).await;
        assert_eq!(beating.rig.only_stall().0, "answered");
    }
}

#[tokio::test(start_paused = true)]
async fn the_line_of_the_host_is_waited_for_when_it_would_settle_it() {
    // How long after the answer each line comes, and when the stall is reported.
    let beating = Beating::held_host_answers_late(Setup::default()).await;
    pass(9_000).await;
    assert!(beating.rig.stalls().is_empty());
    pass(1_000).await;
    assert_eq!(beating.rig.stalls().len(), 1);

    let held = Beating::held_host_answers_late(Setup::default()).await;
    pass(1_500).await;
    held.rig.host().writes(NOT_SCHEDULED);
    held.rig.host().writes(HELD);
    pass(1_000).await;
    assert_eq!(held.rig.only_stall().1["heldStep"], HELD);
}

#[tokio::test(start_paused = true)]
async fn a_line_that_comes_late_counts_unless_the_app_is_in_front() {
    for is_focused in [false, true] {
        let beating = Beating::with(Setup {
            is_focused,
            ..Setup::default()
        })
        .await;
        beating.app_nap(ProcessAppNapState::Held);
        beating.overdue_late(4_335).await;
        pass(1_079).await;
        beating.answers();
        pass(1_500).await;
        beating.rig.host().writes(NOT_SCHEDULED);
        pass(10_000).await;
        assert_eq!(!beating.rig.stalls().is_empty(), is_focused);
        assert_eq!(
            has_logged("answered a heartbeat after 16414 ms; the OS did not run it"),
            !is_focused
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_host_that_said_nothing_about_app_nap_is_looked_at_once() {
    let beating = Beating::new().await;
    beating.overdue_late(6_000).await;
    pass(1_079).await;
    beating.answers();
    pass(1_000).await;
    assert!(has_logged("main's loop was held, not measured"));
    assert!(beating.rig.stalls().is_empty());

    let silent = Beating::with(Setup {
        agent_working: Some(Box::new(|| false)),
        ..Setup::default()
    })
    .await;
    pass(11_000).await;
    silent.rig.host().writes(NOT_SCHEDULED);
    silent.answers();
    pass(10_000).await;
    assert_eq!(
        silent.rig.only_stall().1["hostAppNapActivity"],
        "unreported"
    );
}

#[tokio::test(start_paused = true)]
async fn a_quit_while_the_line_is_waited_for_keeps_the_stall_unless_it_was_the_system() {
    for was_system in [false, true] {
        let beating = Beating::held_host_answers_late(Setup::default()).await;
        if was_system {
            beating.rig.host().writes(NOT_SCHEDULED);
        } else {
            pass(3_000).await;
        }
        beating.rig.transport.shut_down(None);
        assert_eq!(beating.rig.stall_at_quit().is_none(), was_system);
        pass(10_000).await;
        assert!(beating.rig.stalls().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn lines_from_before_the_question_decide_nothing() {
    // The line before the question, the line after the answer, and whether the stall is reported.
    let cases = [(NOT_SCHEDULED, "", true), (HELD, NOT_SCHEDULED, false)];
    for (before, after, is_reported) in cases {
        let rig = Rig::ready(Setup::default());
        rig.host().writes(before);
        settle().await;
        pass(5_000).await;
        let ping = rig.host().last_request();
        let beating = Beating { rig, ping };
        beating.app_nap(ProcessAppNapState::Held);
        pass(11_500).await;
        beating.answers();
        beating.rig.host().writes(after);
        pass(10_000).await;
        assert_eq!(!beating.rig.stalls().is_empty(), is_reported);
        assert_eq!(has_logged(NOT_RUN), !is_reported);
    }
}

struct Idle {
    host: ProcessAppNapState,
    app: &'static str,
    is_focused: bool,
    agent_working: Option<bool>,
    lines: &'static [&'static str],
}

const NOTHING_RUNS: Idle = Idle {
    host: ProcessAppNapState::None,
    app: "none",
    is_focused: false,
    agent_working: Some(false),
    lines: &[NOT_SCHEDULED],
};

impl Idle {
    /// Whether the stall is reported.
    async fn reports(self) -> bool {
        let working = self.agent_working;
        let beating = Beating::with(Setup {
            app_nap: self.app,
            is_focused: self.is_focused,
            agent_working: working.map(|is_working| Box::new(move || is_working) as AgentWorking),
            ..Setup::default()
        })
        .await;
        beating.app_nap(self.host);
        pass(13_700).await;
        beating.answers();
        pass(1_500).await;
        for line in self.lines {
            beating.rig.host().writes(line);
        }
        pass(10_000).await;
        let is_reported = !beating.rig.stalls().is_empty();
        assert_eq!(has_logged(NOT_RUN), !is_reported);
        is_reported
    }
}

#[tokio::test(start_paused = true)]
async fn with_no_agent_at_work_nothing_has_to_be_held() {
    use ProcessAppNapState::Held;
    let quiet = [
        NOTHING_RUNS,
        Idle {
            app: "held",
            ..NOTHING_RUNS
        },
        Idle {
            host: Held,
            ..NOTHING_RUNS
        },
    ];
    for idle in quiet {
        assert!(!idle.reports().await);
    }
}

#[tokio::test(start_paused = true)]
async fn anything_else_is_still_reported_with_nothing_held() {
    use ProcessAppNapState::{Failed, Held, Unsupported};
    let at_work = Some(true);
    let reported = [
        Idle {
            agent_working: at_work,
            ..NOTHING_RUNS
        },
        Idle {
            app: "held",
            agent_working: at_work,
            ..NOTHING_RUNS
        },
        Idle {
            host: Held,
            agent_working: at_work,
            ..NOTHING_RUNS
        },
        Idle {
            agent_working: None,
            ..NOTHING_RUNS
        },
        Idle {
            is_focused: true,
            ..NOTHING_RUNS
        },
        Idle {
            app: "failed",
            ..NOTHING_RUNS
        },
        Idle {
            host: Failed,
            ..NOTHING_RUNS
        },
        Idle {
            app: "unsupported",
            ..NOTHING_RUNS
        },
        Idle {
            host: Unsupported,
            ..NOTHING_RUNS
        },
        Idle {
            lines: &[NOT_SCHEDULED, HELD],
            ..NOTHING_RUNS
        },
        Idle {
            lines: &[],
            ..NOTHING_RUNS
        },
    ];
    for (index, idle) in reported.into_iter().enumerate() {
        assert!(idle.reports().await, "case {index}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_starts_after_the_stall_was_found_does_not_count() {
    let is_working = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let read = Arc::clone(&is_working);
    let beating = Beating::with(Setup {
        app_nap: "none",
        agent_working: Some(Box::new(move || read.load(Ordering::SeqCst))),
        ..Setup::default()
    })
    .await;
    beating.app_nap(ProcessAppNapState::None);
    pass(11_000).await;
    is_working.store(true, Ordering::SeqCst);
    pass(2_700).await;
    beating.answers();
    beating.rig.host().writes(NOT_SCHEDULED);
    pass(1_000).await;
    assert!(beating.rig.stalls().is_empty());
    assert!(has_logged(NOT_RUN));
}

#[tokio::test(start_paused = true)]
async fn an_app_that_names_no_file_keeps_no_stall_for_its_next_start() {
    let beating = Beating::with(Setup {
        stall_file: "",
        ..Setup::default()
    })
    .await;
    pass(11_000).await;
    beating.rig.transport.shut_down(None);
    assert_eq!(beating.rig.host().posted().last().unwrap(), "shutdown");
    assert_eq!(
        std::fs::read_dir(beating.rig.folder.path())
            .unwrap()
            .count(),
        0
    );
}
