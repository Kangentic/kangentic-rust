//! Who is signed in to each home, and what a login that changed means for the list.

use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_launch::accounts::{
    AccountIdentity, AgentAccountSupport, IdentifyError, IdentityReadError, IdentityReadReason,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_db_repositories::AgentAccountIdentityUpdate;
use kangentic_shared_domain::agent::is_hidden_account;
use kangentic_shared_types::{AgentAccount, AgentAccountKind, AgentAccountStatus, Number};
use serde_json::json;

use super::{HostGapStreak, Inner, REPORTED_REPEATS, SchedulingGap, after_caller, facts, new_row};
use crate::error::AccountError;
use crate::login::identity::{
    IdentityDecision, LoginIdentity, NO_LOGIN, decide_identity, duplicate_login_rows, filled,
    login_from_read, login_of, same_login,
};
use crate::report::{AccountProblem, AccountProblemCountReason, AccountProblemFacts, caught_of};

/// The same question about a row that was set aside is not asked again before this.
const SET_ASIDE_RECHECK: Duration = Duration::from_mins(1);
/// A sign-in outside the app can be this much older than the read that finds it.
const OUTSIDE_SIGN_IN_FOCUS_MARGIN: Duration = Duration::from_mins(15);

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct RunFailureStreak {
    streak: HostGapStreak,
    /// A read that began up to here belongs to the last failure counted.
    counted_through: u64,
}

/// When a home was last seen to hold its row's login, and how many sign-ins of the app had ended by then.
#[derive(Debug, Clone, Copy)]
pub(super) struct OwnLoginRead {
    at_ms: Number,
    sign_ins_ended: u64,
}

/// The email and organization in the home, and the row that lists them with its status.
type SetAsideQuestion = (LoginIdentity, String, Option<String>);

pub(super) struct SetAsideCheck {
    serial: u64,
    question: SetAsideQuestion,
    running: SharedAnswer<Result<(), Caught>>,
    ended_at: Option<Number>,
}

pub(super) enum IdentityRead {
    Answer {
        identity: AccountIdentity,
        is_linked: bool,
    },
    Skipped,
    NoAnswer,
}

pub(super) fn status_for(is_linked: bool, identity: &AccountIdentity) -> AgentAccountStatus {
    if !is_linked {
        AgentAccountStatus::LinkFailed
    } else if !identity.signed_in {
        AgentAccountStatus::SignedOut
    } else if identity.has_subscription == Some(false) {
        AgentAccountStatus::NoSubscription
    } else {
        AgentAccountStatus::Ok
    }
}

fn since_own_read_bucket(elapsed_ms: Option<f64>) -> &'static str {
    const MINUTE_MS: f64 = 60_000.0;
    match elapsed_ms {
        None => "unknown",
        Some(elapsed) if elapsed < 5.0 * MINUTE_MS => "<5m",
        Some(elapsed) if elapsed < 60.0 * MINUTE_MS => "5-60m",
        Some(elapsed) if elapsed < 360.0 * MINUTE_MS => "1-6h",
        Some(_) => "6h+",
    }
}

const fn moved_sessions_bucket(moved: Option<usize>) -> &'static str {
    match moved {
        None => "unknown",
        Some(0) => "0",
        Some(1) => "1",
        Some(_) => "2+",
    }
}

fn note_status_drop(account: &AgentAccount, status: AgentAccountStatus) {
    if account.status == AgentAccountStatus::Ok && status != AgentAccountStatus::Ok {
        let (kind, agent) = (account.kind.as_str(), &account.agent);
        tracing::warn!(
            "[ACCOUNTS] A {kind} account of {agent} is now {}",
            status.as_str()
        );
    }
}

const NEW_LOGIN: &str = "took another login";

impl Inner {
    pub(super) async fn refresh_identity(
        &self,
        account_id: &str,
    ) -> Result<Option<AgentAccount>, AccountError> {
        let Some(account) = self.account(account_id)? else {
            return Ok(None);
        };
        let (identity, is_linked) = match self.read_identity(&account).await? {
            IdentityRead::Skipped => return Ok(Some(account)),
            IdentityRead::NoAnswer => return self.account(account_id),
            IdentityRead::Answer {
                identity,
                is_linked,
            } => (identity, is_linked),
        };
        self.apply_identity(account_id, &identity, is_linked)
            .await?;
        self.reconcile_duplicate_logins(&account.agent)?;
        self.changed();
        self.account(account_id)
    }

