//! Watches the app's loop, and writes down each stall a person can notice: how long it was, which timed work
//! ran in it, and what the CPU did.
//!
//! The last part needs a CPU profile that was already running when the stall began. V8 stands still for up to
//! 276 ms when a profile starts and none runs yet, so two run at all times and the next starts before the
//! older ends. Rust has no such profiler. Without [`CpuProfiles`] a stall is still written down, with no
//! functions and no file.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::{
    DELAY_RESOLUTION_MS, LagMonitor, SPIKE_THRESHOLD_MS,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at, sleep};

use super::cpu_profile::{CpuProfile, CpuProfiles, ProfileError, ProfileSummary, RunningProfile};
use crate::{file_time, iso_string, lock, rounded_tenth};

const CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// A delay from here on is a stall.
pub const STALL_THRESHOLD_MS: f64 = SPIKE_THRESHOLD_MS;
/// How long a profile runs before the next takes its place.
pub const ROLL_MS: i64 = 15_000;
/// Stalls this close together share one save.
pub const SAVE_COOLDOWN_MS: i64 = 5_000;
const TAIL_MARGIN_MS: i64 = 1_000;
const MIN_TAIL_MS: i64 = 3_000;
const OWN_BLOCK_SLACK_MS: f64 = 32.0;
const KEEP_FILES: usize = 60;
const KEEP_SUMMARIES: usize = 50;
const MAX_CAPTURE_MS: f64 = 120_000.0;
const OWN_LABEL_PREFIX: &str = "diag:stall-profiler:";
const START_LABEL: &str = "diag:stall-profiler:start";
const ROLL_LABEL: &str = "diag:stall-profiler:roll";
const SAVE_LABEL: &str = "diag:stall-profiler:save";
/// What the delay window after a save is marked with.
pub const SAVE_NOTE: &str = "stall-profiler";

/// A piece of timed work that ran in a stall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlowSpan {
    pub label: String,
    pub ms: Number,
}

/// One stall, or several within [`SAVE_COOLDOWN_MS`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StallProfileSummary {
    pub detected_at: String,
    pub max_delay_ms: Number,
    pub slow_spans: Vec<SlowSpan>,
    pub stalled_checks: u32,
    #[serde(flatten)]
    pub profile: ProfileSummary,
    pub profile_ms: Number,
    pub save_ms: Number,
    pub summary_ms: Number,
    /// Where the whole profile is.
    pub file: Option<String>,
}

/// Told of each stall, on a thread for work that blocks.
pub type StallSummaryListener = Arc<dyn Fn(&StallProfileSummary) + Send + Sync>;

/// `stallProfileDirectory(userDataPath)`
#[must_use]
pub fn stall_profile_directory(user_data_path: &str, platform: Platform) -> String {
    platform.join(&[user_data_path, "stall-profiles"])
}

/// What a profile that was asked for says.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuCapture {
    pub file: Option<String>,
    pub duration_ms: Number,
    #[serde(flatten)]
    pub profile: ProfileSummary,
}

/// The longest wait between two turns of a timer that asks for one every millisecond, since the last reset.
#[derive(Default)]
struct DelayReading {
    last_turn: Option<f64>,
    longest_ms: f64,
}

impl DelayReading {
    /// The first turn after a reset only sets the start, as in Node.
    fn turn(&mut self, elapsed_ms: f64) {
        if let Some(last) = self.last_turn.replace(elapsed_ms) {
            self.longest_ms = self.longest_ms.max(elapsed_ms - last);
        }
    }
}

struct LiveProfile {
    /// `None` when the app has no profiler.
    running: Option<Box<dyn RunningProfile>>,
    started_at_ms: i64,
}

impl LiveProfile {
    fn stop(self) -> Result<Option<String>, ProfileError> {
        self.running.map(RunningProfile::stop).transpose()
    }
}

struct PendingStall {
    detected_at_ms: i64,
    window_start_ms: i64,
    max_delay_ms: f64,
    slow_spans: Vec<SlowSpan>,
    stalled_checks: u32,
}

struct Rolling {
    older: LiveProfile,
    newer: LiveProfile,
    last_check_at_ms: i64,
    last_turnover_at_ms: i64,
    last_save_at_ms: Option<i64>,
    pending: Option<PendingStall>,
    /// How long the last turnover held the loop, which the next reading holds too.
    own_block_ms: f64,
}

struct Turned {
    text: Option<String>,
    started_at_ms: i64,
    held_ms: f64,
}

