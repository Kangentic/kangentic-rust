//! Whether the host still answers, and what is reported when it did not for a while.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::utility_process::late_timer::MAIN_TIMER_LATE_MS;
use kangentic_agent_common::utility_process::restart_policy::{
    ProcessAppNapState, STDERR_DRAIN_BOUND,
};
use kangentic_agent_common::utility_process::stderr_tail::{StderrSource, StderrTail};
use kangentic_shared_types::Number;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};

use super::{State, Timer, UtilityHostTransport, millis};
use crate::client::transport::{HostAnswer, RequestOptions};
use crate::protocol::{HostMethod, HostRequest};
use crate::report::{HeartbeatStall, StallOutcome, StallStderrFacts, is_held_or_none};
use crate::request_errors::{HOST_STDERR_SETTLE, HostRequestError};
use crate::scheduling_gap::{GapMark, GapSource, SchedulingGap};

const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(5_000);
/// `HEARTBEAT_UNRESPONSIVE_MS`: after this long without an answer the host counts as stalled.
const HEARTBEAT_UNRESPONSIVE: Duration = Duration::from_millis(11_000);
/// `HEARTBEAT_UNMEASURED_LATE_MS`: a timer this late says that the computer slept.
const HEARTBEAT_UNMEASURED_LATE_MS: i64 = 60_000;
/// `LATE_BEAT_SETTLE_MS`: how long the host's own line about a stall may take to arrive.
const LATE_BEAT_SETTLE: Duration = HOST_STDERR_SETTLE;
/// `HOST_GAP_LINE_WAIT_MS`: how long that line is waited for when it would say that nothing is wrong.
const HOST_GAP_LINE_WAIT: Duration = Duration::from_millis(10_000);

/// How many of the host's own lines there were at some moment.
#[derive(Debug, Clone, Copy, Default)]
struct Lines {
    held: usize,
    not_scheduled: usize,
}

impl Lines {
    fn of(stderr: Option<&Arc<StderrTail>>) -> Self {
        stderr.map_or_else(Self::default, |stderr| Self {
            held: stderr.watchdog_lines_seen(),
            not_scheduled: stderr.not_scheduled_lines_seen(),
        })
    }
}

/// `HeartbeatBeat`: a question that waits for its answer.
pub(super) struct Beat {
    number: u64,
    started_at_ms: i64,
    stderr: Option<Arc<StderrTail>>,
    /// How many held lines the text had that is kept.
    held_lines_kept: usize,
    lines: Lines,
    /// Set once the answer is overdue.
    stall: Option<Stall>,
    _overdue: Timer,
}

/// What is known when an answer is overdue.
struct Stall {
    /// How late the timer itself was.
    timer_late_ms: i64,
    in_flight: Vec<String>,
    host_app_nap: ProcessAppNapState,
    is_agent_working: bool,
}

/// A stall with its end.
pub(super) struct EndedStall {
    stderr: Option<Arc<StderrTail>>,
    held_lines_kept: usize,
    lines: Lines,
    stall: Stall,
    outcome: StallOutcome,
    answered_after_ms: Option<i64>,
}

/// A stall with its end, and what comes before it is told.
struct Ending {
    ended: Arc<EndedStall>,
    /// macOS may have left the host unrun, which a line of the host would say.
    may_be_os: bool,
    /// It waits for what the host writes about it.
    settles: bool,
    /// Done once the last lines of a host that exited are read.
    drained: Option<BoxFuture<'static, ()>>,
}

impl Ending {
    fn of(ended: EndedStall) -> Self {
        let host_app_nap = ended.stall.host_app_nap;
        let may_be_os =
            ended.outcome == StallOutcome::Answered && is_held_or_none(host_app_nap.as_str());
        let drained = match &ended.stderr {
            Some(stderr) if ended.outcome == StallOutcome::HostExited => {
                stderr.when_drained(STDERR_DRAIN_BOUND)
            }
            _ => None,
        };
        Self {
            settles: ended.is_timer_late() || may_be_os,
            may_be_os,
            drained,
            ended: Arc::new(ended),
        }
    }
}