    pub(super) async fn read_identity(
        &self,
        account: &AgentAccount,
    ) -> Result<IdentityRead, AccountError> {
        let support = self.support(&account.agent);
        let Some(AgentAccountSupport::Folder(support)) = support.as_deref() else {
            return Ok(IdentityRead::Skipped);
        };
        if account.kind == AgentAccountKind::KeyFile {
            return Ok(IdentityRead::Skipped);
        }
        let Some(cli_path) = self.cli_path(&account.agent).await? else {
            return Ok(IdentityRead::Skipped);
        };
        if account.kind == AgentAccountKind::Folder
            && self.uses_remote_target(&account.agent, None).await
        {
            return Ok(IdentityRead::Skipped);
        }
        let is_linked =
            account.kind == AgentAccountKind::Default || self.refresh_folder(account).await?;
        let read_number = {
            let mut state = self.state();
            state.identity_reads_started += 1;
            state.identity_reads_started
        };
        let host_gap = self.host.scheduling_gap().mark();
        match (support.identify)(&cli_path, account.folder_path.as_deref()).await {
            Ok(identity) => {
                self.state().identity_failures.remove(&account.id);
                Ok(IdentityRead::Answer {
                    identity,
                    is_linked,
                })
            }
            Err(IdentifyError::Other(error)) => Err(error.into()),
            Err(IdentifyError::NoAnswer(error)) => {
                let (kind, reason) = (account.kind.as_str(), error.reason);
                tracing::warn!(
                    "[ACCOUNTS] Could not read who is signed in to a {kind} account ({reason}); it keeps its status"
                );
                let host_gap = self
                    .host_gap_of_timeout(host_gap, error.run_failure.as_ref())
                    .await;
                self.note_identity_read_failed(account, &error, read_number, host_gap)
                    .await;
                Ok(IdentityRead::NoAnswer)
            }
        }
    }

    async fn note_identity_read_failed(
        &self,
        account: &AgentAccount,
        error: &IdentityReadError,
        read_number: u64,
        host_gap: Option<SchedulingGap>,
    ) {
        let (problem, agent) = (AccountProblem::IdentityReadFailed, &account.agent);
        let known = facts([
            ("kind", json!(account.kind)),
            ("reason", json!(error.reason)),
        ]);
        if error.reason != IdentityReadReason::RunFailed {
            self.state().identity_failures.remove(&account.id);
            let mut tags = Tags::new();
            if let Some(output) = &error.output {
                tags.insert("output_shape".to_owned(), output.shape.as_str().to_owned());
                tags.insert(
                    "output_length".to_owned(),
                    output.length.as_str().to_owned(),
                );
            }
            self.add_cli_version(&mut tags, agent).await;
            self.reports.problem(problem, agent, known, None, &tags);
            return;
        }
        let mut failures = {
            let state = self.state();
            let previous = state.identity_failures.get(&account.id).copied();
            if previous.is_some_and(|previous| read_number <= previous.counted_through) {
                return;
            }
            let mut failures = previous.unwrap_or_default();
            failures.streak.reads += 1;
            failures.streak.host_gap_reads += u32::from(host_gap == Some(SchedulingGap::Yes));
            failures.counted_through = state.identity_reads_started;
            failures
        };
        let is_repeated = failures.streak.reads >= REPORTED_REPEATS;
        let is_counted =
            is_repeated && self.count_in_place_of_report(problem, agent, &mut failures.streak);
        self.state()
            .identity_failures
            .insert(account.id.clone(), failures);
        if !is_repeated || is_counted {
            return;
        }
        let tags = self
            .run_failed_tags(agent, error.run_failure.as_ref(), host_gap)
            .await;
        let cause = error.cause.as_ref().map(|cause| caught_of(&**cause));
        self.reports
            .problem(problem, agent, known, cause.as_ref(), &tags);
    }

    pub(super) fn take_found(
        &self,
        row_id: &str,
        found: &LoginIdentity,
        plan: Option<&String>,
        status: AgentAccountStatus,
    ) -> Result<(), AccountError> {
        let update = AgentAccountIdentityUpdate {
            email: found.email.clone(),
            org_id: found.org_id.clone(),
            plan: plan.cloned(),
            status,
        };
        self.rows(|rows| rows.update_identity(row_id, &update))
    }

