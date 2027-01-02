//! The cases of `utility-pty-host-transport.test.ts`, over a host a test plays.
//!
//! These have no counterpart. A window's port, because a window connects to the host itself. The paths of the
//! worker files, because there are none. A late callback that throws, because one here cannot.

mod heartbeat;
mod rig;

use std::sync::atomic::Ordering;

use kangentic_agent_common::process::{Signal, SignalTarget};
use kangentic_diagnostics::lag::event_loop_lag::{EventLoopLagSpike, LagRecord};
use serde_json::json;

use self::rig::*;
use super::*;
use crate::protocol::QueuedMethod;
use crate::scheduling_gap::{GapSource, SchedulingGap};

const BUDGET: Duration = Duration::from_millis(15_000);
const SHORT: Duration = Duration::from_millis(100);

#[tokio::test(start_paused = true)]
async fn the_host_starts_once_and_is_told_first_who_it_works_for() {
    let rig = Rig::with(Setup::default());
    rig.transport.post(tapped());
    rig.transport.start();
    assert_eq!(rig.starts(), 1);
    assert_eq!(rig.host().posted(), ["init", "setTapped"]);
    let init = HostInit {
        projects_dir: "/mock/projects".to_owned(),
        main_executable: Some("/mock/kangentic".to_owned()),
    };
    assert_eq!(rig.host().first_message(), ToHost::Init(init));
    assert_eq!(rig.transport.host_pid(), Some(1000));
}

#[tokio::test(start_paused = true)]
async fn an_answer_goes_to_its_request_and_an_event_to_the_listener() {
    let rig = Rig::started();
    let pong = rig.ask(HostRequest::Ping {}, BUDGET);
    let peeked = rig.ask(peek(), BUDGET);
    let error = RemoteError {
        code: Some("ESRCH".to_owned()),
        ..RemoteError::new("gone")
    };
    let last = rig.host().last_request();
    rig.host().refuses(last, error.clone());
    rig.host().answers(last - 1, json!("pong"));
    rig.host().event(output_seen());
    assert_eq!(pong.answer(), "pong");
    assert!(matches!(peeked.error(), HostRequestError::Refused(refused) if refused == error));
    assert_eq!(*lock(&rig.events), [output_seen()]);
}

