//! Whether a pull request can merge, from what GitHub says of it.

use std::collections::HashSet;

use kangentic_boards_github_issues::{GhPrListItem, GhStatusCheck};
use kangentic_shared_types::PRMergeReadiness;

/// `ViewerBypass`: whether the user may merge past the rules of a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ViewerBypass {
    pub can_bypass: bool,
    /// The checks the rules ask for. `None` when that is not known.
    pub required_contexts: Option<Vec<String>>,
}

impl ViewerBypass {
    /// `CANNOT_BYPASS`
    pub const NO: Self = Self {
        can_bypass: false,
        required_contexts: None,
    };
}

/// `FAILED_CHECK_RUN_CONCLUSIONS`
pub(super) fn is_failed_conclusion(conclusion: &str) -> bool {
    matches!(
        conclusion,
        "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE"
    )
}

/// `FAILED_STATUS_STATES`
pub(super) fn is_failed_state(state: &str) -> bool {
    matches!(state, "ERROR" | "FAILURE")
}

/// `PASSING_CHECK_RUN_CONCLUSIONS`
fn is_passing_conclusion(conclusion: &str) -> bool {
    matches!(conclusion, "SUCCESS" | "NEUTRAL" | "SKIPPED")
}

/// `RollupVerdict`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RollupVerdict {
    Failed,
    Running,
    Queued,
    Passing,
    Inconclusive,
}

fn checks_of(item: &GhPrListItem) -> &[GhStatusCheck] {
    item.status_check_rollup.as_deref().unwrap_or_default()
}

/// `classifyRollup`: all the checks as one word.
fn classify_rollup(item: &GhPrListItem) -> RollupVerdict {
    let checks = checks_of(item);
    if checks.is_empty() {
        return RollupVerdict::Inconclusive;
    }
    let (mut is_running, mut is_waiting, mut all_pass) = (false, false, true);
    for check in checks {
        match check {
            GhStatusCheck::CheckRun {
                status, conclusion, ..
            } => match (status.as_str(), conclusion.as_deref()) {
                ("COMPLETED", Some(conclusion)) if is_failed_conclusion(conclusion) => {
                    return RollupVerdict::Failed;
                }
                ("COMPLETED", conclusion) => {
                    all_pass &= conclusion.is_some_and(is_passing_conclusion)
                }
                ("IN_PROGRESS", _) => is_running = true,
                ("QUEUED" | "PENDING" | "WAITING" | "REQUESTED", _) => is_waiting = true,
                _ => all_pass = false,
            },
            GhStatusCheck::StatusContext { state, .. } => match state.as_str() {
                state if is_failed_state(state) => return RollupVerdict::Failed,
                "PENDING" | "EXPECTED" => is_waiting = true,
                "SUCCESS" => {}
                _ => all_pass = false,
            },
            GhStatusCheck::Other => all_pass = false,
        }
    }
    if is_running {
        RollupVerdict::Running
    } else if is_waiting {
        RollupVerdict::Queued
    } else if all_pass {
        RollupVerdict::Passing
    } else {
        RollupVerdict::Inconclusive
    }
}

/// `isBypassClearableMergeState`
fn is_bypass_clearable(item: &GhPrListItem) -> bool {
    matches!(
        item.merge_state_status.as_deref(),
        Some("BLOCKED" | "BEHIND")
    )
}

/// `mapMergeStateStatus`
fn map_merge_state_status(status: Option<&str>) -> Option<PRMergeReadiness> {
    match status? {
        "CLEAN" | "HAS_HOOKS" | "UNSTABLE" => Some(PRMergeReadiness::Ready),
        "BEHIND" | "DRAFT" => Some(PRMergeReadiness::Blocked),
        "DIRTY" => Some(PRMergeReadiness::Conflicting),
        "UNKNOWN" => Some(PRMergeReadiness::Unknown),
        _ => None,
    }
}

/// `mapMergeable`
fn map_mergeable(mergeable: Option<&str>) -> PRMergeReadiness {
    if mergeable == Some("CONFLICTING") {
        PRMergeReadiness::Conflicting
    } else {
        PRMergeReadiness::Unknown
    }
}

fn needs_review(item: &GhPrListItem) -> bool {
    item.review_decision.as_deref() == Some("REVIEW_REQUIRED")
}

/// `isBlockedOnlyByProtection`: only the review the branch asks for is missing.
fn is_blocked_only_by_protection(item: &GhPrListItem) -> bool {
    let state = || map_merge_state_status(item.merge_state_status.as_deref());
    needs_review(item)
        && (is_bypass_clearable(item) || state() == Some(PRMergeReadiness::Ready))
        && classify_rollup(item) == RollupVerdict::Passing
}