    /// Changes the list to what a read of the account's home found.
    pub(super) async fn apply_identity(
        &self,
        account_id: &str,
        identity: &AccountIdentity,
        is_linked: bool,
    ) -> Result<(), AccountError> {
        // Read again, because it may have changed while the CLI ran.
        let Some(account) = self.account(account_id)? else {
            return Ok(());
        };
        let status = status_for(is_linked, identity);
        let found = login_from_read(identity);
        let is_replaced = account.status == AgentAccountStatus::Replaced;
        if !identity.signed_in || filled(found.email.as_deref()).is_none() {
            note_status_drop(&account, status);
            let plan = if identity.signed_in {
                &identity.plan
            } else {
                &account.plan
            };
            let status = if is_replaced && identity.signed_in {
                AgentAccountStatus::Replaced
            } else {
                status
            };
            return self.take_found(account_id, &login_of(&account), plan.as_ref(), status);
        }

        let accounts = self.accounts_of(&account.agent)?;
        let may_take_listed =
            status == AgentAccountStatus::Ok && !self.state().being_signed_in.contains(account_id);
        let decision = match decide_identity(&account, &accounts, &found, may_take_listed) {
            IdentityDecision::ToNew if accounts.len() < 2 => IdentityDecision::FirstRead,
            decision => decision,
        };
        let own_login_changed = "was signed in to another account's home";
        match decision {
            IdentityDecision::Unchanged | IdentityDecision::FirstRead => {
                self.note_own_login_read(&account);
                note_status_drop(&account, status);
                let had_email = filled(account.email.as_deref()).is_some();
                if had_email && !same_login(&login_of(&account), &found) {
                    self.rows(|rows| rows.clear_refusal(account_id))?;
                    self.reveal_if_hidden(&account, NEW_LOGIN)?;
                }
                if !had_email && account.status != AgentAccountStatus::Ok {
                    self.reveal_if_hidden(&account, NEW_LOGIN)?;
                }
                let login = LoginIdentity {
                    org_id: found.org_id.or_else(|| account.org_id.clone()),
                    email: found.email,
                };
                self.take_found(account_id, &login, identity.plan.as_ref(), status)?;
                if is_replaced {
                    self.repoint_sessions(account_id, account_id)?;
                }
            }
            IdentityDecision::StillReplaced { listed_id } => {
                self.repoint_sessions(account_id, &listed_id)?;
            }
            IdentityDecision::AlreadyListed { listed_id } => {
                self.set_aside(account_id, account.plan.as_ref(), &NO_LOGIN)?;
                self.note_identity_changed(&account, "already-listed", AccountProblemFacts::new());
                if let Some(listed) = self.account(&listed_id)? {
                    self.reveal_if_hidden(&listed, own_login_changed)?;
                }
                self.repoint_sessions(account_id, &listed_id)?;
            }
            IdentityDecision::ToListed { listed_id } => {
                self.rows(|rows| rows.update_status(account_id, AgentAccountStatus::Replaced))?;
                self.rows(|rows| rows.clear_usage(account_id))?;
                if let Some(listed) = self.account(&listed_id)? {
                    self.reveal_if_hidden(&listed, own_login_changed)?;
                }
                let moved = self.repoint_sessions(account_id, &listed_id)?;
                let known = self
                    .identity_change_facts(&account, &found, moved, Some(&listed_id))
                    .await?;
                if self.is_outside_sign_in_while_away(&account, &known) {
                    let (kind, agent) = (account.kind.as_str(), &account.agent);
                    tracing::warn!(
                        "[ACCOUNTS] The login in a {kind} account's home of {agent} changed (to-listed) while the app was away"
                    );
                    let is_first = self.state().outside_sign_ins_counted.insert(agent.clone());
                    if is_first {
                        let reason = AccountProblemCountReason::OutsideSignInWhileAway;
                        self.reports
                            .count(AccountProblem::IdentityChanged, agent, reason);
                    }
                    return Ok(());
                }
                self.note_identity_changed(&account, "to-listed", known);
            }
            IdentityDecision::Merged { replaced_id } => {
                let listed = self.account(&replaced_id)?;
                self.take_found(account_id, &found, identity.plan.as_ref(), status)?;
                self.rows(|rows| rows.clear_usage(account_id))?;
                self.rows(|rows| rows.clear_refusal(account_id))?;
                if let Some(listed) = &listed {
                    self.copy_refusal(listed, account_id)?;
                }
                let handed = if is_hidden_account(&account) {
                    NO_LOGIN
                } else {
                    login_of(&account)
                };
                self.set_aside(&replaced_id, account.plan.as_ref(), &handed)?;
                self.reveal_if_hidden(&account, NEW_LOGIN)?;
                if let Some(listed) = &listed
                    && filled(handed.email.as_deref()).is_some()
                {
                    self.reveal_if_hidden(listed, "was handed another account's old login")?;
                }
                let moved = self.repoint_sessions(account_id, account_id)?;
                if listed.is_some_and(|listed| listed.status != AgentAccountStatus::Replaced) {
                    self.repoint_sessions(&replaced_id, account_id)?;
                }
                let known = self
                    .identity_change_facts(&account, &found, moved, Some(&replaced_id))
                    .await?;
                self.note_identity_changed(&account, "merged", known);
            }
            IdentityDecision::ToNew => {
                self.take_found(account_id, &found, identity.plan.as_ref(), status)?;
                self.rows(|rows| rows.clear_usage(account_id))?;
                self.rows(|rows| rows.clear_refusal(account_id))?;
                if is_hidden_account(&account) {
                    self.reveal_if_hidden(&account, NEW_LOGIN)?;
                } else {
                    self.keep_replaced_login(&account).await?;
                }
                let moved = self.repoint_sessions(account_id, account_id)?;
                let known = self
                    .identity_change_facts(&account, &found, moved, None)
                    .await?;
                self.note_identity_changed(&account, "to-new", known);
            }
        }
        Ok(())
    }

