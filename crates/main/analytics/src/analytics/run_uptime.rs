//! How long each run lasted and how it ended, kept in a file the next start reads.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_protocol::wire::json_value::javascript_number;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::{Value, json};

use super::umami::UmamiProps;
use crate::js;
use crate::outside::{Files, read_json};
use crate::words::words;

/// How often a run writes down that it is alive.
pub const RUN_UPTIME_CHECKPOINT_INTERVAL_MS: i64 = 60_000;

words! {
    /// How a run ended. One that never said so ended abruptly: a crash, a kill or a power cut.
    RunExit {
        Clean = "clean",
        Failsafe = "failsafe",
        Abrupt = "abrupt",
    }
}

words! {
    /// The two ends a run can write down itself.
    RecordedExit {
        Clean = "clean",
        Failsafe = "failsafe",
    }
}

words! {
    /// What began a quit.
    QuitBy {
        Update = "update",
        Os = "os",
        User = "user",
    }
}

/// The run before this one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviousRun {
    pub uptime_seconds: Number,
    pub exit: RunExit,
    pub last_alive_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quit_by: Option<QuitBy>,
}

fn read_previous_run(files: &dyn Files, path: &Path) -> Option<PreviousRun> {
    let record = read_json(files, path)?;
    let uptime_seconds = Number::new(record.get("uptimeSeconds")?.as_f64()?);
    let exit = match js::text_member(&record, "exit") {
        Some("clean") => RunExit::Clean,
        Some("failsafe") => RunExit::Failsafe,
        _ => RunExit::Abrupt,
    };
    let quit_by = js::text_member(&record, "quitBy").and_then(QuitBy::from_text);
    Some(PreviousRun {
        uptime_seconds,
        exit,
        last_alive_at: js::text_member(&record, "at").map(str::to_owned),
        quit_by: quit_by.filter(|_| exit != RunExit::Abrupt),
    })
}

/// Writes JSON beside the file and renames it into place.
pub type AtomicWriteJson = Box<dyn Fn(&Path, &Value) -> io::Result<()> + Send + Sync>;

/// This run's record, and what the last run's said. One for the whole app.
pub struct RunUptime {
    files: Arc<dyn Files>,
    atomic_write_json: AtomicWriteJson,
    quit_by_noted: Box<dyn Fn() -> QuitBy + Send + Sync>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The record's file and when this run started. Empty until [`RunUptime::init`].
    run: Option<(PathBuf, i64)>,
    exit_recorded: bool,
    previous_run: Option<PreviousRun>,
}

/// Rounded as `Math.round` does, half a second up.
const fn elapsed_seconds(started_at: i64, now: i64) -> i64 {
    let seconds = (now - started_at + 500).div_euclid(1000);
    if seconds > 0 { seconds } else { 0 }
}