/// `requiredChecksReported`: each check the rules ask for has passed.
fn required_checks_passed(item: &GhPrListItem, required_contexts: Option<&[String]>) -> bool {
    let Some(required) = required_contexts else {
        return true;
    };
    let passing: HashSet<&str> = checks_of(item)
        .iter()
        .filter_map(|check| match check {
            GhStatusCheck::CheckRun {
                name,
                status,
                conclusion: Some(conclusion),
                ..
            } if status == "COMPLETED" && is_passing_conclusion(conclusion) => Some(name.as_str()),
            GhStatusCheck::StatusContext { context, state, .. } if state == "SUCCESS" => {
                Some(context.as_str())
            }
            _ => None,
        })
        .collect();
    required
        .iter()
        .all(|context| passing.contains(context.as_str()))
}

/// `requiredContextMissing`: a check the rules ask for has not even started.
fn required_context_missing(item: &GhPrListItem, required_contexts: Option<&[String]>) -> bool {
    let present: HashSet<&str> = checks_of(item)
        .iter()
        .filter_map(|check| match check {
            GhStatusCheck::CheckRun { name, .. } => Some(name.as_str()),
            GhStatusCheck::StatusContext { context, .. } => Some(context.as_str()),
            GhStatusCheck::Other => None,
        })
        .collect();
    required_contexts
        .unwrap_or_default()
        .iter()
        .any(|context| !present.contains(context.as_str()))
}

/// `bypassClearsTheBlock`
fn after_bypass(item: &GhPrListItem, bypass: Option<&ViewerBypass>) -> PRMergeReadiness {
    let clears = bypass.is_some_and(|bypass| {
        bypass.can_bypass
            && is_blocked_only_by_protection(item)
            && required_checks_passed(item, bypass.required_contexts.as_deref())
    });
    if clears {
        PRMergeReadiness::Ready
    } else {
        PRMergeReadiness::Blocked
    }
}

/// `mapMergeReadiness`. `None` when GitHub said nothing of it.
pub(super) fn merge_readiness(
    item: &GhPrListItem,
    bypass: Option<&ViewerBypass>,
    required_contexts: Option<&[String]>,
) -> Option<PRMergeReadiness> {
    if item.merge_state_status.is_none() && item.mergeable.is_none() {
        return None;
    }
    if is_bypass_clearable(item) {
        return Some(match classify_rollup(item) {
            RollupVerdict::Failed => PRMergeReadiness::Failing,
            RollupVerdict::Running => PRMergeReadiness::Running,
            RollupVerdict::Queued => PRMergeReadiness::Queued,
            _ if required_context_missing(item, required_contexts) => PRMergeReadiness::Queued,
            _ => after_bypass(item, bypass),
        });
    }
    let state = item.merge_state_status.as_deref();
    if state == Some("UNSTABLE") && classify_rollup(item) == RollupVerdict::Failed {
        return Some(PRMergeReadiness::Failing);
    }
    let verdict =
        map_merge_state_status(state).unwrap_or_else(|| map_mergeable(item.mergeable.as_deref()));
    if verdict == PRMergeReadiness::Ready && needs_review(item) {
        return Some(after_bypass(item, bypass));
    }
    Some(verdict)
}

fn is_open(item: &GhPrListItem) -> bool {
    item.state == "OPEN" && !item.is_draft
}

/// `needsBypassProbe`, for a caller that counts a bypass as ready.
pub(super) fn needs_bypass_probe(item: &GhPrListItem) -> bool {
    is_open(item) && is_blocked_only_by_protection(item)
}

/// `needsRequiredChecks`
pub(super) fn needs_required_checks(item: &GhPrListItem) -> bool {
    is_open(item)
        && !item.base_ref_name.is_empty()
        && is_bypass_clearable(item)
        && matches!(
            classify_rollup(item),
            RollupVerdict::Passing | RollupVerdict::Inconclusive
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A service that sets a state on the commit counts as the check the rules ask for.
    #[test]
    fn a_required_state_of_a_commit_that_succeeded_lets_the_bypass_clear() {
        let status = |context: &str, state: &str| GhStatusCheck::StatusContext {
            context: context.to_owned(),
            state: state.to_owned(),
            target_url: None,
            started_at: None,
        };
        let item = GhPrListItem {
            state: "OPEN".to_owned(),
            merge_state_status: Some("BLOCKED".to_owned()),
            review_decision: Some("REVIEW_REQUIRED".to_owned()),
            status_check_rollup: Some(vec![status("ci/build", "SUCCESS")]),
            ..GhPrListItem::default()
        };
        let bypass = |required: &str| ViewerBypass {
            can_bypass: true,
            required_contexts: Some(vec![required.to_owned()]),
        };
        let judged = merge_readiness(&item, Some(&bypass("ci/build")), None);
        assert_eq!(judged, Some(PRMergeReadiness::Ready));
        let judged = merge_readiness(&item, Some(&bypass("ci/other")), None);
        assert_eq!(judged, Some(PRMergeReadiness::Blocked));
    }
}
