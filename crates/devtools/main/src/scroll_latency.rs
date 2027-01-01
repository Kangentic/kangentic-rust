//! Drives or watches a terminal for a while, and says where the time between an input and its picture went.

pub mod report;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_browser_cdp::capture_bounds::Point;
use kangentic_browser_cdp::{EvaluateOptions, PageDriver};
use kangentic_diagnostics::lag::round_trip_probe::HostRoundTripReading;
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::RoundTripInput;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::time::sleep;

use self::report::{ScrollLatencyReport, WindowReading, build_scroll_latency_report};
use crate::lag::cpu_profile::{BusyProfileSummary, CpuProfile};
use crate::reply::{Reply, Unexpected};
use crate::{file_time, iso_string};

const DEFAULT_RECORD_MS: f64 = 15_000.0;
/// A request over the inspection bridge waits two minutes at most.
const MAX_WINDOW_MS: f64 = 110_000.0;
const ARM_MARGIN_MS: f64 = 500.0;
/// How much longer than the window the host may take to answer with a profile.
const PROFILE_MARGIN_MS: f64 = 15_000.0;
const PROFILE_FRAMES: usize = 15;
const LISTED_LONG_FRAMES: usize = 5;
/// A delay window ends up to ten seconds after what it holds.
const DELAY_WINDOW_MS: i64 = 10_000;

/// Why the process that holds the terminals did not answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct HostError(pub String);

/// The questions only a development build asks the process that holds the terminals:
/// `requestPtyHostDiagnostic` of the session manager.
#[async_trait]
pub trait HostDiagnostics: Send + Sync {
    /// `devLagReport`: its `EventLoopLagReport`, as it came.
    async fn lag_report(&self) -> Result<Value, HostError>;

    /// `devArmRoundTripProbe`
    async fn arm_round_trip_probe(&self, duration_ms: Number) -> Result<(), HostError>;

    /// `devReadRoundTripProbe`
    async fn read_round_trip_probe(&self) -> Result<HostRoundTripReading, HostError>;

    /// `devCpuProfile`: the text of a `.cpuprofile`, or an error once `timeout` is over.
    async fn cpu_profile(
        &self,
        duration_ms: Number,
        timeout: Duration,
    ) -> Result<String, HostError>;
}

/// The processor time each process of the app has used since it started, in seconds, by `type:name`:
/// `cumulativeCPUUsage` of `app.getAppMetrics()`. The name is the name of the service, or else the pid. One
/// whose time cannot be read is left out.
pub trait ProcessorTimes: Send + Sync {
    fn read(&self) -> IndexMap<String, f64>;
}