/// A stall whose profile has ended and is not on disk yet.
struct Save {
    stall: PendingStall,
    text: Option<String>,
    save_ms: f64,
    profile_ms: i64,
    tail_ms: i64,
}

/// What the profiler is built from.
#[derive(Clone)]
pub struct StallProfilerParts {
    pub profiles: Option<Arc<dyn CpuProfiles>>,
    pub monitor: Arc<LagMonitor>,
    pub clock: Arc<dyn MeasuringClock>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    /// See [`stall_profile_directory`].
    pub directory: String,
}

/// The stall profiler of the app. Its stalls stay when it stops.
pub struct StallProfiler {
    parts: StallProfilerParts,
    delay: Mutex<DelayReading>,
    rolling: Mutex<Option<Rolling>>,
    timers: Mutex<Vec<JoinHandle<()>>>,
    summaries: Mutex<VecDeque<StallProfileSummary>>,
    listener: Mutex<Option<StallSummaryListener>>,
}

impl StallProfiler {
    #[must_use]
    pub fn new(parts: StallProfilerParts) -> Self {
        Self {
            parts,
            delay: Mutex::default(),
            rolling: Mutex::default(),
            timers: Mutex::default(),
            summaries: Mutex::default(),
            listener: Mutex::default(),
        }
    }

    /// `startStallProfiler(profileDirectory)`: watches the tokio runtime this is called in. Does nothing when
    /// it runs.
    pub fn start(self: &Arc<Self>) {
        if self.is_running() {
            return;
        }
        self.stop();
        if let Err(error) = self.begin() {
            tracing::warn!("[stall-profiler] could not start: {error}");
            return;
        }
        let (watched, checked) = (Arc::clone(self), Arc::clone(self));
        *lock(&self.timers) = vec![
            tokio::spawn(async move {
                let mut timer = interval(Duration::from_secs_f64(DELAY_RESOLUTION_MS / 1000.0));
                timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
                loop {
                    timer.tick().await;
                    let elapsed_ms = watched.parts.clock.elapsed_ms();
                    lock(&watched.delay).turn(elapsed_ms);
                }
            }),
            tokio::spawn(async move {
                let mut timer = interval_at(Instant::now() + CHECK_INTERVAL, CHECK_INTERVAL);
                timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
                loop {
                    timer.tick().await;
                    if let Some(save) = checked.check() {
                        let profiler = Arc::clone(&checked);
                        tokio::task::spawn_blocking(move || profiler.finish(save));
                    }
                }
            }),
        ];
    }

    /// `stopStallProfiler()`. A stall that is being written down still ends up in [`Self::summaries`].
    pub fn stop(&self) {
        for timer in lock(&self.timers).drain(..) {
            timer.abort();
        }
        if let Some(rolling) = lock(&self.rolling).take() {
            // The profiles are not wanted any more.
            let _ = rolling.older.stop();
            let _ = rolling.newer.stop();
        }
    }

    /// `isStallProfilerRunning()`
    #[must_use]
    pub fn is_running(&self) -> bool {
        lock(&self.rolling).is_some()
    }

    /// `getStallProfiles()`: the last 50 stalls, the oldest first.
    #[must_use]
    pub fn summaries(&self) -> Vec<StallProfileSummary> {
        lock(&self.summaries).iter().cloned().collect()
    }

    /// `setStallSummaryListener(listener)`
    pub fn set_listener(&self, listener: Option<StallSummaryListener>) {
        *lock(&self.listener) = listener;
    }

    fn start_profile(&self, started_at_ms: i64) -> Result<LiveProfile, ProfileError> {
        let running = (self.parts.profiles.as_ref()).map(|profiles| profiles.start());
        Ok(LiveProfile {
            running: running.transpose()?,
            started_at_ms,
        })
    }

    fn begin(&self) -> Result<(), ProfileError> {
        let StallProfilerParts { clock, monitor, .. } = &self.parts;
        monitor.close_delay_window();
        let started_at = clock.elapsed_ms();
        let mut older = self.start_profile(0)?;
        monitor.record_sync_span(START_LABEL, clock.elapsed_ms() - started_at);
        let now = clock.now_ms();
        older.started_at_ms = now;
        let newer = match self.start_profile(now) {
            Ok(newer) => newer,
            Err(error) => {
                // The caller hears why the second did not start.
                let _ = older.stop();
                return Err(error);
            }
        };
        *lock(&self.delay) = DelayReading::default();
        *lock(&self.rolling) = Some(Rolling {
            older,
            newer,
            last_check_at_ms: now,
            last_turnover_at_ms: now,
            last_save_at_ms: None,
            pending: None,
            own_block_ms: 0.0,
        });
        Ok(())
    }

