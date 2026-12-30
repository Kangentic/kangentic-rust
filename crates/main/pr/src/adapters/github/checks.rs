//! The checks of a pull request, one row each.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_boards_github_issues::GhStatusCheck;
use kangentic_shared_types::{PRCheck, PRCheckStatus};
use url::{Position, Url};

use super::readiness::{is_failed_conclusion, is_failed_state};
use crate::shared::ci_log_tail::strip_log_timestamp;

static ACTIONS_JOB: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"\/actions\/runs\/\d+\/job\/(\d+)(?:[/?#]|$)", ""));

/// `actionsJobId(detailsUrl)`: the job of GitHub Actions a check's page is about.
#[must_use]
pub fn actions_job_id(details_url: &str) -> Option<&str> {
    ACTIONS_JOB.group(details_url, 1)
}

/// `stripActionsLogPrefix(line)`: a line of a job's log without its job, its step and its time.
#[must_use]
pub fn strip_actions_log_prefix(line: &str) -> String {
    let after_step = line.splitn(3, '\t').nth(2);
    strip_log_timestamp(after_step.unwrap_or(line))
}

/// `detailsHost`: `new URL(detailsUrl).host`, or nothing.
fn details_host(details_url: Option<&str>) -> String {
    details_url
        .and_then(|url| Url::parse(url).ok())
        .map(|url| url[Position::BeforeHost..Position::AfterPort].to_owned())
        .unwrap_or_default()
}

/// What makes two checks the same one, run again. `None` for a kind that is not shown.
fn identity_of(check: &GhStatusCheck) -> Option<[String; 4]> {
    match check {
        GhStatusCheck::CheckRun {
            name,
            details_url,
            workflow_name,
            ..
        } => Some([
            "run".to_owned(),
            details_host(details_url.as_deref()),
            workflow_name.clone().unwrap_or_default(),
            name.clone(),
        ]),
        GhStatusCheck::StatusContext { context, .. } => Some([
            "status".to_owned(),
            context.clone(),
            String::new(),
            String::new(),
        ]),
        GhStatusCheck::Other => None,
    }
}

fn started_at(check: &GhStatusCheck) -> &str {
    match check {
        GhStatusCheck::CheckRun { started_at, .. }
        | GhStatusCheck::StatusContext { started_at, .. } => {
            started_at.as_deref().unwrap_or_default()
        }
        GhStatusCheck::Other => "",
    }
}

/// `checkRunStatus`
fn check_run_status(status: &str, conclusion: Option<&str>) -> PRCheckStatus {
    match (status, conclusion) {
        ("COMPLETED", Some(conclusion)) if is_failed_conclusion(conclusion) => {
            PRCheckStatus::Failed
        }
        ("COMPLETED", Some("SKIPPED" | "STALE")) => PRCheckStatus::Skipped,
        ("COMPLETED", Some(_)) => PRCheckStatus::Passed,
        _ => PRCheckStatus::Pending,
    }
}

/// `statusContextStatus`
fn status_context_status(state: &str) -> PRCheckStatus {
    if is_failed_state(state) {
        PRCheckStatus::Failed
    } else if state == "SUCCESS" {
        PRCheckStatus::Passed
    } else {
        PRCheckStatus::Pending
    }
}

fn shown(check: &GhStatusCheck) -> Option<PRCheck> {
    match check {
        GhStatusCheck::CheckRun {
            name,
            status,
            conclusion,
            details_url,
            workflow_name,
            ..
        } => {
            let url = details_url.clone().unwrap_or_default();
            let job_id = actions_job_id(&url).map(str::to_owned);
            let workflow = workflow_name.clone().unwrap_or_default();
            Some(PRCheck {
                has_log: job_id.is_some(),
                id: job_id.unwrap_or_else(|| format!("{workflow}/{name}")),
                name: name.clone(),
                group: Some(workflow).filter(|workflow| !workflow.is_empty()),
                url,
                status: check_run_status(status, conclusion.as_deref()).into(),
            })
        }
        GhStatusCheck::StatusContext {
            context,
            state,
            target_url,
            ..
        } => Some(PRCheck {
            id: format!("status/{context}"),
            name: context.clone(),
            group: None,
            url: target_url.clone().unwrap_or_default(),
            status: status_context_status(state).into(),
            has_log: false,
        }),
        GhStatusCheck::Other => None,
    }
}

/// `normalizeRollupChecks(rollup)`: of a check that ran again, only the newest run.
#[must_use]
pub fn normalize_rollup_checks(rollup: &[GhStatusCheck]) -> Vec<PRCheck> {
    let mut latest: IndexMap<[String; 4], &GhStatusCheck> = IndexMap::new();
    for check in rollup {
        let Some(identity) = identity_of(check) else {
            continue;
        };
        latest
            .entry(identity)
            .and_modify(|seen| {
                if started_at(check) > started_at(seen) {
                    *seen = check;
                }
            })
            .or_insert(check);
    }
    latest.into_values().filter_map(shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_job_and_its_lines_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "actions-job-id") {
            case.assert_returns(&actions_job_id(&case.argument::<String>(0)));
        }
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "strip-actions-log-prefix")
        {
            case.assert_returns(&strip_actions_log_prefix(&case.argument::<String>(0)));
        }
    }

    /// Only a failed check reaches the message to the agent, so each way a run can end has its row.
    #[test]
    fn a_check_run_is_listed_by_how_it_ended() {
        let run = |status: &str, conclusion: Option<&str>| GhStatusCheck::CheckRun {
            name: format!("{status} {conclusion:?}"),
            status: status.to_owned(),
            conclusion: conclusion.map(str::to_owned),
            details_url: None,
            workflow_name: None,
            started_at: None,
        };
        let cases = [
            ("COMPLETED", Some("FAILURE"), PRCheckStatus::Failed),
            ("COMPLETED", Some("TIMED_OUT"), PRCheckStatus::Failed),
            ("COMPLETED", Some("CANCELLED"), PRCheckStatus::Failed),
            ("COMPLETED", Some("ACTION_REQUIRED"), PRCheckStatus::Failed),
            ("COMPLETED", Some("STARTUP_FAILURE"), PRCheckStatus::Failed),
            ("COMPLETED", Some("SKIPPED"), PRCheckStatus::Skipped),
            ("COMPLETED", Some("STALE"), PRCheckStatus::Skipped),
            ("COMPLETED", Some("SUCCESS"), PRCheckStatus::Passed),
            ("COMPLETED", Some("NEUTRAL"), PRCheckStatus::Passed),
            ("COMPLETED", None, PRCheckStatus::Pending),
            ("IN_PROGRESS", None, PRCheckStatus::Pending),
        ];
        let rollup = cases.map(|(status, conclusion, _)| run(status, conclusion));
        let listed = normalize_rollup_checks(&rollup);
        assert_eq!(listed.len(), cases.len());
        for (check, (status, conclusion, expected)) in listed.iter().zip(cases) {
            assert!(check.status == expected, "{status} {conclusion:?}");
        }
    }
}
