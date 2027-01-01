//! Whether the developer tools are cheap enough to leave on during real work.
//!
//! Three rules: none of them holds the loop for a frame, together they take at most 0.1% of its time, and the
//! stall profiler only saves after a real stall.

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_diagnostics::lag::event_loop_lag::{
    DelayWindow, EventLoopLagReport, SPIKE_THRESHOLD_MS,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use super::stall_profiler::{SAVE_NOTE, StallProfileSummary};

const DIAGNOSTIC_LABEL_PREFIX: &str = "diag:";
/// The first profile walks the whole heap of V8, once. It is reported apart.
const COLD_START_LABEL: &str = "diag:stall-profiler:start";
/// How far before a marked window its stall can be.
const MARKED_WINDOW_REACH_MS: i64 = 15_000;

/// What the developer tools may cost.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsBudget {
    pub max_hold_ms: Number,
    pub max_share_percent: Number,
    /// The share is not judged before this, because a start is all bursts.
    pub share_after_ms: Number,
    pub spike_ms: Number,
}

pub const DIAGNOSTICS_BUDGET: DiagnosticsBudget = DiagnosticsBudget {
    max_hold_ms: Number::new(16.0),
    max_share_percent: Number::new(0.1),
    share_after_ms: Number::new(600_000.0),
    spike_ms: Number::new(SPIKE_THRESHOLD_MS),
};

/// The part of the monitor's report that is judged.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgedReport {
    pub monitoring_for_ms: Option<Number>,
    pub sync_work_by_label: IndexMap<String, LabelCost>,
    pub recent_delay_windows: Vec<DelayWindow>,
}

/// Everything one label has timed.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelCost {
    pub count: u64,
    pub total_ms: Number,
    pub max_ms: Number,
    /// How many took at least so many milliseconds.
    pub at_least_ms: IndexMap<String, u64>,
}

impl From<&EventLoopLagReport> for JudgedReport {
    fn from(report: &EventLoopLagReport) -> Self {
        // The monitor shows its counts in JSON alone.
        let report = serde_json::to_value(report).and_then(serde_json::from_value);
        report.unwrap_or_default()
    }
}

