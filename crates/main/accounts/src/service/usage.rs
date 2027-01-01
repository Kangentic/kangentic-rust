//! The usage of each account: read from its CLI, or reported by a session that runs on it.

use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_launch::accounts::{
    AgentAccountSupport, EmptyUsageReadError, EmptyUsageReadReason, IdleUsageReading,
    UsageReadError,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_db_repositories::AccountUsageSource;
use kangentic_shared_domain::agent::is_hidden_account;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountStatus, Number, RateLimitWindow,
};
use serde_json::json;

use super::plan::{DoubtCause, DoubtCheckOutcome};
use super::{HostGapStreak, Inner, REPORTED_REPEATS, SchedulingGap, facts};
use crate::error::AccountError;
use crate::login::identity::{filled, login_of, same_login};
use crate::moves::order::{keep_full_windows, keep_full_windows_of_idle_read};
use crate::report::{AccountProblem, AccountProblemCountReason, caught_of};

/// How long a stale read waits for the check turn it asked for, to report both together.
const STALE_READ_CHECK_WAIT: Duration = Duration::from_secs(10);

/// Reads in a row that gave no windows for one reason.
#[derive(Debug, Clone, Copy)]
pub(super) struct EmptyUsageStreak {
    /// Another one for each read.
    serial: u64,
    reason: EmptyUsageReadReason,
    streak: HostGapStreak,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a JavaScript date is a whole number a double holds"
)]
fn number_of(date_ms: i64) -> Number {
    Number::new(date_ms as f64)
}

fn stored_window(window: &RateLimitWindow) -> RateLimitWindow {
    RateLimitWindow {
        generation: None,
        agent: None,
        account_id: None,
        ..window.clone()
    }
}

/// The windows there were, each with its new reading, then the new ones.
fn merge_usage(previous: &[RateLimitWindow], reported: &[RateLimitWindow]) -> Vec<RateLimitWindow> {
    let mut reported: IndexMap<&str, RateLimitWindow> = reported
        .iter()
        .map(|window| (window.id.as_str(), stored_window(window)))
        .collect();
    let mut merged: Vec<RateLimitWindow> = previous
        .iter()
        .map(|window| {
            let now = reported.shift_remove(window.id.as_str());
            now.unwrap_or_else(|| window.clone())
        })
        .collect();
    merged.extend(reported.into_values());
    merged
}

/// Whether nobody would see a difference.
fn same_usage(first: &[RateLimitWindow], second: &[RateLimitWindow]) -> bool {
    let rounded = |used: Number| js::round(used.get());
    let is_full = |used: Number| used.get() >= 100.0;
    #[expect(clippy::float_cmp, reason = "whole numbers")]
    let is_same = |(first, second): (&RateLimitWindow, &RateLimitWindow)| {
        let (first_used, second_used) = (first.used_percentage, second.used_percentage);
        first.id == second.id
            && rounded(first_used) == rounded(second_used)
            && is_full(first_used) == is_full(second_used)
            && first.resets_at == second.resets_at
    };
    first.len() == second.len() && first.iter().zip(second).all(is_same)
}

