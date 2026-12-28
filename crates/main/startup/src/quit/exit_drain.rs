//! The wait for the exits of the terminals a quit has ended (`exit-callback-drain.ts`).
//!
//! In the original a terminal that tells of its exit while Node is torn down crashes the app. So the quit waits a
//! moment until each process is gone. The terminal host needs that moment here too: it leaves once its last terminal
//! has.

use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{Either, select};
use indexmap::IndexSet;
use kangentic_activity_tracking::Timers;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::KILL_GRACE_MS;
use kangentic_pty_sessions::manager::PtyKillReport;
use tokio::sync::oneshot;

/// How often the processes are looked at.
pub const EXIT_DRAIN_POLL: Duration = Duration::from_millis(25);
/// How many more looks follow once the last process is gone.
pub const EXIT_DRAIN_SETTLE_TICKS: u32 = 4;
/// As many follow when a terminal was ended whose process id nobody knows. This is then the whole wait.
pub const EXIT_DRAIN_BLIND_SETTLE_TICKS: u32 = 16;
/// How long the quit waits at most, on top of the grace of terminals that end later.
pub const EXIT_DRAIN_DEADLINE: Duration = Duration::from_millis(1500);

/// `PtyExitDrainResult`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExitDrainResult {
    pub timed_out: bool,
    pub elapsed_ms: f64,
    /// The processes that are still there.
    pub lingering_pids: Vec<u32>,
    /// The terminals nobody could look for.
    pub unprobed_kill_count: usize,
}

/// A timer that the wait can hold. It is cleared with it.
struct Sleep<'a> {
    timers: &'a Timers,
    timer: kangentic_activity_tracking::TimerId,
    over: oneshot::Receiver<()>,
}

impl<'a> Sleep<'a> {
    fn new(timers: &'a Timers, delay: Duration) -> Self {
        let (end, over) = oneshot::channel();
        let timer = timers.after(delay, move || {
            // Nobody waits any more when this fails.
            let _ = end.send(());
        });
        Self {
            timers,
            timer,
            over,
        }
    }
}

impl Drop for Sleep<'_> {
    fn drop(&mut self) {
        self.timers.clear(self.timer);
    }
}

/// `drainPtyExitCallbacks(options)`. `log` gets lines that also go along with a crash report.
pub async fn drain_pty_exits(
    timers: Rc<Timers>,
    report: PtyKillReport,
    is_process_alive: impl Fn(u32) -> bool,
    log: impl Fn(&str),
) -> ExitDrainResult {
    let mut pending: IndexSet<u32> = report.pids.into_iter().filter(|pid| *pid > 0).collect();
    let unprobed_kill_count = report.killed_count.saturating_sub(pending.len());
    if pending.is_empty() && unprobed_kill_count == 0 {
        return ExitDrainResult::default();
    }
    let settle_ticks = if unprobed_kill_count > 0 {
        EXIT_DRAIN_BLIND_SETTLE_TICKS
    } else {
        EXIT_DRAIN_SETTLE_TICKS
    };
    let deferred = report.deferred_count;
    let (grace, note) = if deferred > 0 {
        (
            Duration::from_secs_f64(KILL_GRACE_MS / 1000.0),
            format!(" deferred={deferred}"),
        )
    } else {
        (Duration::ZERO, String::new())
    };
    let started_at = timers.now_ms();
    log(&format!(
        "[SHUTDOWN] pty-drain:start n={} blind={unprobed_kill_count}{note}",
        pending.len()
    ));

    let looks = async {
        let mut ticks_left = None;
        while ticks_left != Some(0) {
            let mut look = Sleep::new(&timers, EXIT_DRAIN_POLL);
            // The timer lives as long as this wait does.
            let _ = (&mut look.over).await;
            ticks_left = match ticks_left {
                Some(ticks) => Some(ticks - 1),
                None => {
                    pending.retain(|pid| is_process_alive(*pid));
                    pending.is_empty().then_some(settle_ticks)
                }
            };
        }
    };
    // Set before the first look, so that it is the one that counts when both come at once.
    let mut deadline = Sleep::new(&timers, EXIT_DRAIN_DEADLINE + grace);
    let timed_out = matches!(
        select(&mut deadline.over, pin!(looks)).await,
        Either::Left(_)
    );

    let elapsed_ms = timers.now_ms() - started_at;
    let lingering_pids: Vec<u32> = pending.into_iter().collect();
    if timed_out {
        let lingering: Vec<String> = lingering_pids.iter().map(u32::to_string).collect();
        log(&format!(
            "[SHUTDOWN] pty-drain:timeout {elapsed_ms}ms lingering={} blind={unprobed_kill_count}",
            lingering.join(",")
        ));
    } else {
        log(&format!("[SHUTDOWN] pty-drain:done {elapsed_ms}ms"));
    }
    ExitDrainResult {
        timed_out,
        elapsed_ms,
        lingering_pids,
        unprobed_kill_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{ManualClock, QueuedTasks};
    use kangentic_port_fixtures::load;
    use kangentic_pty_lifecycle::main_thread::Tasks as _;
    use serde_json::{Value, json};
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[test]
    fn waits_as_long_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "exit-drain") {
            let (pids, killed_count, deferred_count): (Vec<u32>, usize, usize) = case.argument(0);
            let report = PtyKillReport {
                pids,
                killed_count,
                deferred_count,
            };
            // When each process is gone. One that is not here stays.
            let gone: HashMap<u32, i64> = case.argument(1);
            let clock = ManualClock::at(0);
            let timers = Rc::new(Timers::new(clock.clone()));
            let tasks = QueuedTasks::default();
            let probes = Rc::new(RefCell::new(Vec::new()));
            let log = Rc::new(RefCell::new(Vec::new()));
            let result = Rc::new(RefCell::new(Value::Null));

            let is_alive = {
                let (clock, probes) = (clock.clone(), probes.clone());
                move |pid| {
                    probes.borrow_mut().push(json!([clock.now(), pid]));
                    gone.get(&pid).is_none_or(|gone| clock.now() < *gone)
                }
            };
            let write = {
                let log = log.clone();
                move |line: &str| log.borrow_mut().push(line.to_owned())
            };
            let drain = drain_pty_exits(timers.clone(), report, is_alive, write);
            tasks.spawn(Box::pin({
                let result = result.clone();
                async move {
                    let answer = drain.await;
                    let elapsed = Duration::from_secs_f64(answer.elapsed_ms / 1000.0).as_millis();
                    result.replace(json!({
                        "timedOut": answer.timed_out,
                        "elapsedMs": u64::try_from(elapsed).unwrap(),
                        "lingeringPids": answer.lingering_pids,
                        "unprobedKillCount": answer.unprobed_kill_count,
                    }));
                }
            }));
            tasks.run();
            for _ in 0..4000 {
                clock.pass(&timers, 1);
                tasks.run();
            }
            assert_eq!(timers.next_deadline(), None);
            case.assert_returns(
                &json!({ "result": *result.borrow(), "log": *log.borrow(), "probes": *probes.borrow() }),
            );
        }
    }
}
