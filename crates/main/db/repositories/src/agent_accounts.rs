//! The accounts agents sign in with (`agent-account-repository.ts`), in the global database.

use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_domain::agent::{account_display_name, is_hidden_account};
use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountStatus, OrUnknown, RateLimitWindow,
};
use rusqlite::{Params, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{RepositoryError, Result, as_json};
use crate::js::parse_json;
use crate::outside::GlobalDatabase;
use crate::sql::{Row, all, at, column, first, from_row, run};

/// An account to add. A missing status is `ok`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountInsert {
    pub agent: String,
    pub kind: AgentAccountKind,
    pub folder_path: Option<String>,
    pub key_file_path: Option<String>,
    pub key_names: Option<Vec<String>>,
    pub email: Option<String>,
    pub org_id: Option<String>,
    pub plan: Option<String>,
    pub status: Option<AgentAccountStatus>,
}

/// Who an account is signed in as.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccountIdentityUpdate {
    pub email: Option<String>,
    pub org_id: Option<String>,
    pub plan: Option<String>,
    pub status: AgentAccountStatus,
}

/// Where an account's usage was read: by asking for it, or from a session that ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountUsageSource {
    Idle,
    Live,
}

impl AccountUsageSource {
    /// A session's reading never takes the place of one that was asked for.
    const fn set(self) -> &'static str {
        match self {
            Self::Idle => ", usage_source = 'idle'",
            Self::Live => {
                ", usage_source = CASE WHEN usage_source IS NULL AND last_usage_at IS NULL THEN 'live' ELSE usage_source END"
            }
        }
    }
}

fn json_list<T: DeserializeOwned>(text: Option<&str>) -> Option<Vec<T>> {
    parse_json(text?).ok()
}

fn read(row: &Row<'_>) -> rusqlite::Result<AgentAccount> {
    let refused_at: Option<String> = column(row, "refused_at")?;
    let status: OrUnknown<AgentAccountStatus> = column(row, "status")?;
    let is_refused = refused_at.as_ref().is_some_and(|time| !time.is_empty());
    let list = |name| column::<Option<String>>(row, name);
    let absent: Vec<Value> = json_list(list("absent_windows_json")?.as_deref()).unwrap_or_default();
    from_row!(row => AgentAccount {
        id, agent, kind, folder_path, key_file_path, email, org_id, plan, position, history_private,
        last_usage_at, created_at;
        key_names: json_list(list("key_names")?.as_deref()).unwrap_or_default(),
        status: if is_refused && status == AgentAccountStatus::Ok {
            AgentAccountStatus::NoSubscription.into()
        } else {
            status
        },
        last_usage: json_list(list("last_usage_json")?.as_deref()),
        absent_window_ids: absent
            .iter()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect(),
        refused_at,
        refusal_text: column(row, "refused_text")?,
        hidden_at: Some(column(row, "hidden_at")?),
    })
}

pub struct AgentAccountRepository<'a> {
    database: &'a dyn GlobalDatabase,
    stamps: &'a dyn Stamps,
}