impl Inner {
    async fn note_empty_usage_read(
        self: &Arc<Self>,
        account: &AgentAccount,
        reason: EmptyUsageReadReason,
        failure: Option<&EmptyUsageReadError>,
        host_gap: Option<SchedulingGap>,
    ) -> Result<(), AccountError> {
        let (problem, agent, id) = (AccountProblem::UsageReadEmpty, &account.agent, &account.id);
        let (serial, mut streak) = {
            let mut state = self.state();
            state.last_serial += 1;
            let serial = state.last_serial;
            let previous = state
                .empty_usage
                .get(id)
                .filter(|previous| previous.reason == reason);
            let mut streak = previous.map(|previous| previous.streak).unwrap_or_default();
            streak.reads += 1;
            streak.host_gap_reads += u32::from(host_gap == Some(SchedulingGap::Yes));
            let kept = EmptyUsageStreak {
                serial,
                reason,
                streak,
            };
            state.empty_usage.insert(id.clone(), kept);
            (serial, streak)
        };
        // Not when a later read went on with the streak meanwhile, or began another.
        let keep_counted = || {
            let mut state = self.state();
            let kept = state.empty_usage.get_mut(id);
            if let Some(kept) = kept.filter(|kept| kept.serial == serial) {
                kept.streak.counted = true;
            }
        };
        if streak.reads == 1 {
            let kind = account.kind.as_str();
            tracing::warn!(
                "[ACCOUNTS] A usage read for a {kind} account of {agent} gave no windows ({reason}); it keeps its last reading"
            );
        }
        if reason == EmptyUsageReadReason::CliTooOld {
            if streak.reads == 1 {
                self.reports
                    .count(problem, agent, AccountProblemCountReason::CliTooOld);
            }
            return Ok(());
        }
        let is_stale = reason == EmptyUsageReadReason::CacheStale;
        let plan_check = if is_stale {
            let (inner, id) = (Arc::clone(self), id.clone());
            let check =
                self.begin(async move { inner.doubt_check(&id, DoubtCause::StaleUsage).await });
            // The check goes on after the wait ends.
            match tokio::time::timeout(STALE_READ_CHECK_WAIT, check).await {
                Ok(outcome) => Some(outcome?),
                Err(_) => Some(DoubtCheckOutcome::Pending),
            }
        } else {
            None
        };
        let is_run_failed = reason == EmptyUsageReadReason::RunFailed;
        if (is_run_failed || is_stale) && streak.reads < REPORTED_REPEATS {
            return Ok(());
        }
        if reason == EmptyUsageReadReason::NoCache && account.last_usage_at.is_none() {
            return Ok(());
        }
        if is_run_failed && self.count_in_place_of_report(problem, agent, &mut streak) {
            keep_counted();
            return Ok(());
        }
        if is_stale && self.is_marked_refused(id)? {
            if !streak.counted {
                keep_counted();
                self.reports.count(
                    problem,
                    agent,
                    AccountProblemCountReason::CacheStalePlanRefused,
                );
            }
            return Ok(());
        }
        let tags = self
            .empty_usage_tags(account, reason, failure, host_gap, plan_check)
            .await?;
        let known = facts([("kind", json!(account.kind)), ("reason", json!(reason))]);
        let cause = failure.and_then(|failure| failure.cause.as_ref());
        let cause = cause.map(|cause| caught_of(&**cause));
        self.reports
            .problem(problem, agent, known, cause.as_ref(), &tags);
        Ok(())
    }

    async fn empty_usage_tags(
        &self,
        account: &AgentAccount,
        reason: EmptyUsageReadReason,
        failure: Option<&EmptyUsageReadError>,
        host_gap: Option<SchedulingGap>,
        plan_check: Option<DoubtCheckOutcome>,
    ) -> Result<Tags, AccountError> {
        let mut tags = Tags::new();
        match reason {
            EmptyUsageReadReason::RunFailed => {
                let run_failure = failure.and_then(|failure| failure.run_failure.as_ref());
                return Ok(self
                    .run_failed_tags(&account.agent, run_failure, host_gap)
                    .await);
            }
            EmptyUsageReadReason::CacheStale => {
                let age = failure.and_then(|failure| failure.cache_age);
                let age = age.map_or("unknown", |age| age.as_str());
                tags.insert("cache_age".to_owned(), age.to_owned());
                if let Some(plan_check) = plan_check {
                    tags.insert("plan_check".to_owned(), plan_check.to_string());
                }
            }
            EmptyUsageReadReason::NoCache => {
                let source = match self.rows(|rows| rows.usage_source_of(&account.id))? {
                    Some(AccountUsageSource::Idle) => "idle",
                    Some(AccountUsageSource::Live) => "live",
                    None => "unknown",
                };
                tags.insert("reading_source".to_owned(), source.to_owned());
            }
            EmptyUsageReadReason::NoWindows => {}
            _ => return Ok(tags),
        }
        self.add_cli_version(&mut tags, &account.agent).await;
        Ok(tags)
    }