impl Beat {
    /// `None` when it was answered in time.
    fn ended(self, outcome: StallOutcome, answered_after_ms: Option<i64>) -> Option<EndedStall> {
        Some(EndedStall {
            stderr: self.stderr,
            held_lines_kept: self.held_lines_kept,
            lines: self.lines,
            stall: self.stall?,
            outcome,
            answered_after_ms,
        })
    }
}

impl EndedStall {
    /// The timer fired late, so this process did not run either.
    fn is_timer_late(&self) -> bool {
        self.stall.timer_late_ms as f64 > MAIN_TIMER_LATE_MS
    }

    fn new_lines(&self) -> StallStderrFacts {
        let now = Lines::of(self.stderr.as_ref());
        StallStderrFacts {
            new_held_lines: now.held > self.lines.held,
            new_not_scheduled_lines: now.not_scheduled > self.lines.not_scheduled,
        }
    }

    /// `mainHeldNotHost(beat)`
    fn is_only_this_process_held(&self) -> bool {
        self.is_timer_late() && !self.new_lines().new_held_lines
    }

    /// `hostLineSince(beat)`
    fn has_host_line(&self) -> bool {
        let new = self.new_lines();
        new.new_held_lines || new.new_not_scheduled_lines
    }

    /// `stallOf(beat, outcome, answeredAfterMs)`
    fn report(&self) -> HeartbeatStall {
        HeartbeatStall {
            unanswered_ms: Number::new(HEARTBEAT_UNRESPONSIVE.as_millis() as f64),
            outcome: self.outcome,
            answered_after_ms: self
                .answered_after_ms
                .map(|elapsed| Number::new(elapsed as f64)),
            timer_late_ms: Number::new(self.stall.timer_late_ms as f64),
            in_flight: self.stall.in_flight.clone(),
            stderr_tail: self
                .stderr
                .as_ref()
                .map(|stderr| stderr.snapshot())
                .unwrap_or_default(),
            watchdog_lines_before: Number::from(self.held_lines_kept),
            host_app_nap_activity: self.stall.host_app_nap,
        }
    }
}

/// When the host last wrote that it was held.
#[derive(Default)]
pub(super) struct Holds {
    lines_noted: usize,
    noted_at_ms: Option<i64>,
}

impl State {
    /// `noteHostHolds(now)`
    fn note_host_holds(&mut self, now_ms: i64) {
        let seen = Lines::of(self.stderr()).held;
        if seen > self.holds.lines_noted {
            self.holds.noted_at_ms = Some(now_ms);
        }
        self.holds.lines_noted = seen;
    }

    /// `pendingMethodsBesidePing()`
    fn methods_in_flight(&self) -> Vec<String> {
        let methods: BTreeSet<_> = self
            .pending
            .values()
            .filter(|pending| pending.method != HostMethod::Ping)
            .map(|pending| pending.method.as_str())
            .collect();
        methods.into_iter().map(str::to_owned).collect()
    }
}