impl<'a> AgentAccountRepository<'a> {
    #[must_use]
    pub fn new(database: &'a dyn GlobalDatabase, stamps: &'a dyn Stamps) -> Self {
        Self { database, stamps }
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list(&self) -> Result<Vec<AgentAccount>> {
        let sql = "SELECT * FROM agent_accounts ORDER BY agent ASC, position ASC";
        Ok(all(self.database.connection()?, sql, [], read)?)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn list_for_agent(&self, agent: &str) -> Result<Vec<AgentAccount>> {
        let sql = "SELECT * FROM agent_accounts WHERE agent = ? ORDER BY position ASC";
        Ok(all(self.database.connection()?, sql, [agent], read)?)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<AgentAccount>> {
        let sql = "SELECT * FROM agent_accounts WHERE id = ?";
        Ok(first(self.database.connection()?, sql, [id], read)?)
    }

    /// Adds an account after the agent's others.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn insert(&self, input: &AgentAccountInsert) -> Result<AgentAccount> {
        let connection = self.database.connection()?;
        let id = self.stamps.new_id();
        run(
            connection,
            "INSERT INTO agent_accounts (id, agent, kind, folder_path, key_file_path, key_names, email, org_id, plan, status, history_private, created_at, position)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, (SELECT COALESCE(MAX(position), 0) + 1 FROM agent_accounts WHERE agent = ?2))",
            params![
                id,
                input.agent,
                input.kind.as_str(),
                input.folder_path,
                input.key_file_path,
                as_json(&input.key_names.as_deref().unwrap_or_default())?,
                input.email,
                input.org_id,
                input.plan,
                input.status.unwrap_or(AgentAccountStatus::Ok).as_str(),
                self.stamps.now(),
            ],
        )?;
        self.get_by_id(&id)?
            .ok_or_else(|| RepositoryError::Failed(format!("Account {id} was not saved")))
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn update_identity(&self, id: &str, identity: &AgentAccountIdentityUpdate) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET email = ?, org_id = ?, plan = ?, status = ? WHERE id = ?",
            (
                &identity.email,
                &identity.org_id,
                &identity.plan,
                identity.status.as_str(),
                id,
            ),
        )
    }

    /// Points an account of the kind `folder` at another folder.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_folder_path(&self, id: &str, folder_path: &str) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET folder_path = ? WHERE id = ? AND kind = 'folder'",
            [folder_path, id],
        )
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn clear_usage(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET last_usage_json = NULL, last_usage_at = NULL, absent_windows_json = NULL, usage_source = NULL WHERE id = ?",
            [id],
        )
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn update_status(&self, id: &str, status: AgentAccountStatus) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET status = ? WHERE id = ?",
            [status.as_str(), id],
        )
    }

    /// Records that the agent's service turned the account down. The first time stays.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_refusal(&self, id: &str, refused_at: &str, text: Option<&str>) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET refused_at = COALESCE(refused_at, ?), refused_text = COALESCE(?, refused_text) WHERE id = ?",
            (refused_at, text, id),
        )
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn clear_refusal(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET refused_at = NULL, refused_text = NULL WHERE id = ?",
            [id],
        )
    }

    /// The account the owner picked for an agent.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn picked_for(&self, agent: &str) -> Result<Option<String>> {
        let sql = "SELECT id FROM agent_accounts WHERE agent = ? AND picked_at IS NOT NULL ORDER BY picked_at DESC LIMIT 1";
        Ok(first(self.database.connection()?, sql, [agent], |row| {
            at(row, 0)
        })?)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_pick(&self, agent: &str, id: &str) -> Result<()> {
        write_transaction(self.database.connection()?, |_| {
            self.clear_pick(agent)?;
            self.change(
                "UPDATE agent_accounts SET picked_at = ? WHERE id = ? AND agent = ?",
                [&self.stamps.now(), id, agent],
            )
        })
    }

    /// Answers whether an account was picked.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn clear_pick(&self, agent: &str) -> Result<bool> {
        let sql =
            "UPDATE agent_accounts SET picked_at = NULL WHERE agent = ? AND picked_at IS NOT NULL";
        Ok(run(self.database.connection()?, sql, [agent])? > 0)
    }

    /// Answers whether an account of any agent was picked.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn clear_all_picks(&self) -> Result<bool> {
        let sql = "UPDATE agent_accounts SET picked_at = NULL WHERE picked_at IS NOT NULL";
        Ok(run(self.database.connection()?, sql, [])? > 0)
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn set_history_private(&self, id: &str, history_private: bool) -> Result<()> {
        self.change(
            "UPDATE agent_accounts SET history_private = ? WHERE id = ?",
            (history_private, id),
        )
    }

    /// Stores how much of its limits an account has used. `absent_window_ids` are the limits it does not have,
    /// and `None` leaves the stored ones.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn update_usage(
        &self,
        id: &str,
        windows: &[RateLimitWindow],
        absent_window_ids: Option<&[String]>,
        source: Option<AccountUsageSource>,
    ) -> Result<()> {
        let (windows, now) = (as_json(&windows)?, self.stamps.now());
        let source = source.map_or("", AccountUsageSource::set);
        match absent_window_ids {
            None => self.change(
                &format!(
                    "UPDATE agent_accounts SET last_usage_json = ?, last_usage_at = ?{source} WHERE id = ?"
                ),
                [&windows, &now, id],
            ),
            Some(absent) => self.change(
                &format!(
                    "UPDATE agent_accounts SET last_usage_json = ?, last_usage_at = ?, absent_windows_json = ?{source} WHERE id = ?"
                ),
                [&windows, &now, &as_json(&absent)?, id],
            ),
        }
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn usage_source_of(&self, id: &str) -> Result<Option<AccountUsageSource>> {
        let sql = "SELECT usage_source FROM agent_accounts WHERE id = ?";
        let source: Option<Option<String>> =
            first(self.database.connection()?, sql, [id], |row| at(row, 0))?;
        Ok(match source.flatten().as_deref() {
            Some("idle") => Some(AccountUsageSource::Idle),
            Some("live") => Some(AccountUsageSource::Live),
            _ => None,
        })
    }

    /// Numbers an agent's accounts from 1. Those not in `ordered_ids` keep their order, after the others.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn reorder(&self, agent: &str, ordered_ids: &[String]) -> Result<()> {
        let current: Vec<String> = self
            .list_for_agent(agent)?
            .into_iter()
            .map(|account| account.id)
            .collect();
        let known: HashSet<&String> = current.iter().collect();
        let listed = ordered_ids.iter().filter(|id| known.contains(id));
        let order: IndexSet<&String> = listed.chain(&current).collect();
        write_transaction(self.database.connection()?, |connection| {
            let sql = "UPDATE agent_accounts SET position = ? WHERE id = ? AND agent = ?";
            for (position, id) in (1_i64..).zip(order) {
                run(connection, sql, (position, id, agent))?;
            }
            Ok::<_, RepositoryError>(())
        })
    }

    /// Deletes an account. Its name stays, for the sessions that ran with it.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        let Some(account) = self.get_by_id(id)? else {
            return Ok(());
        };
        write_transaction(self.database.connection()?, |_| {
            self.keep_removed_name(&account, &self.stamps.now())?;
            self.change("DELETE FROM agent_accounts WHERE id = ?", [id])?;
            self.reorder(&account.agent, &[])
        })
    }

    /// Takes the agent's own sign-in off the list. It cannot be deleted, because the agent keeps it.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn hide(&self, id: &str) -> Result<()> {
        let account = self.get_by_id(id)?;
        let Some(account) = account.filter(|account| {
            account.kind == AgentAccountKind::Default && !is_hidden_account(account)
        }) else {
            return Ok(());
        };
        let hidden_at = self.stamps.now();
        write_transaction(self.database.connection()?, |_| {
            self.keep_removed_name(&account, &hidden_at)?;
            self.change(
                "UPDATE agent_accounts SET hidden_at = ?, picked_at = NULL WHERE id = ?",
                [&hidden_at, id],
            )
        })
    }

    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn reveal(&self, id: &str) -> Result<()> {
        if !self
            .get_by_id(id)?
            .is_some_and(|account| is_hidden_account(&account))
        {
            return Ok(());
        }
        write_transaction(self.database.connection()?, |_| {
            self.change(
                "UPDATE agent_accounts SET hidden_at = NULL WHERE id = ?",
                [id],
            )?;
            self.change("DELETE FROM removed_agent_accounts WHERE id = ?", [id])
        })
    }

    /// The names of deleted and hidden accounts, by id.
    ///
    /// # Errors
    /// When the database does not open, or `SQLite` fails.
    pub fn removed_names(&self) -> Result<IndexMap<String, String>> {
        let sql = "SELECT id, name FROM removed_agent_accounts";
        let names = all(self.database.connection()?, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?))
        })?;
        Ok(names.into_iter().collect())
    }

    fn keep_removed_name(&self, account: &AgentAccount, removed_at: &str) -> Result<()> {
        let Some(name) = account_display_name(account).filter(|name| !name.is_empty()) else {
            return Ok(());
        };
        self.change(
            "INSERT OR REPLACE INTO removed_agent_accounts (id, agent, name, removed_at) VALUES (?, ?, ?, ?)",
            [&account.id, &account.agent, name, removed_at],
        )
    }

    fn change(&self, sql: &str, values: impl Params) -> Result<()> {
        run(self.database.connection()?, sql, values)?;
        Ok(())
    }
}
