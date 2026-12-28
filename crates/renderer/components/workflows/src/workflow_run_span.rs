//! How long a workflow has run, and when its clock stands still.

use jiff::tz::TimeZone;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::is_shown_paused_by_tasks;
use kangentic_shared_types::{WorkflowState, WorkflowSummary};

fn some_text(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

/// `Date.parse`
#[expect(clippy::cast_precision_loss, reason = "a time in milliseconds fits")]
fn parse_time(text: &str, zone: &TimeZone) -> f64 {
    js::parse_date(text, zone).map_or(f64::NAN, |time| time as f64)
}

/// When the last of its working tasks was paused. `None` while one works, or when a time is not known.
#[must_use]
pub fn shown_pause_at(summary: &WorkflowSummary) -> Option<&str> {
    if !is_shown_paused_by_tasks(summary) {
        return None;
    }
    let mut latest = None;
    for paused_task in &summary.paused_tasks {
        latest = latest.max(Some(some_text(paused_task.paused_at.as_ref())?));
    }
    latest
}

/// Milliseconds. `None` for a workflow that never started.
#[must_use]
pub fn run_span_ms(summary: &WorkflowSummary, now: f64, zone: &TimeZone) -> Option<f64> {
    let workflow = &summary.workflow;
    let started_at = parse_time(some_text(workflow.started_at.as_ref())?, zone);
    let stopped_at = workflow
        .finished_at
        .as_deref()
        .or(workflow.paused_at.as_deref());
    let stopped_at = stopped_at.or_else(|| shown_pause_at(summary));
    let end = stopped_at
        .filter(|text| !text.is_empty())
        .map_or(now, |text| parse_time(text, zone));
    let span = end - started_at;
    Some(if span < 0.0 { 0.0 } else { span })
}

#[must_use]
pub fn is_run_span_counting(summary: &WorkflowSummary) -> bool {
    summary.workflow.state == WorkflowState::Running && shown_pause_at(summary).is_none()
}

/// The time a row of the list is drawn with. A row whose clock stands still always has the same.
#[must_use]
pub fn row_clock(summary: &WorkflowSummary, now: f64) -> f64 {
    if is_run_span_counting(summary) {
        now
    } else {
        0.0
    }
}