#[tokio::test(start_paused = true)]
async fn what_held_the_host_up_goes_to_the_lag_monitor_and_not_to_the_listener() {
    let rig = Rig::started();
    rig.monitor.start();
    let heard = Arc::<Mutex<Vec<(LagRecord, Option<String>)>>>::default();
    let kept = Arc::clone(&heard);
    rig.monitor
        .set_record_sink(Some(Arc::new(move |record, from| {
            lock(&kept).push((record.clone(), from.map(str::to_owned)));
            Ok(())
        })));
    let spike: EventLoopLagSpike =
        serde_json::from_value(json!({ "at": "2026-11-23T19:22:34.471Z", "lagMs": 95 })).unwrap();
    rig.host()
        .says(FromHost::LagRecord(LagRecord::Spike(spike.clone())));
    rig.host().says(FromHost::SlowSpan {
        label: "pty:spawn".to_owned(),
        ms: 23.0,
    });
    assert_eq!(
        lock(&heard)[0],
        (LagRecord::Spike(spike), Some("pty-host".to_owned()))
    );
    let relayed = rig.monitor.report().recent_relayed_slow_sync_work;
    assert_eq!(relayed[0].label, "pty-host:pty:spawn");
    assert!(lock(&rig.events).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_crash_fails_what_waited_and_starts_the_host_again() {
    let rig = Rig::started();
    let first = rig.host();
    first.says(FromHost::Ready);
    assert_eq!(*lock(&rig.lifecycle.ups), [false]);
    let waiting = rig.ask(HostRequest::Ping {}, BUDGET);
    first.exits(1);
    assert!(waiting.has_exited());
    assert_eq!(*lock(&rig.lifecycle.downs), 1);
    rig.transport.post(tapped());
    pass(1).await;
    assert_eq!(rig.starts(), 2);
    assert_eq!(rig.host().posted(), ["init", "setTapped"]);
    rig.host().says(FromHost::Ready);
    assert_eq!(*lock(&rig.lifecycle.ups), [false, true]);
    assert_eq!(rig.transport.host_pid(), Some(1001));

    // The first host is replaced, so nobody listens to it any more.
    first.event(output_seen());
    first.exits(1);
    assert!(lock(&rig.events).is_empty());
    assert_eq!(*lock(&rig.lifecycle.downs), 1);
}

#[tokio::test(start_paused = true)]
async fn whoever_waits_for_an_answer_hears_of_a_lost_host_last() {
    let rig = Rig::started();
    let (lifecycle, told) = (Arc::clone(&rig.lifecycle), Arc::<Mutex<Vec<_>>>::default());
    let downs = Arc::clone(&told);
    let take = move |_| lock(&downs).push(*lock(&lifecycle.downs));
    rig.transport
        .request(peek(), RequestOptions::within(BUDGET), Box::new(take));
    rig.host().exits(1);
    assert_eq!(*lock(&told), [1]);
}

#[tokio::test(start_paused = true)]
async fn an_error_the_host_logged_is_logged_here_too_only_when_packaged() {
    for is_packaged in [false, true] {
        let rig = Rig::with(Setup {
            is_packaged,
            ..Setup::default()
        });
        rig.transport.start();
        for (level, text) in [
            (LogLevel::Log, "a line"),
            (LogLevel::Warn, "a warning"),
            (LogLevel::Error, "an error"),
        ] {
            let text = text.to_owned();
            rig.host().says(FromHost::Log { level, text });
        }
        assert!(has_logged("[pty-host-log] a line") && has_logged("[pty-host-log] a warning"));
        assert_eq!(has_logged("[pty-host-log] an error"), is_packaged);
    }
}

#[tokio::test(start_paused = true)]
async fn the_first_crash_of_a_run_is_reported() {
    let rig = Rig::started();
    rig.host().exits(1);
    settle().await;
    let crashes = lock(&rig.crashes.0);
    assert_eq!(crashes.len(), 1);
    assert_eq!(
        crashes[0].message,
        "kangentic-pty-host worker exited (exit code 1)"
    );
    assert_eq!(crashes[0].tags["phase"], "first");
    assert_eq!(
        crashes[0].fingerprint,
        ["utility-process-first-crash", "kangentic-pty-host", "exit"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_host_that_exited_before_it_was_ready_was_lost_too() {
    let rig = Rig::started();
    rig.host().exits(1);
    assert_eq!(*lock(&rig.lifecycle.downs), 1);
    pass(1).await;
    assert_eq!(rig.starts(), 2);
    assert!(lock(&rig.lifecycle.ups).is_empty());
    rig.host().says(FromHost::Ready);
    assert_eq!(*lock(&rig.lifecycle.ups), [true]);
}

/// A rig whose second host has crashed, so the third waits a second.
async fn between_hosts() -> Rig {
    let rig = Rig::started();
    rig.host().exits(1);
    pass(1).await;
    assert_eq!(rig.starts(), 2);
    rig.host().exits(1);
    rig
}

#[tokio::test(start_paused = true)]
async fn the_next_host_is_not_asked_what_nobody_waits_for_any_more() {
    let rig = between_hosts().await;
    let expired = rig.ask(reap(), SHORT);
    let survivor = rig.ask(HostRequest::GetDiagnostics {}, BUDGET);
    pass(101).await;
    // No host ever had it, so it is not a host that was slow.
    assert_eq!(
        expired.error().to_string(),
        "The pty host exited and did not answer reapTaggedProcesses in time"
    );
    assert!(expired.has_exited());
    assert_eq!(rig.starts(), 2);
    pass(1_000).await;
    assert_eq!(rig.starts(), 3);
    assert_eq!(rig.host().posted(), ["init", "getDiagnostics"]);
    let last = rig.host().last_request();
    rig.host().answers(last, json!({ "sessions": [] }));
    rig.host().answers(last - 1, json!({}));
    assert_eq!(survivor.answer(), json!({ "sessions": [] }));
    assert!(expired.late().is_empty());
}

#[tokio::test(start_paused = true)]
async fn each_crash_in_a_row_waits_longer_for_the_next_host() {
    let rig = Rig::started();
    for (crashes, wait) in [(1, 0), (2, 1_000), (3, 5_000), (4, 15_000)] {
        rig.host().exits(1);
        if wait > 0 {
            pass(wait - 1).await;
            assert_eq!(rig.starts(), crashes, "after {crashes} crashes, too early");
        }
        // It is asked every 250 ms whether the time has come.
        pass(251).await;
        assert_eq!(rig.starts(), crashes + 1, "after {crashes} crashes");
    }
}

#[tokio::test(start_paused = true)]
async fn after_five_crashes_the_terminals_run_in_the_app_itself() {
    let rig = Rig::with(Setup {
        has_fallback: true,
        ..Setup::default()
    });
    rig.transport.start();
    let mark = rig.transport.mark();
    assert!(mark.host_run.is_some());
    for _ in 1..MAX_CRASHES {
        rig.host().exits(1);
        pass(16_000).await;
    }
    rig.host().exits(1);
    rig.transport.post(tapped());
    let waiting = rig.ask(peek(), BUDGET);
    pass(16_000).await;
    assert_eq!(rig.starts(), 5);
    assert_eq!(*lock(&rig.lifecycle.ups), [true]);
    assert!(rig.fallback.has_listener.load(Ordering::SeqCst));
    assert_eq!(waiting.answer(), "pong");
    // A listener that comes later goes there too.
    rig.fallback.has_listener.store(false, Ordering::SeqCst);
    rig.transport.set_event_listener(Arc::new(|_| {}));
    assert!(rig.fallback.has_listener.load(Ordering::SeqCst));

    rig.transport.post(tapped());
    assert_eq!(*lock(&rig.fallback.posted), [tapped(), tapped()]);
    let pong = rig.ask(HostRequest::Ping {}, BUDGET);
    settle().await;
    assert_eq!(pong.answer(), "pong");
    assert_eq!(rig.transport.host_pid(), None);
    let window = Duration::from_secs(30);
    assert_eq!(
        rig.transport.host_held_within(window),
        SchedulingGap::Unknown
    );
    assert_eq!(rig.transport.since(&mark), SchedulingGap::Unknown);
    assert_eq!(rig.transport.mark().host_run, None);
    rig.transport.shut_down(None);
    assert!(rig.fallback.was_shut_down.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn without_a_fallback_the_terminals_stay_away() {
    let rig = Rig::started();
    rig.exhaust().await;
    assert_eq!(rig.starts(), 5);
    assert!(has_logged(
        "gave up restarting and has no in-process fallback"
    ));
    let waiting = rig.ask(peek(), SHORT);
    pass(101).await;
    assert!(waiting.has_exited());
}

#[tokio::test(start_paused = true)]
async fn a_fallback_that_does_not_start_leaves_the_terminals_away() {
    let rig = Rig::with(Setup {
        has_fallback: true,
        fallback_fails: true,
        ..Setup::default()
    });
    rig.transport.start();
    rig.exhaust().await;
    assert!(has_logged(
        "[pty-host] the in-process fallback did not start: no thread left"
    ));
    assert!(lock(&rig.lifecycle.ups).is_empty());
    let waiting = rig.ask(peek(), SHORT);
    pass(101).await;
    assert!(waiting.has_exited());
}

#[tokio::test(start_paused = true)]
async fn a_host_that_nobody_listens_to_yet_is_started_again_all_the_same() {
    let rig = Rig::with(Setup {
        listens: false,
        ..Setup::default()
    });
    rig.transport.start();
    rig.host().says(FromHost::Ready);
    rig.host().event(output_seen());
    rig.host().exits(1);
    pass(1_000).await;
    assert_eq!(rig.starts(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_is_a_crash_and_is_tried_again() {
    let rig = Rig::with(Setup::default());
    rig.launcher.fails_next.store(true, Ordering::SeqCst);
    rig.transport.start();
    assert_eq!(rig.starts(), 0);
    assert!(has_logged("[pty-host] fork failed: spawn ENOENT"));
    settle().await;
    assert_eq!(lock(&rig.crashes.0)[0].fingerprint[2], "fork_failed");
    pass(1).await;
    assert_eq!(rig.starts(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_shutdown_is_no_crash() {
    let rig = Rig::started();
    rig.transport.shut_down(Some(Duration::from_millis(1_300)));
    rig.transport.shut_down(None);
    assert_eq!(rig.host().posted(), ["init", "shutdown"]);
    rig.host().exits(0);
    pass(20_000).await;
    assert_eq!(rig.starts(), 1);
    assert_eq!(*lock(&rig.lifecycle.downs), 0);
    assert!(!rig.host().was_killed.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn a_quit_while_the_next_host_is_waited_for_starts_none() {
    let rig = between_hosts().await;
    rig.transport.shut_down(None);
    pass(60_000).await;
    assert_eq!(rig.starts(), 2);

    // The host was gone just before the quit was known. Nobody is told that there is one again.
    let rig = Rig::started();
    rig.host().exits(0);
    rig.transport.shut_down(None);
    pass(60_000).await;
    assert_eq!(rig.starts(), 1);
    assert!(lock(&rig.lifecycle.ups).is_empty());
}

/// On Windows the program of a new version's host is copied first. A page says what it shows before that is done.
#[tokio::test(start_paused = true)]
async fn a_host_that_is_held_starts_when_it_may_and_hears_all_that_was_said() {
    let rig = Rig::with(Setup::default());
    rig.transport.hold();
    rig.transport
        .post(HostCommand::ForgetRenderer { renderer_id: 1 });
    let asked = rig.ask(reap(), BUDGET);
    pass(1_000).await;
    assert_eq!(rig.starts(), 0);
    assert!(!asked.is_settled());
    rig.transport.start();
    assert_eq!(rig.starts(), 1);
    assert_eq!(
        rig.host().posted(),
        ["init", "forgetRenderer", "reapTaggedProcesses"]
    );

    let rig = Rig::with(Setup::default());
    rig.transport.hold();
    rig.transport.shut_down(None);
    rig.transport.start();
    assert_eq!(rig.starts(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lost_agent_is_ended_with_all_it_started() {
    let rig = Rig::started();
    rig.transport.stop_lost_pty_tree(4711);
    let whole_group = (SignalTarget::Group(4711), Some(Signal::Kill));
    assert_eq!(rig.processes.signals(), [whole_group]);
}

#[tokio::test(start_paused = true)]
async fn a_host_that_takes_no_messages_is_killed_at_shutdown() {
    let rig = Rig::started();
    rig.host().takes_messages.store(false, Ordering::SeqCst);
    rig.transport.shut_down(None);
    assert!(rig.host().was_killed.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn a_request_without_an_answer_says_what_was_known() {
    let rig = Rig::started();
    let asked = rig.ask(reap(), BUDGET);
    pass(14_999).await;
    assert!(!asked.is_settled());
    pass(1).await;
    assert_eq!(
        asked.error().to_string(),
        "The pty host did not answer reapTaggedProcesses in time"
    );
    let facts = asked.timeout();
    assert_eq!(facts.method, "reapTaggedProcesses");
    assert_eq!(facts.timer_late_ms, 0);
    assert_eq!((facts.host_held)(), Some(false));
    assert!(facts.exec_queue.is_none());
}

#[tokio::test(start_paused = true)]
async fn the_host_was_held_when_it_said_so_after_the_request() {
    let rig = Rig::started();
    let before = rig.ask(peek(), BUDGET);
    rig.host().writes(HELD);
    let after = rig.ask(peek(), BUDGET);
    pass(15_000).await;
    assert_eq!((before.timeout().host_held)(), Some(true));
    assert_eq!((after.timeout().host_held)(), Some(false));
}

#[tokio::test(start_paused = true)]
async fn an_error_that_reads_like_a_timeout_is_none() {
    let rig = Rig::started();
    let asked = rig.ask(stop(), BUDGET);
    let error = RemoteError::new("The pty host did not answer stopReportedProcess in time");
    rig.host().refuses(rig.host().last_request(), error);
    assert!(matches!(asked.error(), HostRequestError::Refused(_)));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_is_there_when_the_timer_fires_counts() {
    for jump_ms in [0, 20_000] {
        let rig = Rig::started();
        let asked = rig.ask(peek(), BUDGET);
        let (host, id) = (rig.host(), rig.host().last_request());
        tokio::spawn(async move {
            tokio::time::sleep(BUDGET).await;
            host.answers(id, json!(["line"]));
        });
        settle().await;
        rig.clock.jump(jump_ms);
        pass(15_000).await;
        assert_eq!(asked.answer(), json!(["line"]));
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_waits_once_more_when_this_process_did_not_run() {
    for second_jump_ms in [0, 35_000] {
        let rig = Rig::started();
        let asked = rig.ask(peek(), BUDGET);
        settle().await;
        rig.clock.jump(35_000);
        pass(15_000).await;
        assert!(!asked.is_settled());
        assert!(has_logged("getOutputPeek request's timer fired 35 s late"));
        rig.clock.jump(second_jump_ms);
        pass(15_000).await;
        assert_eq!(asked.timeout().timer_late_ms, 35_000);
    }
}

#[tokio::test(start_paused = true)]
async fn the_second_wait_can_be_answered() {
    let rig = Rig::started();
    let asked = rig.ask(peek(), BUDGET);
    settle().await;
    rig.clock.jump(35_000);
    pass(25_000).await;
    rig.host().answers(rig.host().last_request(), json!([]));
    assert_eq!(asked.answer(), json!([]));
}

#[tokio::test(start_paused = true)]
async fn an_exec_says_how_many_others_waited() {
    let rig = Rig::started();
    let long = Duration::from_secs(60);
    let _ahead = [rig.ask(exec(), long), rig.ask(exec(), long)];
    let first = rig.host().last_request() - 1;
    let stuck = rig.ask(exec(), BUDGET);
    pass(5_000).await;
    let _behind = [exec(), exec(), exec()].map(|request| rig.ask(request, long));
    rig.host()
        .answers(first, json!({ "ok": true, "stdout": "", "stderr": "" }));
    pass(10_000).await;
    let queue = stuck.timeout().exec_queue.unwrap();
    assert_eq!((queue.at_send, queue.at_timeout), (2, 4));
}

#[tokio::test(start_paused = true)]
async fn an_answer_after_the_timeout_is_told_once() {
    let rig = Rig::started();
    let [answered, failed, lost] = [reap(), reap(), reap()].map(|request| rig.ask(request, SHORT));
    pass(100).await;
    for asked in [&answered, &failed, &lost] {
        asked.timeout();
        assert!(asked.late().is_empty());
    }
    let last = rig.host().last_request();
    rig.host().answers(last - 2, json!({ "killedPids": [] }));
    rig.host().answers(last - 2, json!({ "killedPids": [] }));
    rig.host()
        .refuses(last - 1, RemoteError::new("the scan failed"));
    rig.host().exits(1);
    pass(1).await;
    rig.host().answers(last, json!({}));
    assert_eq!(answered.late(), [json!({ "killedPids": [] })]);
    assert_eq!(failed.late(), ["failed"]);
    assert_eq!(lost.late(), ["lost"]);
}

#[tokio::test(start_paused = true)]
async fn only_the_newest_late_answers_are_waited_for() {
    let rig = Rig::started();
    let asked: Vec<_> = (0..=MAX_LATE_RESULTS)
        .map(|_| rig.ask(reap(), SHORT))
        .collect();
    let last = rig.host().last_request();
    pass(100).await;
    for id in last - 64..=last {
        rig.host().answers(id, json!(id));
    }
    let told: Vec<_> = asked.iter().map(|asked| asked.late().len()).collect();
    assert_eq!(told[..2], [0, 1]);
    assert_eq!(told.iter().sum::<usize>(), MAX_LATE_RESULTS);
}

#[tokio::test(start_paused = true)]
async fn the_first_late_answer_to_be_forgotten_is_the_one_waited_for_longest() {
    let rig = Rig::started();
    let slow = rig.ask(reap(), 2 * SHORT);
    let first = rig.host().last_request();
    let quick: Vec<_> = (0..MAX_LATE_RESULTS)
        .map(|_| rig.ask(reap(), SHORT))
        .collect();
    pass(200).await;
    slow.timeout();
    for id in first..=first + 64 {
        rig.host().answers(id, json!(id));
    }
    assert_eq!(slow.late(), [json!(first)]);
    let told: Vec<_> = quick.iter().map(|asked| asked.late().len()).collect();
    assert_eq!((told[0], told[1]), (0, 1));
}

#[tokio::test(start_paused = true)]
async fn a_start_is_told_how_many_hosts_were_lost_before() {
    let rig = Rig::started();
    assert_eq!(rig.transport.post_start(tapped()), 0);
    rig.host().exits(1);
    // It waits for the second host.
    assert_eq!(rig.transport.post_start(tapped()), 1);
    pass(1).await;
    assert_eq!(rig.host().posted(), ["init", "setTapped"]);
    assert_eq!(rig.transport.post_start(tapped()), 1);
}

#[tokio::test(start_paused = true)]
async fn a_host_that_exits_after_the_quit_leaves_no_request_open() {
    let rig = Rig::started();
    let waiting = rig.ask(peek(), BUDGET);
    let late = rig.ask(reap(), SHORT);
    pass(100).await;
    rig.transport.shut_down(None);
    assert!(!waiting.is_settled());
    rig.host().exits(0);
    assert!(waiting.has_exited());
    assert_eq!(late.late(), ["lost"]);
    assert_eq!(*lock(&rig.lifecycle.downs), 0);
}

#[tokio::test(start_paused = true)]
async fn a_batch_that_starts_gives_its_requests_their_whole_time() {
    let rig = Rig::started();
    let starts = |method| rig.host().says(FromHost::BatchStarted(method));
    let first = rig.ask(reap(), BUDGET);
    starts(QueuedMethod::ReapTaggedProcesses);
    pass(1_000).await;
    let second = rig.ask(reap(), BUDGET);
    let other = rig.ask(stop(), BUDGET);
    let last = rig.host().last_request();
    pass(13_000).await;
    rig.host().answers(last - 2, json!({}));
    starts(QueuedMethod::ReapTaggedProcesses);
    assert!(first.is_settled());
    pass(2_000).await;
    other.timeout();
    pass(12_999).await;
    assert!(!second.is_settled());
    pass(1).await;
    second.timeout();
    assert!(lock(&rig.events).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_timer_that_fired_as_its_batch_started_does_not_count() {
    let rig = Rig::started();
    let asked = rig.ask(reap(), BUDGET);
    let host = rig.host();
    tokio::spawn(async move {
        tokio::time::sleep(BUDGET).await;
        host.says(FromHost::BatchStarted(QueuedMethod::ReapTaggedProcesses));
    });
    pass(15_000).await;
    assert!(!asked.is_settled());
    pass(14_999).await;
    assert!(!asked.is_settled());
    pass(1).await;
    asked.timeout();
}

#[tokio::test(start_paused = true)]
async fn the_host_was_held_for_a_while_after_it_said_so() {
    let rig = Rig::started();
    let window = Duration::from_secs(30);
    assert_eq!(rig.transport.host_held_within(window), SchedulingGap::No);
    rig.host().writes(HELD);
    assert_eq!(rig.transport.host_held_within(window), SchedulingGap::Yes);
    pass(31_000).await;
    assert_eq!(rig.transport.host_held_within(window), SchedulingGap::No);
}

#[tokio::test(start_paused = true)]
async fn a_hold_counts_from_the_heartbeat_that_saw_it() {
    let rig = Rig::ready(Setup::default());
    settle().await;
    for _ in 0..3 {
        rig.host().writes(HELD);
    }
    pass(5_000).await;
    pass(29_000).await;
    let window = Duration::from_secs(30);
    assert_eq!(rig.transport.host_held_within(window), SchedulingGap::Yes);
    pass(2_000).await;
    assert_eq!(rig.transport.host_held_within(window), SchedulingGap::No);

    // The next host has written less, and its line still counts.
    rig.host().exits(1);
    pass(1).await;
    rig.host().says(FromHost::Ready);
    pass(5_000).await;
    rig.host().writes(HELD);
    pass(5_000).await;
    let short_window = Duration::from_secs(8);
    assert_eq!(
        rig.transport.host_held_within(short_window),
        SchedulingGap::Yes
    );
}

#[tokio::test(start_paused = true)]
async fn whether_the_host_was_not_scheduled_is_told_per_host() {
    let unstarted = Rig::with(Setup::default());
    let mark = unstarted.transport.mark();
    assert_eq!(unstarted.transport.since(&mark), SchedulingGap::Unknown);
    let window = Duration::from_secs(30);
    assert_eq!(
        unstarted.transport.host_held_within(window),
        SchedulingGap::Unknown
    );

    let rig = Rig::started();
    rig.host().writes(NOT_SCHEDULED);
    let mark = rig.transport.mark();
    assert_eq!(rig.transport.since(&mark), SchedulingGap::No);
    rig.host().writes(NOT_SCHEDULED);
    assert_eq!(rig.transport.since(&mark), SchedulingGap::Yes);
    rig.host().exits(1);
    pass(1).await;
    assert_eq!(rig.starts(), 2);
    rig.host().writes(NOT_SCHEDULED);
    assert_eq!(rig.transport.since(&mark), SchedulingGap::Unknown);
}