    /// Once a second: notes a stall, and ends the older profile when one is to be saved or it is old.
    fn check(&self) -> Option<Save> {
        let mut state = lock(&self.rolling);
        let rolling = state.as_mut()?;
        let now = self.parts.clock.now_ms();
        let window_start_ms = std::mem::replace(&mut rolling.last_check_at_ms, now);
        let own_block_ms = std::mem::take(&mut rolling.own_block_ms);
        let max_delay_ms = {
            let mut delay = lock(&self.delay);
            let longest_ms = delay.longest_ms;
            if longest_ms >= STALL_THRESHOLD_MS {
                *delay = DelayReading::default();
            }
            longest_ms
        };
        let is_own_block = own_block_ms > 0.0 && max_delay_ms <= own_block_ms + OWN_BLOCK_SLACK_MS;
        if max_delay_ms >= STALL_THRESHOLD_MS && !is_own_block {
            self.note_stall(rolling, now, window_start_ms, max_delay_ms);
        }
        if rolling.pending.is_some() {
            if (rolling.last_save_at_ms).is_some_and(|saved| now - saved < SAVE_COOLDOWN_MS) {
                return None;
            }
            let stall = rolling.pending.take()?;
            return self.save(&mut state, now, stall);
        }
        if now - rolling.last_turnover_at_ms >= ROLL_MS
            && let Some(turned) = self.turn_over(&mut state, now)
        {
            self.parts
                .monitor
                .record_sync_span(ROLL_LABEL, turned.held_ms);
        }
        None
    }

    fn note_stall(&self, rolling: &mut Rolling, now: i64, window_start_ms: i64, max_delay_ms: f64) {
        let spans = self.parts.monitor.slow_sync_work_since(window_start_ms);
        let slow_spans = (spans.into_iter())
            .filter(|span| !span.label.starts_with(OWN_LABEL_PREFIX))
            .map(|span| SlowSpan {
                label: span.label,
                ms: span.ms,
            });
        let pending = rolling.pending.get_or_insert_with(|| PendingStall {
            detected_at_ms: now,
            window_start_ms,
            max_delay_ms,
            slow_spans: Vec::new(),
            stalled_checks: 0,
        });
        pending.max_delay_ms = pending.max_delay_ms.max(max_delay_ms);
        pending.slow_spans.extend(slow_spans);
        pending.stalled_checks += 1;
    }

    /// Ends the older profile, after the next has started. A failure ends the profiler.
    fn turn_over(&self, state: &mut Option<Rolling>, now: i64) -> Option<Turned> {
        let rolling = state.take()?;
        let started_at = self.parts.clock.elapsed_ms();
        let started_at_ms = rolling.older.started_at_ms;
        let (next, text) = match self.start_profile(now) {
            Ok(next) => (Some(next), rolling.older.stop()),
            Err(error) => {
                // The error of the start is told below.
                let _ = rolling.older.stop();
                (None, Err(error))
            }
        };
        match (next, text) {
            (Some(next), Ok(text)) => {
                let held_ms = self.parts.clock.elapsed_ms() - started_at;
                *state = Some(Rolling {
                    older: rolling.newer,
                    newer: next,
                    last_turnover_at_ms: now,
                    own_block_ms: rolling.own_block_ms.max(held_ms),
                    ..rolling
                });
                Some(Turned {
                    text,
                    started_at_ms,
                    held_ms,
                })
            }
            (next, text) => {
                if let Err(error) = text {
                    tracing::warn!(
                        "[stall-profiler] could not roll the profile; stopping: {error}"
                    );
                }
                for live in next.into_iter().chain([rolling.newer]) {
                    // The profiler ends here, and the profiles are not wanted any more.
                    let _ = live.stop();
                }
                None
            }
        }
    }

    fn save(&self, state: &mut Option<Rolling>, now: i64, stall: PendingStall) -> Option<Save> {
        let monitor = &self.parts.monitor;
        monitor.close_delay_window();
        let turned = self.turn_over(state, now)?;
        monitor.record_sync_span(SAVE_LABEL, turned.held_ms);
        monitor.mark_current_delay_window(SAVE_NOTE);
        if let Some(rolling) = state {
            rolling.last_save_at_ms = Some(now);
        }
        Some(Save {
            tail_ms: MIN_TAIL_MS.max(now - stall.window_start_ms + TAIL_MARGIN_MS),
            stall,
            text: turned.text,
            save_ms: turned.held_ms,
            profile_ms: now - turned.started_at_ms,
        })
    }

