//! The cards of the settings page.

use std::sync::Arc;

use futures_util::future::join_all;
use kangentic_agent_common::shared::child_env::{Environment, variable};
use kangentic_agent_launch::accounts::{AgentAccountSupport, sessions_can_move};
use kangentic_shared_domain::agent::ListedAgent;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentAccountOverride, AgentAccountOverrideSource, AgentAccountsCard, AgentAccountsCardKind,
    AgentAccountsList,
};

use super::{AccountAdapter, Inner, after_caller, host_answer};
use crate::error::AccountError;
use crate::moves::order::top_account_with_room;
use crate::report::caught_of;

impl Inner {
    fn card_for(
        &self,
        adapter: &AccountAdapter,
        support: &AgentAccountSupport,
        unsupported_target: bool,
        environment: &Environment,
    ) -> Result<AgentAccountsCard, AccountError> {
        let accounts = self.ordered(&adapter.name)?;
        let active = top_account_with_room(&accounts, self.now_seconds());
        let (base, kind, sign_in_is_interactive) = match support {
            AgentAccountSupport::Folder(support) => (
                &support.base,
                AgentAccountsCardKind::Folder,
                support.login_is_interactive,
            ),
            AgentAccountSupport::KeyFile(support) => {
                (&support.base, AgentAccountsCardKind::KeyFile, false)
            }
        };
        let is_set = |name: &&String| {
            variable(environment, name, self.platform)
                .is_some_and(|value| !js::trim(value).is_empty())
        };
        Ok(AgentAccountsCard {
            agent: adapter.name.clone(),
            kind: Some(kind),
            active_account_id: active.map(|account| account.id.clone()),
            reports_usage: adapter.reports_usage(),
            usage_windows: base.usage_windows.clone().unwrap_or_default(),
            sign_in_is_interactive,
            switch_moves_sessions: sessions_can_move(Some(support)) == Some(true),
            overrides: base
                .overriding_credential_env_vars
                .iter()
                .filter(is_set)
                .map(|name| AgentAccountOverride {
                    variable: name.clone(),
                    source: AgentAccountOverrideSource::Environment,
                })
                .collect(),
            unsupported_target,
            accounts,
        })
    }

    fn saved_listed_agents(&self) -> Option<Vec<ListedAgent>> {
        let saved = self.state().listed_agents.clone();
        saved.unwrap_or_else(|| {
            let read = self.host.read_listed_agents();
            self.state().listed_agents = Some(read.clone());
            read
        })
    }

    fn remember_listed_agents(&self, cards: &[AgentAccountsCard]) {
        let listed: Vec<ListedAgent> = cards
            .iter()
            .map(|card| ListedAgent {
                agent: card.agent.clone(),
                unsupported_target: card.unsupported_target,
            })
            .collect();
        if self.saved_listed_agents().as_ref() != Some(&listed)
            && self.host.save_listed_agents(&listed)
        {
            self.state().listed_agents = Some(Some(listed));
        }
    }

    pub(super) async fn list_for_tab(self: &Arc<Self>) -> Result<AgentAccountsList, AccountError> {
        let removed_names = self.rows(|rows| rows.removed_names())?;
        if self.state().tab_checked {
            return Ok(AgentAccountsList {
                cards: self.cards().await?,
                checked: true,
                removed_names,
            });
        }
        let is_checking = std::mem::replace(&mut self.state().is_tab_checking, true);
        if !is_checking {
            let inner = Arc::clone(self);
            drop(self.begin(async move { inner.check_for_tab().await }));
        }
        Ok(AgentAccountsList {
            cards: self.saved_cards()?,
            checked: false,
            removed_names,
        })
    }

    async fn check_for_tab(&self) {
        let checked = self.cards().await;
        after_caller().await;
        {
            let mut state = self.state();
            state.is_tab_checking = false;
            state.tab_checked = checked.is_ok();
        }
        match checked {
            Ok(_) => self.changed(),
            Err(error) => self.report_failure(&caught_of(&error), "tab_list_check"),
        }
    }

    /// The cards of the agents the list showed last time.
    fn saved_cards(&self) -> Result<Vec<AgentAccountsCard>, AccountError> {
        let environment = self.host.environment();
        let mut cards = Vec::new();
        for listed in self.saved_listed_agents().unwrap_or_default() {
            let Some(adapter) = self.host.adapter(&listed.agent) else {
                continue;
            };
            let Some(support) = adapter.support.clone() else {
                continue;
            };
            if !self.accounts_of(&listed.agent)?.is_empty() {
                cards.push(self.card_for(
                    &adapter,
                    &support,
                    listed.unsupported_target,
                    &environment,
                )?);
            }
        }
        Ok(cards)
    }

    pub(super) async fn cards(&self) -> Result<Vec<AgentAccountsCard>, AccountError> {
        let environment = self.host.environment();
        let mut adapters = self.host.adapters();
        adapters.retain(|adapter| adapter.support.is_some());
        // For each agent whose CLI is there, whether that runs where the account folders do not reach.
        let targets = join_all(adapters.iter().map(|adapter| async {
            let cli_path = host_answer(self.host.listed_cli_path(&adapter.name))
                .await
                .ok()
                .flatten();
            let cli_path = cli_path.filter(|path| !path.is_empty())?;
            Some(
                self.uses_remote_target(&adapter.name, Some(&cli_path))
                    .await,
            )
        }))
        .await;
        let mut cards = Vec::new();
        for (adapter, target) in adapters.iter().zip(targets) {
            let (Some(support), Some(is_remote)) = (&adapter.support, target) else {
                continue;
            };
            self.ensure_default_account(&adapter.name)?;
            cards.push(self.card_for(adapter, support, is_remote, &environment)?);
        }
        self.remember_listed_agents(&cards);
        Ok(cards)
    }
}
