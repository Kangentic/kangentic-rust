//! Which accounts of an agent have a card, and what it offers, beside what the original answers.

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::AgentAccountsCard;
use kangentic_ui_settings_tabs::accounts_tab::account_cards::*;
use serde::Serialize;

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}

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