    /// The refusal goes where the login goes.
    pub(super) fn copy_refusal(
        &self,
        from: &AgentAccount,
        to_id: &str,
    ) -> Result<(), AccountError> {
        if let Some(refused_at) = filled(from.refused_at.as_deref()) {
            let text = from.refusal_text.as_deref();
            self.rows(|rows| rows.set_refusal(to_id, refused_at, text))?;
        }
        Ok(())
    }

    /// Lists the login a home no longer holds under a folder of its own, to sign in again there.
    async fn keep_replaced_login(&self, previous: &AgentAccount) -> Result<(), AccountError> {
        let support = self.support(&previous.agent);
        if !matches!(support.as_deref(), Some(AgentAccountSupport::Folder(_))) {
            return Ok(());
        }
        let mut kept = new_row(&previous.agent, AgentAccountKind::Folder);
        kept.folder_path = Some(self.reserve_folder(&previous.agent)?);
        kept.email.clone_from(&previous.email);
        kept.org_id.clone_from(&previous.org_id);
        kept.plan.clone_from(&previous.plan);
        kept.status = Some(AgentAccountStatus::Replaced);
        let kept = self.rows(|rows| rows.insert(&kept))?;
        if let Err(error) = self.refresh_folder(&kept).await {
            let known = facts([("threw", json!(true)), ("kind", json!("folder"))]);
            self.report_error(
                AccountProblem::FolderLinkFailed,
                &previous.agent,
                known,
                &error,
            );
        }
        Ok(())
    }

    /// Marks a row whose home holds another row's login.
    pub(super) fn set_aside(
        &self,
        row_id: &str,
        plan: Option<&String>,
        login: &LoginIdentity,
    ) -> Result<(), AccountError> {
        self.take_found(row_id, login, plan, AgentAccountStatus::Replaced)?;
        self.rows(|rows| rows.clear_usage(row_id))?;
        self.rows(|rows| rows.clear_refusal(row_id))
    }

    fn note_identity_changed(
        &self,
        account: &AgentAccount,
        change: &str,
        more: AccountProblemFacts,
    ) {
        let (kind, agent) = (account.kind.as_str(), &account.agent);
        tracing::warn!(
            "[ACCOUNTS] The login in a {kind} account's home of {agent} changed ({change})"
        );
        let mut known = facts([
            ("kind", json!(account.kind)),
            ("change", json!(change)),
            ("default_home", json!(self.default_home_origin(agent))),
            ("previous_status", json!(account.status)),
        ]);
        known.extend(more);
        self.report(AccountProblem::IdentityChanged, agent, known);
    }

    fn sign_ins_ended(&self, agent: &str) -> u64 {
        self.state().sign_ins_ended.get(agent).copied().unwrap_or(0)
    }

