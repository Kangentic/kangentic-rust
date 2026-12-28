//! What a failure sends to the error reports. Every tag is a fixed word, never a user's text.

use std::collections::BTreeMap;
use std::time::Duration;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use super::models::ModelDownloadError;
use crate::client::{DictationError, LateFinalize, LateOutcome};
use crate::engines::FinalizeStep;
use crate::selection::EngineSelection;

/// One frame is 320 samples at 16 kHz.
const FRAME: Duration = Duration::from_millis(20);

/// The app's analytics.
pub trait ServiceReports: Send + Sync {
    /// Sends one report for each set of `tags` in a run: `createChokepointReporter('dictation')`.
    fn report(&self, report: FailureReport);
    fn is_network_failure(&self, error: &CaughtError) -> bool;
    /// An utterance was completed: `trackFeatureUsed('dictation')`.
    fn dictation_used(&self);
}

pub type Tags = BTreeMap<&'static str, &'static str>;

#[derive(Debug, Clone, PartialEq)]
pub struct FailureReport {
    pub error: CaughtError,
    pub tags: Tags,
    /// About this one press. They are no part of what makes a report a repeat.
    pub detail_tags: Tags,
}

/// What a report says about a session's engine.
#[derive(Debug, Clone, Copy)]
pub(super) struct EngineFacts {
    engine: &'static str,
    live_model_kind: &'static str,
    final_model_kind: &'static str,
    is_remote: bool,
}

impl From<&EngineSelection> for EngineFacts {
    fn from(selected: &EngineSelection) -> Self {
        let final_model = selected
            .models
            .iter()
            .find(|model| Some(model.id) == selected.final_model_id.as_deref());
        Self {
            engine: selected.id.as_str(),
            live_model_kind: selected
                .live_model_kind
                .map_or("none", |kind| kind.as_str()),
            final_model_kind: final_model.map_or("none", |model| model.engine_kind.as_str()),
            is_remote: selected.is_remote,
        }
    }
}

impl From<&DictationError> for CaughtError {
    fn from(error: &DictationError) -> Self {
        Self {
            name: Some(error.name().to_owned()),
            message: error.to_string(),
            ..Self::default()
        }
    }
}

/// A download reports by its cause, unless the network is at fault.
pub(super) fn report_download(reports: &dyn ServiceReports, failure: &ModelDownloadError) {
    let error = CaughtError::from(&failure.cause);
    if !reports.is_network_failure(&error) {
        reports.report(FailureReport {
            error,
            tags: Tags::from([("stage", "download")]),
            detail_tags: Tags::new(),
        });
    }
}

/// A worker that went away or was turned off is no defect, and a remote engine's own failure is the
/// user's server's. A request that took too long is a hang, so it reports.
pub(super) fn report_engine(reports: &dyn ServiceReports, error: &DictationError, is_remote: bool) {
    match error {
        DictationError::Unavailable(_)
        | DictationError::WorkerExited
        | DictationError::ShutDown
        | DictationError::TurnedOff => {}
        DictationError::Worker(_) if is_remote => {}
        DictationError::Worker(_) | DictationError::TimedOut => reports.report(FailureReport {
            error: error.into(),
            tags: Tags::from([("stage", "prepare")]),
            detail_tags: Tags::new(),
        }),
    }
}

/// Reports a finalize that took too long, once it is known how it ended.
pub(super) fn report_late_finalize(
    reports: &dyn ServiceReports,
    late: LateFinalize,
    facts: EngineFacts,
    frame_count: u64,
    committed_partial: bool,
) {
    if late.outcome == LateOutcome::TurnedOff || facts.is_remote {
        return;
    }
    let yes_or_no = |answer| if answer { "yes" } else { "no" };
    let mut detail_tags = Tags::from([
        (
            "finalize_step",
            late.step.map_or("not_started", FinalizeStep::as_str),
        ),
        ("engine", facts.engine),
        ("live_model_kind", facts.live_model_kind),
        ("final_model_kind", facts.final_model_kind),
        ("held_for", held_for_bucket(frame_count)),
        (
            "committed",
            if committed_partial { "partial" } else { "none" },
        ),
        ("worker_held", yes_or_no(late.worker_held)),
        ("worker_not_scheduled", yes_or_no(late.worker_not_scheduled)),
    ]);
    if let Some(late_by) = late.late_by {
        detail_tags.insert("late_by", late_by_bucket(late_by));
    }
    reports.report(FailureReport {
        error: (&DictationError::TimedOut).into(),
        tags: Tags::from([("stage", "finalize"), ("outcome", late.outcome.as_str())]),
        detail_tags,
    });
}

/// How long after the press gave up the answer came.
pub fn late_by_bucket(late_by: Duration) -> &'static str {
    match late_by.as_millis() {
        0..15_000 => "<15s",
        15_000..45_000 => "15-45s",
        _ => "45-90s",
    }
}

/// How long the key was held, from the frames of the session.
pub fn held_for_bucket(frame_count: u64) -> &'static str {
    match u128::from(frame_count) * FRAME.as_millis() {
        0..10_000 => "<10s",
        10_000..60_000 => "10-60s",
        60_000..300_000 => "1-5m",
        _ => "5m+",
    }
}
