//! What held the app up, now and in earlier launches.

use std::time::{Duration, Instant};

use kangentic_diagnostics::lag::event_loop_lag::EventLoopLagReport;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::ask::{Answer, Ask, RequestBody};
use super::inspector::Inspector;
use crate::lag::budget::{DiagnosticsVerdict, JudgedReport, evaluate_diagnostics_budget};
use crate::lag::reader::ReadLaunch;
use crate::lag::stall_profiler::StallProfileSummary;
use crate::loose::number_of;
use crate::reply::{Reply, Unexpected};
use crate::{blocking, iso_string};

/// The longest `/block-main` holds the app.
const MAX_BLOCK_MAIN_MS: f64 = 5_000.0;
const DEFAULT_BLOCK_MAIN_MS: f64 = 150.0;
const DEFAULT_PROFILE_MS: f64 = 10_000.0;
/// What the engine of the workflows may take at a time.
const WORKFLOW_ENGINE_BUDGET_MS: u32 = 2;

const READ_RENDERER_REPORT: &str = "(() => {
          const report = window.__kangenticLagReport;
          return typeof report === 'function' ? report() : null;
        })()";

#[derive(Serialize)]
struct StallReport {
    running: bool,
    profiles: Vec<StallProfileSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LagAnswer {
    ts: String,
    diagnostics: DiagnosticsVerdict,
    launches: Value,
    main: EventLoopLagReport,
    pty_host: Value,
    worker: Value,
    workflow_engine: Value,
    stall_profiler: StallReport,
    renderer: Value,
}

fn unavailable(reason: &str) -> Value {
    json!({ "unavailable": reason })
}

fn failed(error: impl std::fmt::Display) -> Value {
    json!({ "error": error.to_string() })
}

impl Inspector {
    /// `GET /event-loop-lag`
    pub(super) async fn event_loop_lag(&self) -> Answer {
        let main = self.parts.monitor.report();
        let window = self.app.main_window();
        let renderer = match window.filter(|window| window.page.is_attached()) {
            None => unavailable("cdp-not-attached"),
            Some(window) => {
                let read = window
                    .page
                    .evaluate(READ_RENDERER_REPORT, Default::default());
                match read.await {
                    Ok(Value::Null) => unavailable("recorder-not-installed"),
                    Ok(report) => report,
                    Err(error) => failed(error),
                }
            }
        };
        let stall_profiler = StallReport {
            running: self.parts.stall_profiler.is_running(),
            profiles: self.parts.stall_profiler.summaries(),
        };
        let diagnostics =
            evaluate_diagnostics_budget(&JudgedReport::from(&main), &stall_profiler.profiles);
        let launches = match self.parts.journal.location() {
            None => unavailable("journal-not-started"),
            Some((journals, launch_id)) => {
                match blocking(move || journals.list(Some(&launch_id))).await {
                    Ok(launches) => json!(launches),
                    Err(error) => failed(error),
                }
            }
        };
        let worker = match self.app.retrieval_sync_work().await {
            None => unavailable("not-running"),
            Some(Ok(work)) => json!({ "syncWorkByLabel": work }),
            Some(Err(error)) => failed(error),
        };
        let workflow_engine = match self.app.workflow_engine_stats() {
            None => unavailable("not-registered"),
            Some(stats) => {
                let mut answer = json!({ "budgetMs": WORKFLOW_ENGINE_BUDGET_MS });
                for (name, value) in stats {
                    answer[name] = value;
                }
                answer
            }
        };
        let pty_host = match self.app.sessions() {
            None => unavailable("no-session-manager"),
            Some(sessions) => sessions.lag_report().await.unwrap_or_else(failed),
        };
        Ok(Reply::ok(&LagAnswer {
            ts: self.now(),
            diagnostics,
            launches,
            main,
            pty_host,
            worker,
            workflow_engine,
            stall_profiler,
            renderer,
        }))
    }