    fn note_own_login_read(&self, account: &AgentAccount) {
        let read = OwnLoginRead {
            at_ms: self.host.now_ms(),
            sign_ins_ended: self.sign_ins_ended(&account.agent),
        };
        self.state()
            .own_login_reads
            .insert(account.id.clone(), read);
    }

    fn own_login_read(&self, account_id: &str) -> Option<OwnLoginRead> {
        self.state().own_login_reads.get(account_id).copied()
    }

    async fn identity_change_facts(
        &self,
        account: &AgentAccount,
        found: &LoginIdentity,
        moved: Option<usize>,
        listed_id: Option<&str>,
    ) -> Result<AccountProblemFacts, AccountError> {
        let own_read = self.own_login_read(&account.id);
        let signed_in_here =
            self.sign_ins_ended(&account.agent) > own_read.map_or(0, |read| read.sign_ins_ended);
        let elapsed = own_read.map(|read| (self.host.now_ms().get() - read.at_ms.get()).max(0.0));
        let yes_or_no = |is_so: bool| json!(if is_so { "yes" } else { "no" });
        let mut known = facts([
            ("moved_sessions", json!(moved_sessions_bucket(moved))),
            ("kangentic_sign_in", yes_or_no(signed_in_here)),
            ("since_own_read", json!(since_own_read_bucket(elapsed))),
        ]);
        let listed = match listed_id {
            Some(listed_id) => self.account(listed_id)?,
            None => None,
        };
        if let Some(listed) = listed {
            let held = self.home_login_of(&listed).await;
            known.extend(facts([
                ("listed_kind", json!(listed.kind)),
                (
                    "listed_home_holds",
                    held.map_or(json!("unknown"), |held| yes_or_no(same_login(&held, found))),
                ),
            ]));
        }
        Ok(known)
    }

    /// Whether a listed login reached this home by a sign-in outside the app, while the user was elsewhere.
    fn is_outside_sign_in_while_away(
        &self,
        account: &AgentAccount,
        known: &AccountProblemFacts,
    ) -> bool {
        let is_apart = matches!(
            self.support(&account.agent).as_deref(),
            Some(AgentAccountSupport::Folder(support)) if support.home_logins_kept_apart
        );
        if !is_apart
            || known["kangentic_sign_in"] != "no"
            || known.get("listed_home_holds") != Some(&json!("yes"))
        {
            return false;
        }
        let margin_ms = OUTSIDE_SIGN_IN_FOCUS_MARGIN.as_secs_f64() * 1000.0;
        self.own_login_read(&account.id).is_some_and(|read| {
            self.host
                .app_unfocused_since(Number::new(read.at_ms.get() - margin_ms))
        })
    }

    /// `None` when they could not be moved.
    pub(super) fn repoint_sessions(
        &self,
        home_account_id: &str,
        to_account_id: &str,
    ) -> Result<Option<usize>, AccountError> {
        let error = match self.host.repoint_sessions(home_account_id, to_account_id) {
            Ok(moved) => return Ok(Some(moved)),
            Err(error) => error,
        };
        let caught = caught_of(&*error);
        let name = caught.error().name.as_deref().unwrap_or("unknown");
        tracing::warn!("[ACCOUNTS] Could not move sessions to the login their home holds: {name}");
        let account = self.account(home_account_id)?;
        let agent = account.map_or_else(|| "unknown".to_owned(), |account| account.agent);
        let known = facts([
            ("stage", json!("repoint")),
            ("reason", json!("repoint")),
            ("default_home", json!(self.default_home_origin(&agent))),
        ]);
        self.report_error(AccountProblem::IdentityChanged, &agent, known, &*error);
        Ok(None)
    }

    pub(super) fn reconcile_duplicate_logins(&self, agent: &str) -> Result<bool, AccountError> {
        let accounts = self.accounts_of(agent)?;
        let yielding = duplicate_login_rows(&accounts);
        for account in &yielding {
            let kept = accounts.iter().find(|other| {
                other.id != account.id
                    && !yielding.iter().any(|row| row.id == other.id)
                    && same_login(&login_of(other), &login_of(account))
            });
            self.set_aside(&account.id, account.plan.as_ref(), &NO_LOGIN)?;
            self.note_identity_changed(account, "duplicate", AccountProblemFacts::new());
            if let Some(kept) = kept {
                self.repoint_sessions(&account.id, &kept.id)?;
            }
        }
        if !yielding.is_empty() {
            self.changed();
        }
        Ok(!yielding.is_empty())
    }

