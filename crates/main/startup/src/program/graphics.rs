//! Whether the app draws with the graphics card, and what it reports when the card ended the last run.

use std::time::Duration;

use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ReportDetails;
use kangentic_analytics::analytics::run_uptime::{PreviousRun, RunExit};
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::js::iso_time;
use kangentic_config::config::Values;
use kangentic_diagnostics::gpu_health::{
    EscalationReportContext, GpuEscalationRecord, GpuReportFacts, build_gpu_process_context,
    gpu_ended_previous_run, is_escalation_from_current_run, should_report_escalation,
    summarize_gpu_faults,
};
use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::{Value, json};

use super::Program;

/// How long a report waits for the facts of the card.
const GPU_INFO_TIMEOUT: Duration = Duration::from_millis(2_000);

/// How this run draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphicsMode {
    /// Without the graphics card.
    pub software: bool,
    /// The app decided so just now, because the card ended the last run.
    pub engaged_now: bool,
}

/// `resolveGraphicsMode()`
#[must_use]
pub fn resolve_graphics_mode(
    is_test: bool,
    settings: &Values,
    pending: impl FnOnce() -> Option<GpuEscalationRecord>,
    previous_run: Option<&PreviousRun>,
) -> GraphicsMode {
    let on = GraphicsMode::default();
    if is_test {
        return on;
    }
    if settings.get("graphicsAccelerationEnabled") == Some(&Value::Bool(false)) {
        return GraphicsMode {
            software: true,
            engaged_now: false,
        };
    }
    let Some(pending) = pending() else {
        return on;
    };
    let context = EscalationReportContext {
        previous_run_exit: previous_run.map(|run| run.exit.as_str()),
        last_known_alive_at: previous_run.and_then(|run| run.last_alive_at.as_deref()),
    };
    let killed_the_last_run = gpu_ended_previous_run(&pending, context);
    GraphicsMode {
        software: killed_the_last_run,
        engaged_now: killed_the_last_run,
    }
}

/// The run whose graphics card failed, as its report tells it.
struct EndedRun {
    /// None when nobody knows.
    exit: Option<String>,
    last_alive_at: Option<String>,
    killed_by_the_card: bool,
    /// The app has turned the card off for that.
    engaged_now: bool,
}

impl Program {
    /// The browser that draws the windows has ended, and the core goes on. When it was the graphics card again and again, the
    /// next window draws without it, and says so once.
    pub fn browser_ended(&self) {
        // A test always draws with the card, and its next start reports the record.
        if self.facts.is_test || self.graphics.get().software {
            return;
        }
        let Some(pending) = self.app.pending_gpu_escalation() else {
            return;
        };
        let now = iso_time(self.now());
        let context = EscalationReportContext {
            previous_run_exit: Some(RunExit::Abrupt.as_str()),
            last_known_alive_at: Some(&now),
        };
        if !gpu_ended_previous_run(&pending, context) {
            return;
        }
        tracing::warn!("[GPU-HEALTH] The next window starts without graphics acceleration.");
        self.save_settings([
            ("graphicsAccelerationEnabled", json!(false)),
            ("graphicsAccelerationOffBy", json!("app")),
        ]);
        self.graphics.set(GraphicsMode {
            software: true,
            engaged_now: true,
        });
        self.gpu_notice_waits.set(true);
        self.app.clear_gpu_escalation(&pending.last_at);
        let program = self.this();
        self.tasks.spawn(Box::pin(async move {
            let ended = EndedRun {
                exit: Some(RunExit::Abrupt.as_str().to_owned()),
                last_alive_at: Some(now),
                killed_by_the_card: true,
                engaged_now: true,
            };
            program.report_gpu_escalation(&pending, &ended).await;
        }));
    }

    /// Reports the record the last run left of its graphics card, and tells the user when the card ended that run.
    pub(super) async fn report_pending_gpu_escalation(&self, previous_run: &UmamiProps) {
        let app = &self.app;
        let Some(pending) = app.pending_gpu_escalation() else {
            return;
        };
        if is_escalation_from_current_run(&pending, &js::to_iso_string(self.facts.started_at)) {
            return;
        }
        let last_exit = previous_run.get("lastRunExit");
        let last_alive_at = app.previous_run_last_alive_at();
        let context = EscalationReportContext {
            previous_run_exit: match last_exit {
                Some(PropValue::Text(exit)) => Some(exit),
                _ => None,
            },
            last_known_alive_at: last_alive_at.as_deref(),
        };
        let killed_the_last_run = gpu_ended_previous_run(&pending, context);
        let engaged_now = self.graphics.get().engaged_now;
        if engaged_now {
            self.save_settings([
                ("graphicsAccelerationEnabled", json!(false)),
                ("graphicsAccelerationOffBy", json!("app")),
            ]);
        }
        if killed_the_last_run {
            self.gpu_notice_waits.set(true);
        }
        app.clear_gpu_escalation(&pending.last_at);
        let ended = EndedRun {
            exit: context.previous_run_exit.map(str::to_owned),
            last_alive_at: last_alive_at.clone(),
            killed_by_the_card: killed_the_last_run,
            engaged_now,
        };
        self.report_gpu_escalation(&pending, &ended).await;
    }

    async fn report_gpu_escalation(&self, pending: &GpuEscalationRecord, ended: &EndedRun) {
        let app = &self.app;
        let gpu_info = self
            .within(GPU_INFO_TIMEOUT, app.gpu_info())
            .await
            .flatten();
        let context = EscalationReportContext {
            previous_run_exit: ended.exit.as_deref(),
            last_known_alive_at: ended.last_alive_at.as_deref(),
        };
        if !should_report_escalation(pending, context) {
            return;
        }
        let last_fault = summarize_gpu_faults(pending).last_fault_death;
        let (reason, exit_code) = last_fault.map_or_else(
            || (pending.reason.clone(), pending.exit_code),
            |death| (death.reason, death.exit_code),
        );
        let exit_code = exit_code.map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        let has_exited = pending.count > 0.0;
        let message = if has_exited {
            format!("GPU process exited repeatedly (reason {reason}, exit code {exit_code})")
        } else {
            "GPU left hardware acceleration with no GPU process exit reported".to_owned()
        };
        let facts = GpuReportFacts {
            feature_status_on_report: app.gpu_feature_status(),
            previous_run_exit: json!(ended.exit.as_deref().unwrap_or("unknown")),
            gpu_info_on_report: gpu_info.unwrap_or_default(),
            killed_the_last_run: ended.killed_by_the_card,
            software_rendering_engaged: ended.engaged_now,
        };
        let facts = match build_gpu_process_context(pending, &facts) {
            Value::Object(facts) => facts.into_iter().collect(),
            _ => IndexMap::new(),
        };
        let fingerprint = if has_exited {
            vec!["gpu-process", "exited-repeatedly", &reason]
        } else {
            vec!["gpu-process", "no-exit-reported"]
        };
        let fingerprint = fingerprint.into_iter().map(str::to_owned).collect();
        let details = ReportDetails {
            tags: IndexMap::from([
                ("source".to_owned(), "gpu_process".to_owned()),
                ("reason".to_owned(), reason),
                ("exitCode".to_owned(), exit_code),
                ("crashCount".to_owned(), pending.count.to_string()),
            ]),
            contexts: IndexMap::from([("gpu_process".to_owned(), facts)]),
            fingerprint: Some(fingerprint),
            ..ReportDetails::default()
        };
        self.reports
            .report_handled_error(&Caught::named("Error", &message), details);
    }
}