    /// `GET /event-loop-lag?launch=`: `previous`, `current` or an id.
    pub(super) async fn lag_journal(&self, launch: String, ask: &Ask) -> Answer {
        let Some((journals, current)) = self.parts.journal.location() else {
            let detail = "The lag journal has not started yet.";
            return Err(Reply::error(503, "journal-not-started", detail));
        };
        let limit = ask.parameter("limit");
        let limit = limit.map(|limit| number_of(&limit));
        let limit = limit.filter(|limit| limit.is_finite() && *limit > 0.0 && limit.fract() == 0.0);
        let options = ReadLaunch {
            since: ask.parameter("since"),
            until: ask.parameter("until"),
            max_records: limit.map(|limit| limit as usize),
        };
        let read = move || -> std::io::Result<Reply> {
            if let Some(id) = journals.resolve(&launch, Some(&current))? {
                return Ok(Reply::ok(&journals.read(&id, &options)?));
            }
            let known = journals.list(Some(&current))?;
            let mut ids: Vec<&str> = known.iter().map(|launch| launch.id.as_str()).collect();
            if ids.is_empty() {
                ids.push("(none)");
            }
            let detail = format!(
                "No journal for launch \"{launch}\". Use \"previous\", \"current\", or one of: {}.",
                ids.join(", ")
            );
            Ok(Reply::error(404, "launch-not-found", &detail))
        };
        Ok(blocking(read).await.map_err(Unexpected::from)?)
    }

    /// `GET /memory-census`
    pub(super) async fn memory_census(&self) -> Answer {
        let reading = match &self.parts.census {
            None => None,
            Some(census) => census.measure().await.map_err(Unexpected::from)?,
        };
        let Some(reading) = reading else {
            let detail = "No census could start: not Windows, no pty host yet, or a census is already running.";
            return Err(Reply::error(503, "census-unavailable", detail));
        };
        Ok(Reply::ok(&json!({
            "ts": self.now(),
            "tags": reading.tags,
            "detailLines": reading.detail_lines,
        })))
    }

    /// `POST /cpu-profile` with `{ durationMs }`
    pub(super) async fn cpu_profile(&self, body: RequestBody) -> Answer {
        let duration_ms = number(body, "durationMs")
            .await
            .unwrap_or(DEFAULT_PROFILE_MS);
        let capture = self.parts.stall_profiler.capture(duration_ms).await;
        Ok(Reply::ok(&capture.map_err(Unexpected::from)?))
    }

    /// `POST /block-main` with `{ ms }`: freezes the app, so that a stall can be made on demand.
    pub(super) async fn block_main(&self, body: RequestBody) -> Answer {
        let requested_ms = number(body, "ms")
            .await
            .map_or(DEFAULT_BLOCK_MAIN_MS, js::round);
        let requested_ms = requested_ms.clamp(1.0, MAX_BLOCK_MAIN_MS);
        let wanted = Duration::from_secs_f64(requested_ms / 1000.0);
        let (tell, told) = oneshot::channel();
        self.app.run_on_main(Box::new(move || {
            let started_at = Instant::now();
            while started_at.elapsed() < wanted {
                std::hint::spin_loop();
            }
            // Nobody listens any more when the server has closed.
            let _ = tell.send(js::round(started_at.elapsed().as_secs_f64() * 1000.0));
        }));
        let blocked_ms = told.await.map_err(Unexpected::from)?;
        Ok(Reply::ok(&json!({
            "requestedMs": Number::new(requested_ms),
            "blockedMs": Number::new(blocked_ms),
        })))
    }

    /// `new Date().toISOString()`
    pub(super) fn now(&self) -> String {
        iso_string(self.parts.clock.now_ms())
    }
}

/// A number of the body. These two routes go on when the body does not read.
async fn number(body: RequestBody, name: &str) -> Option<f64> {
    body.read().await?.get(name)?.as_f64()
}
