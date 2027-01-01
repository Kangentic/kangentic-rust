//! The accounts, as the start of an agent asks for them.

use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::outside::Later;
use kangentic_shared_types::{AgentAccountKind, ResumeAccountMatch, SessionRecord};
use kangentic_transition_engine::transition_engine::{
    LaunchAgent, ResolvedAccount as StartAccount, ResumedConversation, StartAccounts,
};

use crate::homes::env::build_session_env;
use crate::report::caught_of;
use crate::service::background_stop::stop_background_session_on_account;
use crate::service::{
    AccountService, ResolvedAccount, SpawnRequest, SpawnResume, conversation_account_of,
    resolve_spawn_account, resume_account_match,
};

/// What an agent's `stopBackgroundSession` is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundStop {
    pub agent: String,
    pub agent_session_id: String,
    pub cli_path: String,
    /// `None` is the app's own.
    pub env: Option<Environment>,
}

/// Asks an agent to stop a session that it keeps in the background.
pub type StopOnAgent = dyn Fn(BackgroundStop) -> Later<Result<bool, AnyError>> + Send + Sync;

/// `getAccountServiceIfReady`: the app's one service, once it is made. Whoever asks for it is made before it, and until
/// then every agent starts on its own login.
pub type AccountsOfApp = Arc<OnceLock<AccountService>>;

/// The accounts of the app, for every start.
#[derive(Clone)]
pub struct SpawnAccounts {
    pub service: AccountsOfApp,
    pub stop: Arc<StopOnAgent>,
}

fn of_start(account: ResolvedAccount) -> StartAccount {
    StartAccount {
        id: account.id,
        agent: account.agent,
        // An account of a kind that is not known has no environment, so the service never gives one.
        kind: account.kind.known().unwrap_or(AgentAccountKind::Default),
        env: account.env,
    }
}

fn of_service(account: &StartAccount) -> ResolvedAccount {
    ResolvedAccount {
        id: account.id.clone(),
        agent: account.agent.clone(),
        kind: account.kind.into(),
        env: account.env.clone(),
    }
}

impl StartAccounts for SpawnAccounts {
    fn resolve<'a>(
        &'a self,
        agent_name: &'a str,
        chosen: Option<&'a str>,
        conversation: Option<Option<&'a str>>,
        resume: Option<ResumedConversation<'a>>,
    ) -> LocalBoxFuture<'a, Option<StartAccount>> {
        let request = SpawnRequest {
            agent: agent_name.to_owned(),
            override_account_id: chosen.map(str::to_owned),
            conversation_account_id: conversation.map(|account| account.map(str::to_owned)),
            resume: resume.map(|resume| SpawnResume {
                agent_session_id: resume.agent_session_id.to_owned(),
                cwd: resume.cwd.to_owned(),
            }),
            skips_usage_reads: false,
        };
        Box::pin(async move {
            resolve_spawn_account(self.service.get(), request)
                .await
                .map(of_start)
        })
    }

    fn conversation_account(
        &self,
        records: &[SessionRecord],
        agent_session_id: Option<&str>,
        is_resume: bool,
    ) -> Option<Option<String>> {
        let records = records.iter().map(|record| {
            let account = record.account_id.as_ref().and_then(Option::as_deref);
            (record.agent_session_id.as_deref(), account)
        });
        conversation_account_of(records, agent_session_id, is_resume)
    }

    fn resume_match(
        &self,
        conversation: Option<Option<&str>>,
        account: Option<&StartAccount>,
    ) -> ResumeAccountMatch {
        resume_account_match(conversation, account.map(of_service).as_ref())
    }

    fn session_env(
        &self,
        agent_env: Option<Environment>,
        account: Option<&StartAccount>,
    ) -> Option<Environment> {
        build_session_env(agent_env, account.map(|account| &account.env))
    }

    fn stop_background_session(
        &self,
        agent: &Rc<dyn LaunchAgent>,
        agent_session_id: &str,
        cli_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Caught>> {
        if !agent.stops_background_sessions() {
            return Box::pin(async { Ok(false) });
        }
        let accounts = self.clone();
        let asked = BackgroundStop {
            agent: agent.name().to_owned(),
            agent_session_id: agent_session_id.to_owned(),
            cli_path: cli_path.to_owned(),
            env: None,
        };
        Box::pin(async move {
            let stop = |env: Option<&Environment>| {
                (accounts.stop)(BackgroundStop {
                    env: env.cloned(),
                    ..asked.clone()
                })
            };
            stop_background_session_on_account(accounts.service.get(), &asked.agent, None, &stop)
                .await
                .map_err(|error| caught_of(&error))
        })
    }
}
