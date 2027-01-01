//! Which account a session starts on.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::{AgentAccountSupport, ConversationCarryInput};
use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountStatus, OrUnknown, ResumeAccountMatch,
};
use serde_json::json;

use super::{AccountService, Inner, facts};
use crate::error::AccountError;
use crate::login::identity::filled;
use crate::moves::order::top_account_with_room;
use crate::report::{ALL_SIGNED_OUT, AccountProblem, AccountProblemFacts, caught_of};

/// The conversation a start goes on with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnResume {
    pub agent_session_id: String,
    pub cwd: String,
}

/// What asks for an account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnRequest {
    pub agent: String,
    /// The account to start on, whatever the order.
    pub override_account_id: Option<String>,
    /// The account the conversation ran on: the outer `None` when there is no conversation, the inner one when it
    /// ran on none, which is the agent's own login.
    pub conversation_account_id: Option<Option<String>>,
    pub resume: Option<SpawnResume>,
    /// Takes the usage as it is, whatever its age.
    pub skips_usage_reads: bool,
}

/// The account a session starts on.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedAccount {
    pub id: String,
    pub agent: String,
    pub kind: OrUnknown<AgentAccountKind>,
    /// Empty for the agent's own login.
    pub env: Environment,
}

impl ResolvedAccount {
    fn own_login(account: &AgentAccount) -> Self {
        Self {
            id: account.id.clone(),
            agent: account.agent.clone(),
            kind: AgentAccountKind::Default.into(),
            env: Environment::new(),
        }
    }
}

fn unresolved_status_facts(accounts: &[AgentAccount]) -> AccountProblemFacts {
    let count = |status| {
        accounts
            .iter()
            .filter(|account| account.status == status)
            .count()
    };
    let mut counts = facts([
        ("status_ok", json!(count(AgentAccountStatus::Ok))),
        (
            "status_signed_out",
            json!(count(AgentAccountStatus::SignedOut)),
        ),
        (
            "status_no_subscription",
            json!(count(AgentAccountStatus::NoSubscription)),
        ),
        (
            "status_not_found",
            json!(count(AgentAccountStatus::NotFound)),
        ),
        (
            "status_link_failed",
            json!(count(AgentAccountStatus::LinkFailed)),
        ),
        (
            "status_replaced",
            json!(count(AgentAccountStatus::Replaced)),
        ),
    ]);
    let signed_out =
        count(AgentAccountStatus::SignedOut) + count(AgentAccountStatus::NoSubscription);
    if signed_out == accounts.len() {
        counts.extend(facts([("reason", json!(ALL_SIGNED_OUT))]));
    }
    counts
}

impl Inner {
    pub(super) async fn resolve_for_spawn(
        self: &Arc<Self>,
        request: &SpawnRequest,
    ) -> Result<Option<ResolvedAccount>, AccountError> {
        let agent = &request.agent;
        let Some(support) = self.support(agent) else {
            return Ok(None);
        };
        let wanted = filled(request.override_account_id.as_deref());
        self.ensure_default_account(agent)?;
        if wanted.is_none() && !request.skips_usage_reads {
            self.read_before_ranking(agent).await?;
        }
        let ordered = self.ordered(agent)?;
        if let ([own], None) = (ordered.as_slice(), wanted)
            && own.kind == AgentAccountKind::Default
        {
            self.carry_conversation(&support, own, &ordered, request)
                .await;
            return Ok(Some(ResolvedAccount::own_login(own)));
        }
        let mut prepared = self.prepare_runnable(&support, &ordered, request).await?;
        if prepared.is_none() && self.recover_own_row(agent).await? {
            prepared = self
                .prepare_runnable(&support, &self.ordered(agent)?, request)
                .await?;
        }
        if prepared.is_some() {
            return Ok(prepared);
        }
        let mut known = facts([
            ("accounts", json!(ordered.len())),
            ("named", json!(wanted.is_some())),
        ]);
        known.extend(unresolved_status_facts(&self.accounts_of(agent)?));
        self.report(AccountProblem::SpawnAccountUnresolved, agent, known);
        let Some(own) = self.own_login_row(agent)? else {
            return Ok(None);
        };
        self.carry_conversation(&support, &own, &ordered, request)
            .await;
        Ok(Some(ResolvedAccount::own_login(&own)))
    }