impl RunUptime {
    #[must_use]
    pub fn new(
        files: Arc<dyn Files>,
        atomic_write_json: AtomicWriteJson,
        quit_by_noted: Box<dyn Fn() -> QuitBy + Send + Sync>,
    ) -> Self {
        Self {
            files,
            atomic_write_json,
            quit_by_noted,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A record that cannot be written makes the next start say this run ended abruptly, or not at all.
    fn write(&self, path: &Path, record: &Value) {
        if (self.atomic_write_json)(path, record).is_err() {
            // The next start then says that this run ended abruptly, or says nothing.
            let _ = self
                .files
                .write(path, &format!("{}\n", js::stringify_pretty(record)));
        }
    }

    /// What the file says, without starting this run's record.
    #[must_use]
    pub fn peek_previous_run(&self, path: &Path) -> Option<PreviousRun> {
        read_previous_run(&*self.files, path)
    }

    /// Reads the last run's record and starts this run's in its place.
    pub fn init(&self, path: &Path, started_at: i64) {
        let mut state = self.state();
        state.previous_run = read_previous_run(&*self.files, path);
        state.run = Some((path.to_owned(), started_at));
        state.exit_recorded = false;
        let record = json!({ "uptimeSeconds": 0, "exit": null, "at": js::iso_time(started_at) });
        self.write(path, &record);
    }

    /// Writes down that the run is alive. Does nothing once its end is written.
    pub fn checkpoint(&self, now: i64) {
        let state = self.state();
        let Some((path, started_at)) = state.run.as_ref().filter(|_| !state.exit_recorded) else {
            return;
        };
        let uptime = elapsed_seconds(*started_at, now);
        self.write(
            path,
            &json!({ "uptimeSeconds": uptime, "exit": null, "at": js::iso_time(now) }),
        );
    }

    /// Writes down how the run ends. A later call wins: the failsafe can fire after a clean end.
    pub fn record_exit(&self, kind: RecordedExit, now: i64) {
        let mut state = self.state();
        state.exit_recorded |= state.run.is_some();
        let Some((path, started_at)) = &state.run else {
            return;
        };
        let record = json!({
            "uptimeSeconds": elapsed_seconds(*started_at, now),
            "exit": kind,
            "at": js::iso_time(now),
            "quitBy": (self.quit_by_noted)(),
        });
        self.write(path, &record);
    }

    /// What the launch event says about the last run. Empty on a first launch.
    #[must_use]
    pub fn previous_run_launch_props(&self) -> UmamiProps {
        let state = self.state();
        let Some(previous) = &state.previous_run else {
            return UmamiProps::new();
        };
        UmamiProps::from([
            (
                "lastRunUptimeSeconds".to_owned(),
                previous.uptime_seconds.into(),
            ),
            (
                "lastRunUptime".to_owned(),
                bucket_uptime_seconds(previous.uptime_seconds.get()).into(),
            ),
            ("lastRunExit".to_owned(), previous.exit.as_str().into()),
        ])
    }

    #[must_use]
    pub fn previous_run_last_alive_at(&self) -> Option<String> {
        self.state().previous_run.as_ref()?.last_alive_at.clone()
    }

    /// The line the log opens with.
    #[must_use]
    pub fn previous_run_log_line(&self) -> String {
        let state = self.state();
        let Some(previous) = &state.previous_run else {
            return "[startup] previous run: none".to_owned();
        };
        format!(
            "[startup] previous run: exit={} uptime={} lastAliveAt={}",
            previous.exit,
            format_uptime_seconds(previous.uptime_seconds.get()),
            previous.last_alive_at.as_deref().unwrap_or("unknown"),
        )
    }

    /// How long this run has lasted.
    #[must_use]
    pub fn current_bucket(&self, now: i64) -> &'static str {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a run lasts far under 2^53 seconds"
        )]
        self.state()
            .run
            .as_ref()
            .map_or("unknown", |(_, started_at)| {
                bucket_uptime_seconds(elapsed_seconds(*started_at, now) as f64)
            })
    }
}

fn format_uptime_seconds(total: f64) -> String {
    let hours = (total / 3600.0).floor();
    let minutes = (total % 3600.0 / 60.0).floor();
    let seconds = (total % 60.0).floor();
    let [hours_text, minutes_text, seconds_text] = [hours, minutes, seconds].map(javascript_number);
    if hours > 0.0 {
        format!("{hours_text}h{minutes_text}m")
    } else if minutes > 0.0 {
        format!("{minutes_text}m{seconds_text}s")
    } else {
        format!("{seconds_text}s")
    }
}

#[must_use]
pub fn bucket_uptime_seconds(seconds: f64) -> &'static str {
    match seconds {
        seconds if seconds < 60.0 => "<1m",
        seconds if seconds < 300.0 => "1-5m",
        seconds if seconds < 1800.0 => "5-30m",
        seconds if seconds < 7200.0 => "30m-2h",
        seconds if seconds < 28_800.0 => "2-8h",
        _ => "8h+",
    }
}
