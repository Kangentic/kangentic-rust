//! `failed-checks-delivery.ts`: tells a task's agent which checks of its pull request failed, and why.

use futures_util::future::join_all;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, PRCheck, PRCheckStatus, PRChecks, PRChecksSignInRequired, PRMergeReadiness,
};

use crate::PrError;
use crate::git_actions::action_target::{GitActionError, refused};
use crate::git_actions::failure_message::MESSAGE_SLACK_UNITS;
use crate::js_text::head;
use crate::linking::PrLinks;

/// `PER_CHECK_LOG_MAX_CHARS`
pub const PER_CHECK_LOG_MAX_UNITS: usize = 6_000;

/// `FailedCheckReport`
#[derive(Debug, Clone, PartialEq)]
pub struct FailedCheckReport {
    /// The check.
    pub check: PRCheck,
    /// The end of its log.
    pub log: Option<String>,
    /// Why there is no log.
    pub no_log_reason: Option<String>,
}

/// `FailedChecksMessageInput`
#[derive(Debug, Clone, PartialEq)]
pub struct FailedChecksMessageInput {
    /// The pull request.
    pub pr_number: Number,
    /// The branch it goes into.
    pub base_branch: Option<String>,
    /// Whether it conflicts with that branch.
    pub conflicting: bool,
    /// Its failed checks.
    pub failed: Vec<FailedCheckReport>,
}