    /// The first account of the request that can run, with its folder in step.
    async fn prepare_runnable(
        &self,
        support: &AgentAccountSupport,
        ordered: &[AgentAccount],
        request: &SpawnRequest,
    ) -> Result<Option<ResolvedAccount>, AccountError> {
        let agent = &request.agent;
        let is_ok = |account: &&AgentAccount| account.status == AgentAccountStatus::Ok;
        let stays = matches!(support, AgentAccountSupport::Folder(support) if support.conversations_stay_on_account);
        let of_conversation = match &request.conversation_account_id {
            Some(ran_on) if stays => self.accounts_of(agent)?.into_iter().find(|account| {
                is_ok(&account)
                    && match ran_on {
                        None => account.kind == AgentAccountKind::Default,
                        Some(ran_on) => account.id == *ran_on,
                    }
            }),
            _ => None,
        };
        let mut candidates: IndexMap<&str, &AgentAccount> = IndexMap::new();
        if let Some(wanted) = filled(request.override_account_id.as_deref()) {
            let named = ordered
                .iter()
                .filter(is_ok)
                .find(|account| account.id == wanted);
            candidates.extend(named.map(|account| (account.id.as_str(), account)));
        } else {
            let preferred = of_conversation
                .iter()
                .chain(top_account_with_room(ordered, self.now_seconds()))
                .chain(ordered.iter().filter(is_ok));
            candidates.extend(preferred.map(|account| (account.id.as_str(), account)));
        }
        for candidate in candidates.into_values() {
            if candidate.kind == AgentAccountKind::Folder {
                match self.refresh_folder(candidate).await {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(error) => {
                        let known = facts([
                            ("threw", json!(true)),
                            ("kind", json!(candidate.kind)),
                            ("reason", json!("folder-refresh-threw")),
                        ]);
                        self.report_error(
                            AccountProblem::SpawnAccountUnresolved,
                            agent,
                            known,
                            &error,
                        );
                        continue;
                    }
                }
            }
            let Some(env) = self.env_for(candidate, Some(support)) else {
                continue;
            };
            self.carry_conversation(support, candidate, ordered, request)
                .await;
            return Ok(Some(ResolvedAccount {
                id: candidate.id.clone(),
                agent: agent.clone(),
                kind: candidate.kind.clone(),
                env,
            }));
        }
        Ok(None)
    }

    /// Looks again at an own login that was set aside. True when it can run now.
    async fn recover_own_row(self: &Arc<Self>, agent: &str) -> Result<bool, AccountError> {
        let own = self.own_login_row(agent)?;
        let Some(own) = own.filter(|own| own.status == AgentAccountStatus::Replaced) else {
            return Ok(false);
        };
        if let Err(error) = self.check_home_identity(&own.id).await {
            let known = facts([
                ("threw", json!(true)),
                ("kind", json!("default")),
                ("reason", json!("own-home-check-threw")),
            ]);
            self.report_error(AccountProblem::SpawnAccountUnresolved, agent, known, &error);
        }
        let own = self.own_login_row(agent)?;
        Ok(own.is_some_and(|own| own.status == AgentAccountStatus::Ok))
    }

    /// Copies what a resume needs into the account's home. A start goes on without it.
    async fn carry_conversation(
        &self,
        support: &AgentAccountSupport,
        account: &AgentAccount,
        ordered: &[AgentAccount],
        request: &SpawnRequest,
    ) {
        let (Some(resume), AgentAccountSupport::Folder(support)) = (&request.resume, support)
        else {
            return;
        };
        let Some(carry) = &support.carry_conversation else {
            return;
        };
        let folder_of = |account: &AgentAccount| {
            let is_folder = account.kind == AgentAccountKind::Folder;
            account
                .folder_path
                .clone()
                .filter(|folder| is_folder && !folder.is_empty())
        };
        let default_home = (support.default_home)();
        let to_home = if account.kind == AgentAccountKind::Folder {
            folder_of(account)
        } else {
            Some(default_home.clone())
        };
        let Some(to_home) = to_home.filter(|home| !home.is_empty()) else {
            return;
        };
        let mut homes = vec![default_home.clone()];
        homes.extend(ordered.iter().filter_map(folder_of));
        let carried = carry(ConversationCarryInput {
            agent_session_id: resume.agent_session_id.clone(),
            cwd: resume.cwd.clone(),
            default_home,
            to_home,
            homes,
        });
        if let Err(error) = carried.await {
            tracing::warn!("[ACCOUNTS] Could not carry a resumed conversation's files: {error}");
        }
    }
}

