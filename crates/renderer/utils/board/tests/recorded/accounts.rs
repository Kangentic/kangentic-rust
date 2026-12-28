use kangentic_shared_types::AgentAccountsCard;
use kangentic_ui_utils_board::account_cards::*;
use kangentic_ui_utils_board::agent_display_name::*;

use crate::check;

fn agents(cards: Vec<&AgentAccountsCard>) -> Vec<&str> {
    cards.into_iter().map(|card| card.agent.as_str()).collect()
}

#[test]
fn account_cards() {
    check("has-own-accounts-card", |case| {
        has_own_accounts_card(&case.argument(0))
    });
    check("is-own-login-removable", |case| {
        is_own_login_removable(&case.argument(0), &case.argument(1))
    });
    check("partition-account-cards", |case| {
        let cards: Vec<AgentAccountsCard> = case.argument(0);
        let (own, more) = partition_account_cards(&cards);
        [agents(own), agents(more)]
            .map(|names| names.into_iter().map(str::to_owned).collect::<Vec<_>>())
    });
    check("account-switching-cards", |case| {
        let cards: Vec<AgentAccountsCard> = case.argument(0);
        agents(account_switching_cards(&cards))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    check("is-account-order-editable", |case| {
        is_account_order_editable(&case.argument(0), &case.argument(1))
    });
}

#[test]
fn agent_names() {
    check("agent-names", |case| {
        let agent: Option<String> = case.argument(0);
        let agent = agent.as_deref();
        (
            agent_display_name(agent),
            agent_short_name(agent),
            agent_install_url(agent),
            agent_login_command(agent),
        )
    });
    check("recommended-agent-order", |_| RECOMMENDED_AGENT_ORDER);
}
