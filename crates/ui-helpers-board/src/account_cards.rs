//! Which agents get a card of their own on the Accounts tab, and what each card offers.

use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountOrderMode, AgentAccountsCard, OrUnknown,
};

/// Whether the agent has anything to show or change, so its card stands on its own and not under More agents.
#[must_use]
pub fn has_own_accounts_card(card: &AgentAccountsCard) -> bool {
    has_own_card_with(card, card.accounts.len())
}

fn has_own_card_with(card: &AgentAccountsCard, accounts: usize) -> bool {
    accounts > 1 || card.reports_usage || !card.overrides.is_empty() || card.unsupported_target
}

/// Whether the agent's own login can be taken off the list: never the only account, and not where the card
/// would lose its rows.
#[must_use]
pub fn is_own_login_removable(card: &AgentAccountsCard, account: &AgentAccount) -> bool {
    if account.kind != AgentAccountKind::Default || card.accounts.len() < 2 {
        return false;
    }
    let left = card.accounts.iter().filter(|other| other.id != account.id);
    has_own_card_with(card, left.count())
}

/// The cards of their own, then the agents for More agents, both in list order.
#[must_use]
pub fn partition_account_cards(
    cards: &[AgentAccountsCard],
) -> (Vec<&AgentAccountsCard>, Vec<&AgentAccountsCard>) {
    cards.iter().partition(|card| has_own_accounts_card(card))
}

/// The agents that can switch accounts. They report usage and have two or more.
#[must_use]
pub fn account_switching_cards(cards: &[AgentAccountsCard]) -> Vec<&AgentAccountsCard> {
    cards
        .iter()
        .filter(|card| card.reports_usage && card.accounts.len() > 1)
        .collect()
}

/// Whether the user may drag the accounts into another order.
#[must_use]
pub fn is_account_order_editable(
    card: &AgentAccountsCard,
    order_mode: &OrUnknown<AgentAccountOrderMode>,
) -> bool {
    card.accounts.len() > 1 && (*order_mode == AgentAccountOrderMode::Manual || !card.reports_usage)
}
