//! Whether the provider takes an account: what a refused turn does, and the check turn that takes it back.

use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use jiff::Timestamp;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_launch::accounts::{AgentAccountSupport, PlanCheck};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_shared_domain::agent::is_hidden_account;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentAccount, AgentAccountKind, AgentAccountStatus};
use serde_json::json;

use super::{Inner, after_caller, facts};
use crate::error::AccountError;
use crate::login::identity::filled;
use crate::report::{AccountProblem, caught_of};
use crate::words::words;

/// How long a doubt about an account makes no other check turn.
const DOUBT_CHECK_INTERVAL: Duration = Duration::from_mins(15);

/// What a check of the plan found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOutcome {
    Answered,
    Refused,
}

/// Why an account is in doubt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoubtCause {
    FailedRun,
    StaleUsage,
}

words! {
    /// What a check turn asked for by a doubt came to.
    pub enum DoubtCheckOutcome {
        SkippedMarked = "skipped_marked",
        SkippedRecent = "skipped_recent",
        AnsweredOk = "answered_ok",
        Refused = "refused",
        NoAnswer = "no_answer",
        Failed = "failed",
        Pending = "pending",
    }
}

pub(super) fn is_refused(account: &AgentAccount) -> bool {
    filled(account.refused_at.as_deref()).is_some()
}

impl Inner {
    pub(super) fn note_plan_refused(
        self: &Arc<Self>,
        account_id: &str,
        raw_code: &str,
    ) -> Result<(), AccountError> {
        let code = js::trim(raw_code);
        let account = self.account(account_id)?;
        let Some(account) = account.filter(|account| account.kind != AgentAccountKind::KeyFile)
        else {
            return Ok(());
        };
        let has_folders = matches!(
            self.support(&account.agent).as_deref(),
            Some(AgentAccountSupport::Folder(_))
        );
        if !has_folders || !self.apply_refusal(account_id, None)? {
            return Ok(());
        }
        tracing::warn!(
            "[ACCOUNTS] The provider refused account {account_id} ({code}); it takes no session until a check turn is answered"
        );
        let known = facts([("reason", json!(code.replace('_', "-")))]);
        let tags = Tags::from([("error_code".to_owned(), code.to_owned())]);
        self.reports.problem(
            AccountProblem::PlanRefused,
            &account.agent,
            known,
            None,
            &tags,
        );
        let (inner, account_id) = (Arc::clone(self), account_id.to_owned());
        drop(self.begin(async move {
            inner
                .check_in_background(&account_id, "after_refusal")
                .await
        }));
        Ok(())
    }

    /// Callers that ask while a check runs share it.
    pub(super) fn check_plan(
        self: &Arc<Self>,
        account_id: &str,
    ) -> SharedAnswer<Result<PlanOutcome, Caught>> {
        if let Some(running) = self.state().plan_checks.get(account_id) {
            return running.clone();
        }
        let (inner, id) = (Arc::clone(self), account_id.to_owned());
        let check = self
            .begin(async move {
                let outcome = inner.run_plan_check(&id).await;
                after_caller().await;
                inner.state().plan_checks.remove(&id);
                outcome.map_err(|error| caught_of(&error))
            })
            .shared();
        let mut state = self.state();
        state
            .plan_checks
            .insert(account_id.to_owned(), check.clone());
        check
    }