impl UtilityHostTransport {
    /// `startHeartbeat()`
    pub(super) fn start_heartbeat(&self, state: &mut State) {
        state.timers += 1;
        let this = self.this.clone();
        let task = self.runtime.spawn(async move {
            let mut ticks = interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let Some(this) = this.upgrade() else { break };
                this.beat();
            }
        });
        state.heartbeat = Some(Timer {
            number: state.timers,
            task: task.abort_handle(),
        });
    }

    fn beat(&self) {
        let now_ms = self.parts.clock.now_ms();
        self.change(|state| {
            state.note_host_holds(now_ms);
            // The heartbeat of a host that is gone may still come once.
            if state.beat.is_some() || state.heartbeat.is_none() {
                return;
            }
            let overdue = self.after(state, HEARTBEAT_UNRESPONSIVE, Self::on_overdue);
            let number = overdue.number;
            let stderr = state.stderr().cloned();
            state.beat = Some(Beat {
                number,
                started_at_ms: now_ms,
                held_lines_kept: stderr
                    .as_ref()
                    .map_or(0, |stderr| stderr.watchdog_line_count()),
                lines: Lines::of(stderr.as_ref()),
                stderr,
                stall: None,
                _overdue: overdue,
            });
            let options = RequestOptions {
                guards_late_timer: false,
                ..RequestOptions::default()
            };
            let this = self.this.clone();
            let take = move |answer| {
                if let Some(this) = this.upgrade() {
                    this.on_heartbeat_answer(number, answer);
                }
            };
            self.send_request(state, HostRequest::Ping {}, options, Box::new(take));
        });
    }

    fn on_overdue(&self, number: u64) {
        let is_agent_working = self.parts.is_agent_working.as_ref().is_none_or(|ask| ask());
        let now_ms = self.parts.clock.now_ms();
        self.change(|state| {
            let in_flight = state.methods_in_flight();
            let host_app_nap = state.host_app_nap.unwrap_or(ProcessAppNapState::Unreported);
            let Some(beat) = state.beat.as_mut().filter(|beat| beat.number == number) else {
                return;
            };
            let waited_ms = now_ms - beat.started_at_ms;
            let timer_late_ms = (waited_ms - millis(HEARTBEAT_UNRESPONSIVE)).max(0);
            if timer_late_ms > HEARTBEAT_UNMEASURED_LATE_MS {
                tracing::info!(
                    "[pty-host] a heartbeat spanned {} s with main not running; not measured",
                    seconds(timer_late_ms)
                );
                return;
            }
            beat.stall = Some(Stall {
                timer_late_ms,
                in_flight,
                host_app_nap,
                is_agent_working,
            });
            tracing::warn!(
                "[pty-host] has not answered a heartbeat for {} s; terminals may be stalled",
                HEARTBEAT_UNRESPONSIVE.as_secs()
            );
        });
    }

    fn on_heartbeat_answer(&self, number: u64, answer: HostAnswer) {
        let now_ms = self.parts.clock.now_ms();
        let mut refusal = None;
        // All in one go, so a quit on another thread finds the stall either open or waiting for its line.
        let ending = self.change(|state| {
            if state.is_shutting_down {
                return None;
            }
            let beat = state.beat.take_if(|beat| beat.number == number)?;
            let ended = match answer {
                Ok(_) => {
                    let elapsed_ms = now_ms - beat.started_at_ms;
                    if beat.stall.is_some() {
                        tracing::warn!("[pty-host] answered a heartbeat after {elapsed_ms} ms");
                    }
                    beat.ended(StallOutcome::Answered, Some(elapsed_ms))
                }
                Err(HostRequestError::Exited(_)) => beat.ended(StallOutcome::HostExited, None),
                Err(HostRequestError::Timeout { .. }) => beat.ended(StallOutcome::NoAnswer, None),
                Err(HostRequestError::Refused(error)) => {
                    refusal = Some(error);
                    None
                }
            };
            let ending = Ending::of(ended?);
            if ending.settles && ending.drained.is_none() {
                state.settling = Some(Arc::clone(&ending.ended));
            }
            Some(ending)
        });
        if let Some(error) = refusal {
            (self.parts.report_ping_failure)(&error);
        }
        if let Some(ending) = ending {
            self.end_stall(ending);
        }
    }

    /// `endStall(beat, outcome, answeredAfterMs)`
    fn end_stall(&self, ending: Ending) {
        let Ending {
            ended,
            may_be_os,
            settles,
            drained,
        } = ending;
        let this = self.this.clone();
        if let Some(drained) = drained {
            self.runtime.spawn(async move {
                drained.await;
                if let Some(this) = this.upgrade() {
                    this.tell_stall(&ended, settles);
                }
            });
        } else if settles {
            let waits_for_line = may_be_os
                && self.parts.reports.stall_may_be_os_scheduling(
                    ended.stall.host_app_nap,
                    ended.stall.is_agent_working,
                );
            let started_at_ms = self.parts.clock.now_ms();
            self.runtime.spawn(async move {
                loop {
                    sleep(LATE_BEAT_SETTLE).await;
                    let Some(this) = this.upgrade() else { return };
                    let waited_ms = this.parts.clock.now_ms() - started_at_ms;
                    if waits_for_line
                        && !ended.has_host_line()
                        && waited_ms < millis(HOST_GAP_LINE_WAIT)
                    {
                        continue;
                    }
                    this.change(|state| {
                        state
                            .settling
                            .take_if(|settling| Arc::ptr_eq(settling, &ended))
                    });
                    this.tell_stall(&ended, settles);
                    return;
                }
            });
        } else {
            self.tell_stall(&ended, settles);
        }
    }

    fn is_os_stall(&self, ended: &EndedStall) -> bool {
        ended.stderr.is_some()
            && self.parts.reports.is_os_scheduling_stall(
                ended.outcome,
                ended.stall.host_app_nap,
                ended.stall.is_agent_working,
                ended.new_lines(),
            )
    }

    /// Reports a stall, unless what the host wrote meanwhile says that the host was not at fault.
    fn tell_stall(&self, ended: &EndedStall, has_settled: bool) {
        if has_settled {
            if self.is_shutting_down() {
                return;
            }
            if ended.is_only_this_process_held() {
                tracing::info!(
                    "[pty-host] a heartbeat timer fired {} s late with no hold in the host; main's loop was held, not measured",
                    seconds(ended.stall.timer_late_ms)
                );
                return;
            }
            if self.is_os_stall(ended) {
                self.parts
                    .reports
                    .note_os_scheduling_stall(ended.answered_after_ms);
                return;
            }
        }
        self.parts.reports.heartbeat_stall(&ended.report());
    }

    /// `recordStallAtQuit()`: nothing is sent while the app quits, so the next start does.
    pub(super) fn record_stall_at_quit(&self) {
        let (settling, beat) = self.change(|state| (state.settling.take(), state.beat.take()));
        if let Some(settling) = settling
            && !settling.is_only_this_process_held()
            && !self.is_os_stall(&settling)
        {
            self.write_stall_at_quit(&settling);
        }
        if let Some(open) = beat.and_then(|beat| beat.ended(StallOutcome::Shutdown, None))
            && !open.is_only_this_process_held()
        {
            self.write_stall_at_quit(&open);
        }
    }

    fn write_stall_at_quit(&self, ended: &EndedStall) {
        let Some(file) = &self.parts.stall_at_quit_file else {
            return;
        };
        if let Err(error) = self
            .parts
            .reports
            .record_stall_at_quit(file, &ended.report())
        {
            tracing::warn!(
                "[pty-host] could not record a heartbeat stall for the next launch: {error}"
            );
        }
    }

    /// `hostHeldWithin(windowMs, now)`: whether the host's own work held it up in this last while.
    #[must_use]
    pub fn host_held_within(&self, window: Duration) -> SchedulingGap {
        let now_ms = self.parts.clock.now_ms();
        self.change(|state| {
            if state.fallback.is_some() || state.child.is_none() {
                return SchedulingGap::Unknown;
            }
            state.note_host_holds(now_ms);
            let was_held = state
                .holds
                .noted_at_ms
                .is_some_and(|noted_at_ms| now_ms - noted_at_ms <= millis(window));
            yes_or_no(was_held)
        })
    }
}

/// `notScheduledMark()` and `notScheduledSince(mark)`
impl GapSource for UtilityHostTransport {
    fn mark(&self) -> GapMark {
        self.change(|state| GapMark {
            host_run: state.child.as_ref().map(|child| child.run),
            seen: Lines::of(state.stderr()).not_scheduled,
        })
    }

    fn since(&self, mark: &GapMark) -> SchedulingGap {
        let now = self.mark();
        if mark.host_run.is_none() || now.host_run != mark.host_run {
            return SchedulingGap::Unknown;
        }
        yes_or_no(now.seen > mark.seen)
    }
}

const fn yes_or_no(is_so: bool) -> SchedulingGap {
    if is_so {
        SchedulingGap::Yes
    } else {
        SchedulingGap::No
    }
}

/// `Math.round(ms / 1000)`
pub(super) const fn seconds(milliseconds: i64) -> i64 {
    (milliseconds + 500) / 1_000
}