    pub(super) async fn refresh_usage(
        self: &Arc<Self>,
        account_id: &str,
    ) -> Result<bool, AccountError> {
        let account = self.account(account_id)?;
        let Some(account) = account.filter(|account| {
            account.kind != AgentAccountKind::KeyFile && !is_hidden_account(account)
        }) else {
            return Ok(false);
        };
        if let Some(
            status @ (AgentAccountStatus::SignedOut
            | AgentAccountStatus::NotFound
            | AgentAccountStatus::Replaced
            | AgentAccountStatus::NoSubscription),
        ) = account.status.known()
        {
            let kind = account.kind.as_str();
            tracing::debug!(
                "[ACCOUNTS] Usage read skipped: a {kind} account is {}",
                status.as_str()
            );
            return Ok(false);
        }
        let support = self.support(&account.agent);
        let Some(AgentAccountSupport::Folder(support)) = support.as_deref() else {
            return Ok(false);
        };
        let Some(read_idle_usage) = &support.read_idle_usage else {
            return Ok(false);
        };
        let Some(cli_path) = self.cli_path(&account.agent).await? else {
            return Ok(false);
        };
        if account.kind == AgentAccountKind::Folder
            && self.uses_remote_target(&account.agent, None).await
        {
            return Ok(false);
        }
        let host_gap = self.host.scheduling_gap().mark();
        let reading = match read_idle_usage(&cli_path, account.folder_path.as_deref()).await {
            Ok(reading) => reading,
            Err(UsageReadError::Other(error)) => return Err(error.into()),
            Err(UsageReadError::Empty(error)) => {
                let host_gap = self
                    .host_gap_of_timeout(host_gap, error.run_failure.as_ref())
                    .await;
                self.note_empty_usage_read(&account, error.reason, Some(&error), host_gap)
                    .await?;
                return Ok(false);
            }
            Err(UsageReadError::Unreadable(error)) => {
                self.state().empty_usage.remove(account_id);
                let known = facts([("keys", json!(error.keys))]);
                self.report(AccountProblem::UsageReadUnreadable, &account.agent, known);
                return Ok(false);
            }
        };
        let IdleUsageReading {
            windows,
            absent_window_ids,
            fetched_at_ms,
        } = match reading {
            Some(reading) if !reading.windows.is_empty() => reading,
            reading => {
                let reason = if reading.is_some() {
                    EmptyUsageReadReason::NoWindows
                } else {
                    EmptyUsageReadReason::NoAnswer
                };
                self.note_empty_usage_read(&account, reason, None, None)
                    .await?;
                return Ok(false);
            }
        };
        self.state().empty_usage.remove(account_id);
        // Usage read under another login is not this account's.
        if filled(account.email.as_deref()).is_some()
            && let Some(found) = self.home_login_of(&account).await
            && !same_login(&login_of(&account), &found)
        {
            self.refresh_identity(account_id).await?;
            return Ok(false);
        }
        // Read again, because a session can have reported its usage while the CLI ran.
        let row = self.account(account_id)?;
        let stored_at_ms = row
            .as_ref()
            .and_then(|row| filled(row.last_usage_at.as_deref()))
            .and_then(|time| js::parse_date(time, &TimeZone::system()))
            .map(number_of);
        let mut stored = row.and_then(|row| row.last_usage).unwrap_or_default();
        let absent = absent_window_ids.as_deref();
        stored.retain(|window| !absent.is_some_and(|absent| absent.contains(&window.id)));
        let next = keep_full_windows_of_idle_read(
            &stored,
            &windows,
            stored_at_ms,
            fetched_at_ms,
            self.now_seconds(),
        );
        self.rows(|rows| {
            rows.update_usage(account_id, &next, absent, Some(AccountUsageSource::Idle))
        })?;
        self.changed();
        Ok(true)
    }

    pub(super) fn record_usage(
        &self,
        windows: &[RateLimitWindow],
    ) -> Result<Vec<String>, AccountError> {
        let mut by_account: IndexMap<&str, Vec<RateLimitWindow>> = IndexMap::new();
        for window in windows {
            if let Some(account_id) = filled(window.account_id.as_deref()) {
                by_account
                    .entry(account_id)
                    .or_default()
                    .push(window.clone());
            }
        }
        let mut changed = Vec::new();
        for (account_id, reported) in by_account {
            let account = self.account(account_id)?;
            let Some(account) =
                account.filter(|account| account.status != AgentAccountStatus::Replaced)
            else {
                continue;
            };
            let previous = account.last_usage.unwrap_or_default();
            let merged = merge_usage(&previous, &reported);
            let next = keep_full_windows(&previous, &merged, self.now_seconds());
            let absent = &account.absent_window_ids;
            let still_absent: Vec<String> = absent
                .iter()
                .filter(|id| !reported.iter().any(|window| window.id == **id))
                .cloned()
                .collect();
            let is_same_absent = still_absent.len() == absent.len();
            if same_usage(&previous, &next) && is_same_absent {
                continue;
            }
            let still_absent = (!is_same_absent).then_some(still_absent.as_slice());
            let source = Some(AccountUsageSource::Live);
            self.rows(|rows| rows.update_usage(account_id, &next, still_absent, source))?;
            changed.push(account_id.to_owned());
        }
        if !changed.is_empty() {
            self.changed();
        }
        Ok(changed)
    }

    /// Lets the readings that are too old be read before they say who comes first.
    pub(super) async fn read_before_ranking(&self, agent: &str) -> Result<(), AccountError> {
        let support = self.support(agent);
        let reads_usage = matches!(
            support.as_deref(),
            Some(AgentAccountSupport::Folder(support)) if support.read_idle_usage.is_some()
        );
        if !reads_usage || !self.follows_order_mode(agent) {
            return Ok(());
        }
        let accounts = self.listed_for(agent)?;
        if accounts.len() < 2 {
            return Ok(());
        }
        Ok(self.host.read_before_ranking(accounts).await?)
    }
}