    async fn run_plan_check(&self, account_id: &str) -> Result<PlanOutcome, AccountError> {
        let Some(account) = self.account(account_id)? else {
            return Ok(PlanOutcome::Refused);
        };
        if is_hidden_account(&account) {
            return Ok(if is_refused(&account) {
                PlanOutcome::Refused
            } else {
                PlanOutcome::Answered
            });
        }
        let support = self.support(&account.agent);
        let check_plan = match support.as_deref() {
            Some(AgentAccountSupport::Folder(support)) => support.check_plan.as_ref(),
            _ => None,
        };
        let cli_path = if check_plan.is_some() && account.kind != AgentAccountKind::KeyFile {
            self.cli_path(&account.agent).await?
        } else {
            None
        };
        let is_remote = account.kind == AgentAccountKind::Folder
            && self.uses_remote_target(&account.agent, None).await;
        let (Some(check_plan), Some(cli_path), false) = (check_plan, cli_path, is_remote) else {
            let read = self.refresh_identity(account_id).await?;
            let is_ok = read.is_some_and(|read| read.status == AgentAccountStatus::Ok);
            return Ok(if is_ok {
                PlanOutcome::Answered
            } else {
                PlanOutcome::Refused
            });
        };

        let checked = check_plan(&cli_path, account.folder_path.as_deref()).await;
        if let PlanCheck::Refused { text } =
            checked.map_err(|error| AccountError::Outside(error.into()))?
        {
            if self.apply_refusal(account_id, text.as_deref())? {
                tracing::warn!(
                    "[ACCOUNTS] A check turn found account {account_id} refused; it takes no session until one is answered"
                );
            }
            return Ok(PlanOutcome::Refused);
        }
        // A refusal that came while the check ran is newer than its answer.
        let marked_now = self
            .account(account_id)?
            .and_then(|account| account.refused_at);
        if marked_now.is_some() && marked_now != account.refused_at {
            return Ok(PlanOutcome::Refused);
        }
        self.rows(|rows| rows.clear_refusal(account_id))?;
        if marked_now.is_some() {
            tracing::info!(
                "[ACCOUNTS] The provider answered a check turn on account {account_id}; it takes sessions again"
            );
            self.changed();
        }
        let after = self.refresh_identity(account_id).await?;
        let has_no_plan =
            after.is_some_and(|after| after.status == AgentAccountStatus::NoSubscription);
        Ok(if has_no_plan {
            PlanOutcome::Refused
        } else {
            PlanOutcome::Answered
        })
    }

    /// Marks the account. True when it was not marked before.
    fn apply_refusal(&self, account_id: &str, text: Option<&str>) -> Result<bool, AccountError> {
        let is_new = !self.account(account_id)?.as_ref().is_some_and(is_refused);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole milliseconds, as a Date keeps them"
        )]
        let now = Timestamp::from_millisecond(self.host.now_ms().get() as i64);
        let now = now.map_err(|error| AccountError::Outside(error.into()))?;
        self.rows(|rows| rows.set_refusal(account_id, &js::to_iso_string(now), text))?;
        self.changed();
        if is_new && let Err(error) = self.host.on_refused(account_id) {
            let caught = caught_of(&*error);
            let name = caught.error().name.as_deref().unwrap_or("Error");
            tracing::warn!("[ACCOUNTS] A refusal listener failed: {name}");
            self.report_failure(&caught, "refusal_listener");
        }
        Ok(is_new)
    }

    pub(super) async fn doubt_check(
        self: &Arc<Self>,
        account_id: &str,
        cause: DoubtCause,
    ) -> Result<DoubtCheckOutcome, AccountError> {
        let account = self.account(account_id)?;
        if account
            .is_none_or(|account| is_refused(&account) || account.kind == AgentAccountKind::KeyFile)
        {
            return Ok(DoubtCheckOutcome::SkippedMarked);
        }
        let now = self.host.now_ms();
        {
            let mut state = self.state();
            let interval_ms = DOUBT_CHECK_INTERVAL.as_secs_f64() * 1000.0;
            let last = state.doubt_checks.get(account_id);
            if last.is_some_and(|last| now.get() - last.get() < interval_ms) {
                return Ok(DoubtCheckOutcome::SkippedRecent);
            }
            state.doubt_checks.insert(account_id.to_owned(), now);
        }
        let stage = match cause {
            DoubtCause::FailedRun => "after_failed_run",
            DoubtCause::StaleUsage => "after_stale_usage",
        };
        Ok(self.check_in_background(account_id, stage).await)
    }

    async fn check_in_background(
        self: &Arc<Self>,
        account_id: &str,
        stage: &str,
    ) -> DoubtCheckOutcome {
        match self.check_plan(account_id).await {
            Ok(PlanOutcome::Answered) => DoubtCheckOutcome::AnsweredOk,
            Ok(PlanOutcome::Refused) => DoubtCheckOutcome::Refused,
            Err(error) if error.error().name.as_deref() == Some("PlanCheckError") => {
                tracing::warn!(
                    "[ACCOUNTS] A check turn gave no answer; the next pass checks again"
                );
                DoubtCheckOutcome::NoAnswer
            }
            Err(error) => {
                let name = error.error().name.as_deref().unwrap_or("unknown");
                tracing::warn!("[ACCOUNTS] A check turn failed: {name}");
                self.report_failure(&error, &format!("plan_check_{stage}"));
                DoubtCheckOutcome::Failed
            }
        }
    }
}
