//! The messages of Settings > Accounts, asked of the running core. What is expected is what `accounts.ts` does with the
//! same rows, on a computer that has none of the agents.

use kangentic_artifact_viewer::bridge::messages::accounts;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{AgentAccountInsert, AgentAccountRepository};
use kangentic_shared_types::AgentAccount;

use super::*;

impl Desktop {
    async fn add_account(&self, email: &str) -> AgentAccount {
        let folder = self.guard.data_dir().join("accounts").join(email);
        std::fs::create_dir_all(&folder).unwrap();
        let input = json!({ "agent": "claude", "kind": "folder", "folderPath": folder, "keyFilePath": null,
            "keyNames": null, "email": email, "orgId": null, "plan": "max", "status": null });
        let input: AgentAccountInsert = serde_json::from_value(input).unwrap();
        let insert = move |desk: &Desk| {
            let global = desk.databases.global()?;
            Ok(AgentAccountRepository::new(&*global, &SystemStamps).insert(&input)?)
        };
        self.desk.ask(insert).await.unwrap()
    }

    /// The accounts in the database, in their order.
    async fn saved_accounts(&self) -> Vec<AgentAccount> {
        let list = |desk: &Desk| {
            let global = desk.databases.global()?;
            Ok(AgentAccountRepository::new(&*global, &SystemStamps).list()?)
        };
        self.desk.ask(list).await.unwrap()
    }
}

fn emails(accounts: &[AgentAccount]) -> Vec<&str> {
    let shown = accounts
        .iter()
        .filter(|account| account.hidden_at.as_ref().is_none_or(Option::is_none));
    shown.filter_map(|account| account.email.as_deref()).collect()
}

#[tokio::test]
async fn accounts_are_listed_put_in_order_picked_and_removed() {
    let desktop = start();
    let one = desktop.add_account("one@example.com").await;
    let two = desktop.add_account("two@example.com").await;

    // The tab shows a card only for an agent whose program is found, and the core finds none.
    let listed = desktop.send::<accounts::List>(json!({})).await.unwrap();
    assert!(listed.cards.is_empty());
    assert_eq!(
        emails(&desktop.saved_accounts().await),
        ["one@example.com", "two@example.com"]
    );

    // A page may change nothing but the order: each push is told to every window.
    let manual = json!({ "config": { "agent": { "accounts": { "orderMode": "manual" } } } });
    let save = async { _ = desktop.send::<config::Set>(manual).await.unwrap() };
    let is_changed = |push: &SentPush| push.read::<accounts::OnChanged>().is_some();
    desktop.heard(save, is_changed).await;

    let order = json!({ "agent": "claude", "orderedIds": [two.id, one.id] });
    let reorder = async { desktop.send::<accounts::Reorder>(order).await.unwrap() };
    desktop.heard(reorder, is_changed).await;
    assert_eq!(
        emails(&desktop.saved_accounts().await),
        ["two@example.com", "one@example.com"]
    );

    let asked = json!({ "accountId": one.id });
    let switched = desktop.send::<accounts::SwitchTo>(asked).await.unwrap();
    assert!(switched.ok);
    assert_eq!(switched.agent.as_deref(), Some("claude"));
    assert_eq!(
        (
            switched.moved.get(),
            switched.pending.get(),
            switched.failed.get()
        ),
        (0.0, 0.0, 0.0)
    );
    let nobody = json!({ "accountId": "nobody" });
    assert!(!desktop.send::<accounts::SwitchTo>(nobody).await.unwrap().ok);

    let asked = json!({ "accountId": two.id });
    assert!(desktop.send::<accounts::Remove>(asked.clone()).await.unwrap());
    assert!(!emails(&desktop.saved_accounts().await).contains(&"two@example.com"));
    assert!(!desktop.send::<accounts::Remove>(asked).await.unwrap());
    desktop.desk.finish().await;
}

#[tokio::test]
async fn a_sign_in_without_the_agents_program_leaves_no_account_behind() {
    let desktop = start();
    let before = desktop.saved_accounts().await.len();
    let asked = json!({ "request": { "agent": "claude" } });
    let started = desktop.send::<accounts::StartLogin>(asked).await.unwrap();
    let started = serde_json::to_value(started).unwrap();
    assert_eq!(
        (&started["ok"], &started["reason"]),
        (&json!(false), &json!("no-cli")),
        "{started}"
    );
    assert_eq!(emails(&desktop.saved_accounts().await).len(), before);

    let refused = desktop
        .send::<accounts::AddKeyFile>(json!({ "agent": "claude" }))
        .await;
    let refused = refused.unwrap_err().message;
    assert!(refused.contains("no window"), "{refused}");
    desktop.desk.finish().await;
}