/// `buildFailedChecksMessage(input)`
#[must_use]
pub fn build_failed_checks_message(input: &FailedChecksMessageInput) -> String {
    let count = input.failed.len();
    let checks = format!("{count} failed check{}", if count == 1 { "" } else { "s" });
    let number = input.pr_number;
    let base = input.base_branch.as_deref().unwrap_or("its base branch");
    let lead = match (input.conflicting, count) {
        (true, 0) => format!(
            "PR #{number} conflicts with {base}. Merge {base} into this branch and resolve the conflicts."
        ),
        (true, _) => format!(
            "PR #{number} conflicts with {base} and has {checks}. Merge {base} into this branch and resolve the conflicts, then find the cause of each failure in the logs below and fix it."
        ),
        (false, _) => {
            format!("PR #{number} has {checks}. Find the cause in the logs below and fix it.")
        }
    };
    let blocks = input.failed.iter().map(|report| {
        let check = &report.check;
        let attribute = |name: &str, value: &str| format!(" {name}=\"{}\"", escape_html(value));
        let mut attributes = attribute("name", &check.name);
        let group = check.group.as_deref().unwrap_or_default();
        for (name, value) in [("workflow", group), ("url", check.url.as_str())] {
            if !value.is_empty() {
                attributes.push_str(&attribute(name, value));
            }
        }
        let body = report.log.clone().unwrap_or_else(|| {
            let reason = report.no_log_reason.as_deref();
            format!("No log: {}.", reason.unwrap_or("this check has no log"))
        });
        format!("<failed_check{attributes}>\n{body}\n</failed_check>")
    });
    std::iter::once(lead)
        .chain(blocks)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// `perCheckLogBudget(failedCount, skeletonChars)`: how much of each log fits. `longest_message` is
/// `MOVE_MESSAGE_MAX_CHARS`.
#[must_use]
pub fn per_check_log_budget(
    failed_count: usize,
    skeleton_units: usize,
    longest_message: usize,
) -> usize {
    let available = longest_message.saturating_sub(MESSAGE_SLACK_UNITS + skeleton_units);
    let each = available.checked_div(failed_count).unwrap_or(0);
    each.min(PER_CHECK_LOG_MAX_UNITS)
}

/// `boundedReason(reason, budget)`
fn bounded_reason(reason: &str, budget: usize) -> String {
    head(reason, budget.saturating_sub(js::length("No log: .")))
}

/// What an agent is told about a pull request.
#[derive(Debug, Clone, PartialEq)]
pub struct FailedChecksMessage {
    /// The project of the task.
    pub project_id: String,
    /// The text.
    pub message: String,
    /// How many problems it names.
    pub count: Number,
}

impl PrLinks {
    /// The first half of `sendFailedPrChecks(context, taskId, projectId)`: what the agent is told.
    /// `longest_message` is `MOVE_MESSAGE_MAX_CHARS`.
    ///
    /// # Errors
    /// When the task has no pull request, nothing on it needs fixing, or the platform cannot be asked.
    pub async fn failed_checks_message(
        &self,
        task_id: &str,
        project_id: Option<&str>,
        longest_message: usize,
    ) -> Result<FailedChecksMessage, GitActionError> {
        let project = self.project_of(project_id)?;
        let (project_id, project_path) = project.ok_or_else(|| refused("No project is open"))?;
        let task = self.open_board(&project_id, |connection| {
            TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)
        })??;
        let task = task.ok_or_else(|| refused("Task not found"))?;
        let no_pull_request = || refused("This task has no pull request");
        let pr_number = task.pr_number.ok_or_else(no_pull_request)?;
        let repo_cwd = task.worktree_path.as_deref().unwrap_or(&project_path);
        let (registry, pr_url) = (&self.parts().registry, task.pr_url.as_deref());
        let listed = registry.list_pr_checks(repo_cwd, pr_number, pr_url).await?;
        let checks = listed.map(|listed| listed.checks).unwrap_or_default();
        let failed = checks
            .into_iter()
            .filter(|check| check.status == PRCheckStatus::Failed);
        let failed: Vec<PRCheck> = failed.collect();
        let conflicting = task
            .pr_merge_readiness
            .is_some_and(|readiness| readiness == PRMergeReadiness::Conflicting);
        if failed.is_empty() && !conflicting {
            return Err(refused("Nothing on this pull request needs fixing"));
        }
        let input = |failed| FailedChecksMessageInput {
            pr_number,
            base_branch: task.base_branch.clone(),
            conflicting,
            failed,
        };
        let without_log = |check: &PRCheck| FailedCheckReport {
            check: check.clone(),
            log: Some(String::new()),
            no_log_reason: None,
        };
        let skeleton =
            build_failed_checks_message(&input(failed.iter().map(without_log).collect()));
        let budget = per_check_log_budget(failed.len(), js::length(&skeleton), longest_message);
        let reports = failed.iter().map(async |check| {
            let log = if check.has_log {
                let log = registry
                    .fetch_pr_check_log(repo_cwd, pr_number, check, budget, pr_url)
                    .await;
                log.map_err(|error| error.to_string()).and_then(|log| {
                    let log = log.filter(|log| !log.is_empty());
                    log.ok_or_else(|| "the log could not be read".to_owned())
                })
            } else {
                Err("this check has no log".to_owned())
            };
            FailedCheckReport {
                check: check.clone(),
                no_log_reason: log
                    .as_ref()
                    .err()
                    .map(|reason| bounded_reason(reason, budget)),
                log: log.ok(),
            }
        });
        let reports = join_all(reports).await;
        let count = reports.len() + usize::from(conflicting);
        Ok(FailedChecksMessage {
            project_id,
            message: build_failed_checks_message(&input(reports)),
            count: Number::from(count),
        })
    }

    /// `listTaskPrChecks(context, taskId, projectId)`. `None` when there is no pull request to ask about.
    ///
    /// # Errors
    /// When the board cannot be read or the platform cannot be asked. A sign-in it needs is an answer.
    pub async fn list_task_pr_checks(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<Option<PRChecks>, GitActionError> {
        let Some((project_id, project_path)) = self.project_of(project_id)? else {
            return Ok(None);
        };
        let task = self.open_board(&project_id, |connection| {
            TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)
        })??;
        let Some(task) = task else { return Ok(None) };
        let Some(pr_number) = task.pr_number else {
            return Ok(None);
        };
        let repo_cwd = task.worktree_path.unwrap_or(project_path);
        let registry = &self.parts().registry;
        let listed = registry.list_pr_checks(&repo_cwd, pr_number, task.pr_url.as_deref());
        match listed.await {
            Err(PrError::SignInRequired { host }) => Ok(Some(PRChecks {
                checks: Vec::new(),
                checks_page_url: None,
                sign_in_required: Some(PRChecksSignInRequired { host }),
            })),
            listed => Ok(listed?),
        }
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use serde_json::Value;

    use super::*;
    use crate::test_support::board::replay_board;

    fn input_of(input: &Value) -> FailedChecksMessageInput {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let failed = input["failed"].as_array().unwrap().iter();
        FailedChecksMessageInput {
            pr_number: serde_json::from_value(input["prNumber"].clone()).unwrap(),
            base_branch: text(&input["baseBranch"]),
            conflicting: input["conflicting"] == true,
            failed: failed
                .map(|report| FailedCheckReport {
                    check: serde_json::from_value(report["check"].clone()).unwrap(),
                    log: text(&report["log"]),
                    no_log_reason: text(&report["noLogReason"]),
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn lists_the_checks_of_a_task() {
        replay_board("task-pr-checks").await;
    }

    #[tokio::test]
    async fn builds_the_message_of_a_pull_request() {
        replay_board("failed-checks-sent").await;
    }

    #[test]
    fn tells_an_agent_which_checks_failed() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "failed-checks-message") {
            case.assert_returns(&build_failed_checks_message(&input_of(&case.argument(0))));
        }
    }

    #[test]
    fn shares_the_room_between_the_logs() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "per-check-log-budget") {
            case.assert_returns(&per_check_log_budget(
                case.argument(0),
                case.argument(1),
                20_000,
            ));
        }
    }
}