    /// Writes the profile and says what is in it. It waits for the disk, so it runs away from the loop. The
    /// original reads the profile on the loop, and counts that as work which held the app up.
    fn finish(&self, save: Save) {
        let Save { stall, text, .. } = save;
        let clock = &self.parts.clock;
        let file =
            (text.as_deref()).and_then(|text| self.write_profile(stall.detected_at_ms, text));
        let started_at = clock.elapsed_ms();
        let profile =
            text.map_or_else(ProfileSummary::default, |text| {
                match serde_json::from_str::<CpuProfile>(&text) {
                    Ok(profile) => profile.summarize(Some(milliseconds(save.tail_ms).get())),
                    Err(error) => {
                        tracing::warn!("[stall-profiler] could not summarise a profile: {error}");
                        ProfileSummary::default()
                    }
                }
            });
        let summary = StallProfileSummary {
            detected_at: iso_string(stall.detected_at_ms),
            max_delay_ms: rounded_tenth(stall.max_delay_ms),
            slow_spans: stall.slow_spans,
            stalled_checks: stall.stalled_checks,
            profile,
            profile_ms: milliseconds(save.profile_ms),
            save_ms: rounded_tenth(save.save_ms),
            summary_ms: rounded_tenth(clock.elapsed_ms() - started_at),
            file,
        };
        {
            let mut summaries = lock(&self.summaries);
            summaries.push_back(summary.clone());
            while summaries.len() > KEEP_SUMMARIES {
                summaries.pop_front();
            }
        }
        let listener = lock(&self.listener).clone();
        if let Some(listener) = listener {
            listener(&summary);
        }
    }

    fn write_profile(&self, detected_at_ms: i64, text: &str) -> Option<String> {
        let name = format!("main-{}.cpuprofile", file_time(detected_at_ms));
        let file = self
            .write_file(&name, text)
            .inspect_err(|error| {
                tracing::warn!("[stall-profiler] could not save a profile: {error}")
            })
            .ok()?;
        self.prune_profiles();
        Some(file)
    }

    fn write_file(&self, name: &str, text: &str) -> std::io::Result<String> {
        let StallProfilerParts {
            files, directory, ..
        } = &self.parts;
        files.create_directories(directory)?;
        let file = self.parts.platform.join(&[directory, name]);
        files.write(&file, text.as_bytes())?;
        Ok(file)
    }

    fn prune_profiles(&self) {
        let StallProfilerParts {
            files, directory, ..
        } = &self.parts;
        let mut names = match files.names_in(directory) {
            Ok(names) => names,
            Err(error) => {
                tracing::warn!("[stall-profiler] could not list old profiles: {error}");
                return;
            }
        };
        names.retain(|name| name.starts_with("main-") && name.ends_with(".cpuprofile"));
        names.sort();
        for name in names.iter().rev().skip(KEEP_FILES) {
            // One that somebody has open goes the next time.
            let _ = files.remove_file(&self.parts.platform.join(&[directory, name]));
        }
    }

    /// `captureCpuProfile(profileDirectory, durationMs)`: profiles the app for a while, whatever happens in
    /// it.
    pub async fn capture(self: &Arc<Self>, duration_ms: f64) -> Result<CpuCapture, ProfileError> {
        let Some(profiles) = &self.parts.profiles else {
            return Err(ProfileError("This build has no CPU profiler.".to_owned()));
        };
        let duration_ms = js::round(duration_ms).clamp(100.0, MAX_CAPTURE_MS);
        let running = profiles.start()?;
        sleep(Duration::from_secs_f64(duration_ms / 1000.0)).await;
        let text = running.stop()?;
        let profiler = Arc::clone(self);
        let written = tokio::task::spawn_blocking(move || {
            let name = format!(
                "capture-{}.cpuprofile",
                file_time(profiler.parts.clock.now_ms())
            );
            let file = (profiler.write_file(&name, &text)).inspect_err(|error| {
                tracing::warn!("[cpu-profile] could not save the capture: {error}")
            });
            let profile = serde_json::from_str::<CpuProfile>(&text);
            (file.ok(), profile.map(|profile| profile.summarize(None)))
        });
        let (file, profile) = written
            .await
            .map_err(|error| ProfileError(error.to_string()))?;
        Ok(CpuCapture {
            file,
            duration_ms: Number::new(duration_ms),
            profile: profile.map_err(|error| ProfileError(error.to_string()))?,
        })
    }
}

fn milliseconds(time: i64) -> Number {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a stretch of time is far below 2^53 ms"
    )]
    Number::new(time as f64)
}

#[cfg(test)]
mod tests;