/// The account a conversation ran on, from the session records of its task as (agent session, account). See
/// [`SpawnRequest::conversation_account_id`].
#[must_use]
pub fn conversation_account_of<'records>(
    records: impl IntoIterator<Item = (Option<&'records str>, Option<&'records str>)>,
    agent_session_id: Option<&str>,
    is_resuming: bool,
) -> Option<Option<String>> {
    let wanted = filled(agent_session_id).filter(|_| is_resuming)?;
    let mut records = records.into_iter();
    let account = records.find(|(session, _)| *session == Some(wanted));
    Some(account.and_then(|(_, account)| account.map(str::to_owned)))
}

/// Whether a resume runs on the account its conversation ran on.
#[must_use]
pub fn resume_account_match(
    conversation_account_id: Option<Option<&str>>,
    resolved: Option<&ResolvedAccount>,
) -> ResumeAccountMatch {
    let (Some(ran_on), Some(resolved)) = (conversation_account_id, resolved) else {
        return ResumeAccountMatch::None;
    };
    let is_same = match ran_on {
        None => resolved.kind == AgentAccountKind::Default,
        Some(ran_on) => resolved.id == ran_on,
    };
    if is_same {
        ResumeAccountMatch::Same
    } else {
        ResumeAccountMatch::Changed
    }
}

/// Marks the account of a session whose output says that nobody is signed in.
///
/// # Errors
/// When the database fails.
pub fn note_launch_not_signed_in(
    service: Option<&AccountService>,
    output_class: Option<&str>,
    account_id: Option<&str>,
) -> Result<(), AccountError> {
    match (service, filled(account_id)) {
        (Some(service), Some(account_id)) if output_class == Some("login_required") => {
            service.note_session_not_signed_in(account_id)
        }
        _ => Ok(()),
    }
}

fn report_resolve_failure(service: &AccountService, agent: &str, error: &AccountError) {
    let known = facts([("threw", json!(true)), ("reason", json!("resolve-threw"))]);
    let problem = AccountProblem::SpawnAccountUnresolved;
    service.0.report_error(problem, agent, known, error);
}

/// The account a session starts on, or `None` for the app's own environment. A failure is reported and never stops
/// the start. It begins when it is first waited for.
pub async fn resolve_spawn_account(
    service: Option<&AccountService>,
    request: SpawnRequest,
) -> Option<ResolvedAccount> {
    let service = service?;
    let agent = request.agent.clone();
    match service.resolve_for_spawn(request).await {
        Ok(resolved) => resolved,
        Err(error) => {
            tracing::warn!("[ACCOUNTS] Could not resolve an account for the spawn: {error}");
            report_resolve_failure(service, &agent, &error);
            None
        }
    }
}

/// The account of a run in the background, such as one that answers a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundRunAccount {
    pub id: String,
    pub env: Environment,
}

/// The account a background run of the CLI at `cli_path` starts on, by the usage as it is known. `None` for the
/// app's own environment. It begins when it is first waited for.
pub async fn resolve_background_run_account(
    service: Option<&AccountService>,
    agent: &str,
    cli_path: &str,
) -> Option<BackgroundRunAccount> {
    let service = service?;
    if !matches!(
        service.support(agent).as_deref(),
        Some(AgentAccountSupport::Folder(_))
    ) || service.runs_where_homes_do_not_reach(agent, cli_path).await
    {
        return None;
    }
    let request = SpawnRequest {
        agent: agent.to_owned(),
        skips_usage_reads: true,
        ..SpawnRequest::default()
    };
    match service.resolve_for_spawn(request).await {
        Ok(resolved) => resolved.map(|account| BackgroundRunAccount {
            id: account.id,
            env: account.env,
        }),
        Err(error) => {
            let caught = caught_of(&error);
            let name = caught.error().name.as_deref().unwrap_or("unknown");
            tracing::warn!("[ACCOUNTS] Could not pick an account for a background run: {name}");
            report_resolve_failure(service, agent, &error);
            None
        }
    }
}