/// What the route is built from.
#[derive(Clone)]
pub struct ScrollLatencyParts {
    pub host: Arc<dyn HostDiagnostics>,
    pub processor_times: Arc<dyn ProcessorTimes>,
    pub clock: Arc<dyn Clock>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    /// See [`crate::lag::stall_profiler::stall_profile_directory`].
    pub profile_directory: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum DriveKind {
    Wheel,
    Keys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum WheelDirection {
    Up,
    Down,
    UpThenDown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Drive {
    kind: DriveKind,
    ticks: Number,
    interval_ms: Number,
    direction: WheelDirection,
    delta_y: Number,
    settle_ms: Number,
}

/// `numberOr(value, fallback, minimum, maximum)`
fn number_or(value: Option<&Value>, fallback: f64, minimum: f64, maximum: f64) -> f64 {
    let number = value.and_then(Value::as_f64);
    number.map_or(fallback, |number| number.clamp(minimum, maximum))
}

impl Drive {
    /// `None` without a drive. JavaScript takes a list for an object with nothing in it.
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value.filter(|value| value.is_object() || value.is_array())?;
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let number = |key: &str, fallback, minimum, maximum| {
            number_or(value.get(key), fallback, minimum, maximum)
        };
        let mut drive = Self {
            kind: match text("kind") {
                Some("keys") => DriveKind::Keys,
                _ => DriveKind::Wheel,
            },
            ticks: Number::ZERO,
            interval_ms: Number::new(number("intervalMs", 50.0, 5.0, 5000.0)),
            direction: match text("direction") {
                Some("up") => WheelDirection::Up,
                Some("down") => WheelDirection::Down,
                _ => WheelDirection::UpThenDown,
            },
            delta_y: Number::new(number("deltaY", 100.0, 1.0, 2000.0)),
            settle_ms: Number::new(number("settleMs", 1500.0, 0.0, 30_000.0)),
        };
        let tick_ms = drive.interval_ms.get() * drive.dispatches_per_tick();
        let ticks_that_fit = ((MAX_WINDOW_MS - drive.settle_ms.get()) / tick_ms).floor();
        let ticks = js::round(number("ticks", 20.0, 1.0, 500.0));
        drive.ticks = Number::new(ticks.min(ticks_that_fit));
        Some(drive)
    }

    /// A key is typed and taken back, and a wheel that comes back turns both ways.
    fn dispatches_per_tick(&self) -> f64 {
        match (self.kind, self.direction) {
            (DriveKind::Keys, _) | (_, WheelDirection::UpThenDown) => 2.0,
            _ => 1.0,
        }
    }

    fn dispatches(&self) -> f64 {
        self.ticks.get() * self.dispatches_per_tick()
    }

    /// Which way the wheel turns at one dispatch.
    fn wheel_sign(&self, dispatch: f64) -> f64 {
        match self.direction {
            WheelDirection::Up => -1.0,
            WheelDirection::UpThenDown if dispatch < self.ticks.get() => -1.0,
            _ => 1.0,
        }
    }
}

#[derive(Deserialize)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProcessUse {
    process: String,
    cpu_ms: Number,
    percent_of_core: Number,
}

#[derive(Serialize)]
#[serde(untagged)]
enum HostProfile {
    Taken {
        file: Option<String>,
        #[serde(flatten)]
        summary: BusyProfileSummary,
    },
    Failed {
        error: String,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScrollLatencyAnswer {
    window: Value,
    #[serde(flatten)]
    report: ScrollLatencyReport,
    cpu: Vec<ProcessUse>,
    host_error: Option<String>,
    host_stalls: Option<Value>,
    renderer_long_frames: Value,
    host_profile: Option<HostProfile>,
}

async fn evaluate(page: &PageDriver, expression: &str) -> Result<Value, Unexpected> {
    let value = page.evaluate(expression, EvaluateOptions::default()).await;
    value.map_err(Unexpected::from)
}

fn duration(milliseconds: f64) -> Duration {
    Duration::try_from_secs_f64(milliseconds / 1000.0).unwrap_or_default()
}

fn milliseconds(time: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a stretch of time is far below 2^53 ms"
    )]
    let milliseconds = time as f64;
    milliseconds
}

/// The records of one list that were made between the two times.
fn within_window(records: Option<&Value>, start_ms: i64, end_ms: i64) -> Vec<&Value> {
    let is_within = |record: &&Value| {
        let at = record.get("at").and_then(Value::as_str);
        let at = at.and_then(|at| js::parse_date(at, &TimeZone::UTC));
        at.is_some_and(|at| (start_ms..=end_ms).contains(&at))
    };
    let records = records.and_then(Value::as_array);
    records.into_iter().flatten().filter(is_within).collect()
}

/// `syncWorkDelta(before, after)`: what each label did between two reports.
fn sync_work_delta(before: Option<&Value>, after: &Value) -> Map<String, Value> {
    let labels = |report: &Value| {
        report
            .get("syncWorkByLabel")
            .and_then(Value::as_object)
            .cloned()
    };
    let before = before.and_then(labels).unwrap_or_default();
    let number = |stats: Option<&Value>, key: &str| {
        let number = stats
            .and_then(|stats| stats.get(key))
            .and_then(Value::as_f64);
        number.unwrap_or(0.0)
    };
    let delta = |(label, stats): (String, Value)| {
        let grown = |key: &str| number(Some(&stats), key) - number(before.get(&label), key);
        let count = grown("count");
        let total_ms = js::round(grown("totalMs"));
        (count > 0.0).then(|| {
            let delta = json!({ "count": Number::new(count), "totalMs": Number::new(total_ms) });
            (label.clone(), delta)
        })
    };
    labels(after)
        .unwrap_or_default()
        .into_iter()
        .filter_map(delta)
        .collect()
}

/// `cpuInWindow(before, after, windowMs)`: the process that used the most first.
fn cpu_in_window(
    before: &IndexMap<String, f64>,
    after: IndexMap<String, f64>,
    window_ms: f64,
) -> Vec<ProcessUse> {
    let used = |(process, seconds): (String, f64)| {
        let cpu_ms = js::round((seconds - before.get(&process)?) * 1000.0);
        Some(ProcessUse {
            process,
            cpu_ms: Number::new(cpu_ms),
            percent_of_core: Number::new(js::round(cpu_ms / window_ms * 1000.0) / 10.0),
        })
    };
    let mut rows: Vec<ProcessUse> = after.into_iter().filter_map(used).collect();
    rows.sort_by(|left, right| right.cpu_ms.get().total_cmp(&left.cpu_ms.get()));
    rows
}

fn long_frames(report: Option<&Value>, start_ms: i64, end_ms: i64) -> Value {
    let frames = report.and_then(|report| report.get("recentLongFrames"));
    let mut frames = within_window(frames, start_ms, end_ms);
    let duration = |frame: &Value| {
        frame
            .get("durationMs")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    };
    frames.sort_by(|left, right| duration(right).total_cmp(&duration(left)));
    json!({
        "count": frames.len(),
        "maxMs": frames.first().map_or(Number::ZERO, |frame| Number::new(duration(frame).max(0.0))),
        "heaviest": frames.iter().take(LISTED_LONG_FRAMES).collect::<Vec<_>>(),
    })
}

fn host_stalls(before: Option<&Value>, after: &Value, start_ms: i64, end_ms: i64) -> Value {
    let within = |list: &str, end_ms| within_window(after.get(list), start_ms, end_ms);
    json!({
        "spikes": within("recentSpikes", end_ms),
        "slowSyncWork": within("recentSlowSyncWork", end_ms),
        "delayWindows": within("recentDelayWindows", end_ms + DELAY_WINDOW_MS),
        "syncWorkInWindow": sync_work_delta(before, after),
    })
}

impl ScrollLatencyParts {
    /// `respondScrollLatency(body, window, sessionManager, profileDirectory, responder)`: `POST
    /// /scroll-latency`.
    pub async fn respond(&self, body: &Value, page: &PageDriver) -> Result<Reply, Unexpected> {
        let session_id = body.get("sessionId").and_then(Value::as_str);
        let session_id = session_id.filter(|session_id| !session_id.is_empty());
        let drive = Drive::parse(body.get("drive"));
        let by_key = body.get("input").and_then(Value::as_str) == Some("key")
            || drive
                .as_ref()
                .is_some_and(|drive| drive.kind == DriveKind::Keys);
        let input = if by_key {
            RoundTripInput::Key
        } else {
            RoundTripInput::Mouse
        };

        let mut middle = Point { x: 0.0, y: 0.0 };
        if let Some(drive) = &drive {
            let Some(session_id) = session_id else {
                let detail = "A drive needs `sessionId`, the terminal to drive.";
                return Ok(Reply::error(400, "missing-session", detail));
            };
            let quoted = js::stringify(&json!(session_id));
            let expression =
                format!("window.__kangenticScrollLatency?.terminalRect({quoted}) ?? null");
            let rect: Option<Rect> = serde_json::from_value(evaluate(page, &expression).await?)
                .map_err(Unexpected::from)?;
            let Some(rect) = rect else {
                let detail = format!("No visible terminal is mounted for session {session_id}.");
                return Ok(Reply::error(404, "terminal-not-mounted", &detail));
            };
            middle = Point {
                x: rect.x + rect.width / 2.0,
                y: rect.y + rect.height / 2.0,
            };
            if drive.kind == DriveKind::Keys {
                let expression =
                    format!("window.__kangenticScrollLatency?.focusTerminal({quoted}) ?? false");
                if evaluate(page, &expression).await? != Value::Bool(true) {
                    let detail = format!("Could not focus the terminal of session {session_id}.");
                    return Ok(Reply::error(404, "terminal-not-focusable", &detail));
                }
            }
        }

        let window_ms = match &drive {
            Some(drive) => drive.dispatches() * drive.interval_ms.get() + drive.settle_ms.get(),
            None => number_or(
                body.get("durationMs"),
                DEFAULT_RECORD_MS,
                500.0,
                MAX_WINDOW_MS,
            ),
        };
        let window_ms = window_ms.min(MAX_WINDOW_MS);
        let armed_ms = Number::new(window_ms + ARM_MARGIN_MS);
        let lag_before = self.host.lag_report().await.ok();
        (self.host.arm_round_trip_probe(armed_ms).await).map_err(Unexpected::from)?;
        evaluate(
            page,
            &format!("window.__kangenticScrollLatency?.arm({armed_ms}) ?? null"),
        )
        .await?;
        let profile = (body.get("profileHost") == Some(&Value::Bool(true))).then(|| {
            let host = Arc::clone(&self.host);
            tokio::spawn(async move {
                let timeout = duration(window_ms + PROFILE_MARGIN_MS);
                host.cpu_profile(Number::new(window_ms), timeout).await
            })
        });

        let cpu_before = self.processor_times.read();
        let started_at = self.clock.now_ms();
        if let Some(drive) = &drive {
            self.drive(drive, page, middle, started_at).await?;
        }
        self.wait_until(started_at, window_ms).await;
        sleep(duration(ARM_MARGIN_MS)).await;
        let ended_at = self.clock.now_ms();
        let cpu_after = self.processor_times.read();

        let reading = evaluate(page, "window.__kangenticScrollLatency?.read() ?? null").await?;
        if reading.is_null() {
            let detail = "The renderer probe is not installed (no devtools bootstrap).";
            return Ok(Reply::error(503, "probe-not-installed", detail));
        }
        let reading: WindowReading = serde_json::from_value(reading).map_err(Unexpected::from)?;
        let (host_reading, host_error) = match self.host.read_round_trip_probe().await {
            Ok(reading) => (Some(reading), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let lag_after = self.host.lag_report().await.ok();
        let window_lag = evaluate(
            page,
            "(() => { const report = window.__kangenticLagReport; return typeof report === 'function' ? report() : null; })()",
        );
        let window_lag = window_lag.await.ok();
        let host_profile = match profile {
            None => None,
            Some(profile) => {
                let profile = profile
                    .await
                    .unwrap_or_else(|error| Err(HostError(error.to_string())));
                Some(self.host_profile(profile).await)
            }
        };

        let lasted_ms = milliseconds(ended_at - started_at);
        let drive_answer = drive.as_ref().map(|drive| {
            let mut answer = json!(drive);
            answer["dispatchedTicks"] = json!(Number::new(drive.dispatches()));
            answer
        });
        Ok(Reply::ok(&ScrollLatencyAnswer {
            window: json!({
                "startedAt": iso_string(started_at),
                "endedAt": iso_string(ended_at),
                "durationMs": Number::new(lasted_ms),
                "drive": drive_answer,
            }),
            report: build_scroll_latency_report(&reading, host_reading.as_ref(), session_id, input),
            cpu: cpu_in_window(&cpu_before, cpu_after, lasted_ms),
            host_error,
            host_stalls: (lag_after.as_ref())
                .filter(|after| !after.is_null())
                .map(|after| host_stalls(lag_before.as_ref(), after, started_at, ended_at)),
            renderer_long_frames: long_frames(window_lag.as_ref(), started_at, ended_at),
            host_profile,
        }))
    }

    /// Sends each input when it is due, counted from the start, so a slow one does not move the rest.
    async fn drive(
        &self,
        drive: &Drive,
        page: &PageDriver,
        middle: Point,
        started_at: i64,
    ) -> Result<(), Unexpected> {
        let mut dispatch = 0.0;
        while dispatch < drive.dispatches() {
            self.wait_until(started_at, dispatch * drive.interval_ms.get())
                .await;
            match drive.kind {
                DriveKind::Keys if dispatch % 2.0 == 0.0 => page.type_text("x").await,
                DriveKind::Keys => page.press_chord("Backspace").await.map(|_| ()),
                DriveKind::Wheel => {
                    let delta_y = drive.wheel_sign(dispatch) * drive.delta_y.get();
                    page.turn_wheel(middle, 0.0, delta_y).await
                }
            }
            .map_err(Unexpected::from)?;
            dispatch += 1.0;
        }
        Ok(())
    }

    async fn wait_until(&self, started_at: i64, after_ms: f64) {
        let left_ms = after_ms - milliseconds(self.clock.now_ms() - started_at);
        if left_ms > 0.0 {
            sleep(duration(left_ms)).await;
        }
    }

    /// Keeps the profile of the host on disk and says what is in it.
    async fn host_profile(&self, text: Result<String, HostError>) -> HostProfile {
        let failed = |error: String| HostProfile::Failed { error };
        let text = match text {
            Ok(text) => text,
            Err(error) => return failed(error.to_string()),
        };
        let parts = self.clone();
        let written = tokio::task::spawn_blocking(move || {
            let name = format!(
                "pty-host-capture-{}.cpuprofile",
                file_time(parts.clock.now_ms())
            );
            let file = parts.platform.join(&[&parts.profile_directory, &name]);
            let written = (parts.files.create_directories(&parts.profile_directory))
                .and_then(|()| parts.files.write(&file, text.as_bytes()));
            let profile = serde_json::from_str::<CpuProfile>(&text);
            (
                written.ok().map(|()| file),
                profile.map(|profile| profile.summarize_busy(PROFILE_FRAMES)),
            )
        });
        match written.await {
            Ok((file, Ok(summary))) => HostProfile::Taken { file, summary },
            Ok((_, Err(error))) => failed(error.to_string()),
            Err(error) => failed(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests;