    pub(super) async fn check_home_identity(
        self: &Arc<Self>,
        account_id: &str,
    ) -> Result<(), AccountError> {
        let account = self.account(account_id)?;
        let Some(account) = account.filter(|account| account.kind != AgentAccountKind::KeyFile)
        else {
            return Ok(());
        };
        let Some(found) = self.home_login_of(&account).await else {
            return Ok(());
        };
        if account.status != AgentAccountStatus::Replaced {
            if same_login(&login_of(&account), &found) {
                self.note_own_login_read(&account);
                return Ok(());
            }
        } else {
            let accounts = self.accounts_of(&account.agent)?;
            let may_take_listed = !self.state().being_signed_in.contains(account_id);
            match decide_identity(&account, &accounts, &found, may_take_listed) {
                IdentityDecision::StillReplaced { .. } => return Ok(()),
                IdentityDecision::Merged { replaced_id } => {
                    let listed = accounts.iter().find(|other| other.id == replaced_id);
                    let status = listed.map(|listed| listed.status.as_str().to_owned());
                    let checked =
                        self.check_set_aside_row(account_id, (found, replaced_id, status));
                    return Ok(checked.await?);
                }
                _ => {}
            }
        }
        self.refresh_identity(account_id).await.map(drop)
    }

    /// Asks the CLI about a row that was set aside, once for the same question in a while.
    fn check_set_aside_row(
        self: &Arc<Self>,
        account_id: &str,
        question: SetAsideQuestion,
    ) -> SharedAnswer<Result<(), Caught>> {
        let now = self.host.now_ms().get();
        let serial = {
            let mut state = self.state();
            if let Some(last) = state.set_aside_checks.get(account_id)
                && last.question == question
                && last.ended_at.is_none_or(|ended| {
                    now - ended.get() < SET_ASIDE_RECHECK.as_secs_f64() * 1000.0
                })
            {
                return last.running.clone();
            }
            state.last_serial += 1;
            state.last_serial
        };
        let (inner, id) = (Arc::clone(self), account_id.to_owned());
        let running = self
            .begin(async move {
                let after = inner.refresh_identity(&id).await;
                after_caller().await;
                inner.end_set_aside_check(&id, serial, &after);
                after.map(drop).map_err(|error| caught_of(&error))
            })
            .shared();
        let check = SetAsideCheck {
            serial,
            question,
            running: running.clone(),
            ended_at: None,
        };
        self.state()
            .set_aside_checks
            .insert(account_id.to_owned(), check);
        running
    }

    /// Remembers the answer only while the row stays set aside.
    fn end_set_aside_check(
        &self,
        account_id: &str,
        serial: u64,
        after: &Result<Option<AgentAccount>, AccountError>,
    ) {
        let now = self.host.now_ms();
        let is_still_replaced = matches!(
            after,
            Ok(Some(account)) if account.status == AgentAccountStatus::Replaced
        );
        let mut state = self.state();
        let check = state.set_aside_checks.get_mut(account_id);
        let Some(check) = check.filter(|check| check.serial == serial) else {
            return;
        };
        if is_still_replaced {
            check.ended_at = Some(now);
        } else {
            state.set_aside_checks.remove(account_id);
        }
    }

    /// Who the files of the account's home say is signed in.
    pub(super) async fn home_login_of(&self, account: &AgentAccount) -> Option<LoginIdentity> {
        let support = self.support(&account.agent)?;
        let AgentAccountSupport::Folder(support) = &*support else {
            return None;
        };
        let read_home_identity = support.read_home_identity.as_ref()?;
        let is_folder = account.kind == AgentAccountKind::Folder;
        let folder = filled(account.folder_path.as_deref()).filter(|_| is_folder);
        if (is_folder && folder.is_none()) || self.uses_remote_target(&account.agent, None).await {
            return None;
        }
        let found = read_home_identity(folder).await?;
        Some(LoginIdentity {
            email: Some(found.email),
            org_id: found.org_id,
        })
    }

    pub(super) fn is_marked_refused(&self, account_id: &str) -> Result<bool, AccountError> {
        let account = self.account(account_id)?;
        // As in the original, an empty time counts as a mark here, and nowhere else.
        Ok(account.is_some_and(|account| {
            account.refused_at.is_some() || account.status == AgentAccountStatus::NoSubscription
        }))
    }
}