/// What one developer tool cost.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticCost {
    pub name: String,
    pub count: u64,
    pub total_ms: Number,
    pub max_ms: Number,
    pub share_percent: Number,
    pub holds_over_budget: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagnosticsRule {
    Hold,
    Share,
    MarkedWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagnosticsViolation {
    pub rule: DiagnosticsRule,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColdStart {
    pub count: u64,
    pub max_ms: Number,
}

/// The delay windows the stall profiler marked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkedWindows {
    pub count: usize,
    pub over_spike_line: usize,
    /// Older than every stall that is still kept, so nobody can say.
    pub unchecked: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsVerdict {
    pub budget: DiagnosticsBudget,
    pub pass: bool,
    pub violations: Vec<DiagnosticsViolation>,
    /// The most expensive first.
    pub by_diagnostic: Vec<DiagnosticCost>,
    pub total_ms: Number,
    pub share_percent: Number,
    pub share_judged: bool,
    pub cold_start: ColdStart,
    pub marked_windows: MarkedWindows,
}

/// `evaluateDiagnosticsBudget(report, stallSummaries)`. The stalls come oldest first.
#[must_use]
pub fn evaluate_diagnostics_budget(
    report: &JudgedReport,
    stalls: &[StallProfileSummary],
) -> DiagnosticsVerdict {
    let budget = DIAGNOSTICS_BUDGET;
    let mut violations = Vec::new();
    let uptime_ms = report.monitoring_for_ms.unwrap_or_default().get();
    let share_of = |total_ms: Number| {
        let percent = total_ms.get() / uptime_ms * 100.0;
        Number::new(match uptime_ms > 0.0 {
            true => js::round(percent * 1000.0) / 1000.0,
            false => 0.0,
        })
    };

    let mut costs = IndexMap::<&str, DiagnosticCost>::new();
    let mut cold_start = ColdStart::default();
    for (label, stats) in &report.sync_work_by_label {
        let Some(diagnostic) = label.strip_prefix(DIAGNOSTIC_LABEL_PREFIX) else {
            continue;
        };
        if label == COLD_START_LABEL {
            cold_start = ColdStart {
                count: stats.count,
                max_ms: stats.max_ms,
            };
            continue;
        }
        let name = diagnostic.split(':').next().unwrap_or_default();
        let holds =
            (stats.at_least_ms.get(&budget.max_hold_ms.to_string())).map_or(0, |holds| *holds);
        let cost = costs.entry(name).or_insert_with(|| DiagnosticCost {
            name: name.to_owned(),
            count: 0,
            total_ms: Number::ZERO,
            max_ms: Number::ZERO,
            share_percent: Number::ZERO,
            holds_over_budget: 0,
        });
        cost.count += stats.count;
        cost.total_ms += stats.total_ms;
        cost.max_ms = Number::new(cost.max_ms.get().max(stats.max_ms.get()));
        cost.holds_over_budget += holds;
        if holds > 0 {
            violations.push(DiagnosticsViolation {
                rule: DiagnosticsRule::Hold,
                detail: format!(
                    "{label} held main {} ms or more {holds} time(s), worst {} ms",
                    budget.max_hold_ms, stats.max_ms
                ),
            });
        }
    }

    let mut by_diagnostic: Vec<DiagnosticCost> = costs.into_values().collect();
    for cost in &mut by_diagnostic {
        cost.share_percent = share_of(cost.total_ms);
    }
    by_diagnostic.sort_by(|left, right| right.total_ms.get().total_cmp(&left.total_ms.get()));
    let total_ms: Number = by_diagnostic.iter().map(|cost| cost.total_ms).sum();
    let share_percent = share_of(total_ms);
    let share_judged = uptime_ms >= budget.share_after_ms.get();
    if share_judged && share_percent > budget.max_share_percent {
        violations.push(DiagnosticsViolation {
            rule: DiagnosticsRule::Share,
            detail: format!(
                "diagnostics used {share_percent}% of main's time ({total_ms} ms), over the {}% budget",
                budget.max_share_percent
            ),
        });
    }
    let marked_windows = judge_marked_windows(report, stalls, &mut violations);
    DiagnosticsVerdict {
        budget,
        pass: violations.is_empty(),
        violations,
        by_diagnostic,
        total_ms,
        share_percent,
        share_judged,
        cold_start,
        marked_windows,
    }
}

/// Each window a save left behind has to have a stall before it.
fn judge_marked_windows(
    report: &JudgedReport,
    stalls: &[StallProfileSummary],
    violations: &mut Vec<DiagnosticsViolation>,
) -> MarkedWindows {
    let spike_ms = DIAGNOSTICS_BUDGET.spike_ms;
    let time_of = |text: &str| js::parse_date(text, &TimeZone::UTC);
    let mut marked = MarkedWindows::default();
    for window in &report.recent_delay_windows {
        if window.note.as_deref() != Some(SAVE_NOTE) {
            continue;
        }
        marked.count += 1;
        if window.max_ms < spike_ms {
            continue;
        }
        marked.over_spike_line += 1;
        let ended_at = time_of(&window.at);
        let is_unchecked = stalls.first().is_none_or(|oldest| {
            let detected_at = time_of(&oldest.detected_at);
            matches!((ended_at, detected_at), (Some(ended), Some(detected)) if ended < detected)
        });
        if is_unchecked {
            marked.unchecked += 1;
            continue;
        }
        let has_stall = stalls.iter().any(|stall| {
            let since = ended_at.zip(time_of(&stall.detected_at));
            let since = since.map(|(ended, detected)| ended - detected);
            since.is_some_and(|since| (0..=MARKED_WINDOW_REACH_MS).contains(&since))
                && stall.max_delay_ms >= spike_ms
        });
        if !has_stall {
            violations.push(DiagnosticsViolation {
                rule: DiagnosticsRule::MarkedWindow,
                detail: format!(
                    "the {SAVE_NOTE} window ending {} held a {} ms delay with no stall of {spike_ms} ms or \
                     more detected before it",
                    window.at, window.max_ms
                ),
            });
        }
    }
    marked
}
