//! Adding an account, and what a sign-in that ended means for the list.

use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_shared_types::{AgentAccount, AgentAccountKind, AgentAccountStatus};

use super::identity::{IdentityRead, status_for};
use super::{Inner, new_row};
use crate::error::AccountError;
use crate::homes::key_file::read_key_file;
use crate::login::AccountLoginCommand;
use crate::login::identity::{
    LoginIdentity, NO_LOGIN, filled, is_signed_in, login_from_read, login_of, prefer_signed_in,
    same_login,
};
use crate::words::words;

words! {
    /// Why a file of keys is not added.
    pub enum AddKeyFileRefusal {
        Unsupported = "unsupported",
        Unreadable = "unreadable",
        NoKeys = "no-keys",
        Duplicate = "duplicate",
    }
}

/// What a sign-in left on the list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SignInEnd {
    /// The account that is signed in to now. `None` when its row is gone.
    pub account: Option<AgentAccount>,
    /// The other row that has this login already.
    pub duplicate_of: Option<AgentAccount>,
}

impl Inner {
    pub(super) async fn login_command(
        &self,
        account_id: &str,
    ) -> Result<Option<AccountLoginCommand>, AccountError> {
        let Some(account) = self.account(account_id)? else {
            return Ok(None);
        };
        // `None` signs in to the agent's own home.
        let folder = if account.kind == AgentAccountKind::Default {
            None
        } else {
            let folder = filled(account.folder_path.as_deref());
            let Some(folder) = folder.filter(|_| account.kind == AgentAccountKind::Folder) else {
                return Ok(None);
            };
            Some(folder)
        };
        let support = self.support(&account.agent);
        let Some(AgentAccountSupport::Folder(support)) = support.as_deref() else {
            return Ok(None);
        };
        let Some(cli_path) = self.cli_path(&account.agent).await? else {
            return Ok(None);
        };
        if folder.is_none() && self.uses_remote_target(&account.agent, None).await {
            return Ok(None);
        }
        let mut args = support.login_args.clone();
        if let (Some(email), Some(email_args)) =
            (filled(account.email.as_deref()), &support.login_email_args)
        {
            args.extend(email_args(email));
        }
        let env = folder.map(|folder| (support.account_env)(folder, &(support.default_home)()));
        let home = || folder.map_or_else(|| (support.default_home)(), str::to_owned);
        Ok(Some(AccountLoginCommand {
            cli_path,
            args,
            env: env.unwrap_or_default(),
            cwd: support.login_is_interactive.then(home),
        }))
    }

    pub(super) async fn create_folder_account(
        &self,
        agent: &str,
    ) -> Result<Option<AgentAccount>, AccountError> {
        if !matches!(
            self.support(agent).as_deref(),
            Some(AgentAccountSupport::Folder(_))
        ) {
            return Ok(None);
        }
        self.ensure_default_account(agent)?;
        let mut row = new_row(agent, AgentAccountKind::Folder);
        row.folder_path = Some(self.reserve_folder(agent)?);
        row.status = Some(AgentAccountStatus::SignedOut);
        let account = self.rows(|rows| rows.insert(&row))?;
        self.state().being_signed_in.insert(account.id.clone());
        if let Err(error) = self.refresh_folder(&account).await {
            self.remove(&account.id)?;
            return Err(error);
        }
        self.account(&account.id)
    }

    pub(super) async fn complete_login(&self, account_id: &str) -> Result<SignInEnd, AccountError> {
        let is_new_row = self.state().being_signed_in.contains(account_id);
        let end = self.complete_login_read(account_id, is_new_row).await;
        self.state().being_signed_in.remove(account_id);
        end
    }

    async fn complete_login_read(
        &self,
        account_id: &str,
        is_new_row: bool,
    ) -> Result<SignInEnd, AccountError> {
        let Some(before) = self.account(account_id)? else {
            return Ok(SignInEnd::default());
        };
        *self
            .state()
            .sign_ins_ended
            .entry(before.agent.clone())
            .or_default() += 1;
        let never_signed_in =
            before.email.is_none() && before.status == AgentAccountStatus::SignedOut;
        if before.kind == AgentAccountKind::Folder && (is_new_row || never_signed_in) {
            return self.complete_new_row_login(before).await;
        }
        let account = self.refresh_identity(account_id).await?;
        let mut duplicate_of = None;
        if let Some(account) = account
            .as_ref()
            .filter(|account| account.status == AgentAccountStatus::Replaced)
            && let Some(home_login) = self.home_login_of(account).await
        {
            duplicate_of = self.accounts_of(&account.agent)?.into_iter().find(|other| {
                other.id != account.id
                    && other.status != AgentAccountStatus::Replaced
                    && same_login(&login_of(other), &home_login)
            });
        }
        Ok(SignInEnd {
            account,
            duplicate_of,
        })
    }

    /// Ends the first sign-in of a new row. A login another row has goes to that row, and the new one goes away.
    async fn complete_new_row_login(
        &self,
        before: AgentAccount,
    ) -> Result<SignInEnd, AccountError> {
        let signed_in_as = |row_id: &str| -> Result<SignInEnd, AccountError> {
            Ok(SignInEnd {
                account: self.account(row_id)?,
                duplicate_of: None,
            })
        };
        let IdentityRead::Answer {
            identity,
            is_linked,
        } = self.read_identity(&before).await?
        else {
            return signed_in_as(&before.id);
        };
        if !identity.signed_in {
            self.rows(|rows| rows.delete(&before.id))?;
            self.reveal_own_login_when_alone(&before.agent)?;
            self.changed();
            return Ok(SignInEnd::default());
        }
        let found = login_from_read(&identity);
        let mut named = self.other_row_naming(&before, &found)?;
        if let Some(own) = &named
            && own.kind == AgentAccountKind::Default
            && own.status != AgentAccountStatus::Replaced
            && !is_signed_in(own)
        {
            self.refresh_identity(&own.id).await?;
            named = self.other_row_naming(&before, &found)?;
        }
        if let Some(named) = named.as_ref().filter(|named| !is_signed_in(named)) {
            if let Some(folder) = filled(before.folder_path.as_deref())
                && named.kind == AgentAccountKind::Folder
            {
                // The row that named the login first gets the folder that holds it now.
                self.rows(|rows| rows.set_folder_path(&named.id, folder))?;
                self.rows(|rows| rows.delete(&before.id))?;
                let login = LoginIdentity {
                    org_id: found.org_id.or_else(|| named.org_id.clone()),
                    email: found.email,
                };
                let status = status_for(is_linked, &identity);
                self.take_found(&named.id, &login, identity.plan.as_ref(), status)?;
                self.changed();
                return signed_in_as(&named.id);
            }
            if named.kind == AgentAccountKind::Default {
                self.set_aside(&named.id, named.plan.as_ref(), &NO_LOGIN)?;
                self.apply_identity(&before.id, &identity, is_linked)
                    .await?;
                self.copy_refusal(named, &before.id)?;
                if named.status != AgentAccountStatus::Replaced {
                    self.repoint_sessions(&named.id, &before.id)?;
                }
                self.changed();
                return signed_in_as(&before.id);
            }
        }
        if let Some(named) = named {
            return self.end_as_duplicate(&before, named);
        }
        if let Some(own) = self.own_home_holding(&before.agent, &found).await? {
            let confirmed = self.refresh_identity(&own.id).await?;
            if let Some(confirmed) = confirmed
                && filled(confirmed.email.as_deref()).is_some()
                && same_login(&login_of(&confirmed), &found)
            {
                return self.end_as_duplicate(&before, confirmed);
            }
        }
        self.apply_identity(&before.id, &identity, is_linked)
            .await?;
        self.changed();
        signed_in_as(&before.id)
    }

    /// Takes the new row away, because `named` has its login.
    fn end_as_duplicate(
        &self,
        new_row: &AgentAccount,
        named: AgentAccount,
    ) -> Result<SignInEnd, AccountError> {
        self.rows(|rows| rows.delete(&new_row.id))?;
        self.reveal_if_hidden(&named, "was signed in through Add account")?;
        self.changed();
        let stored = self.account(&named.id)?;
        Ok(SignInEnd {
            account: None,
            duplicate_of: Some(stored.unwrap_or(named)),
        })
    }

    fn other_row_naming(
        &self,
        row: &AgentAccount,
        login: &LoginIdentity,
    ) -> Result<Option<AgentAccount>, AccountError> {
        let accounts = self.accounts_of(&row.agent)?;
        let others = accounts
            .iter()
            .filter(|other| other.id != row.id && same_login(&login_of(other), login));
        Ok(prefer_signed_in(others).cloned())
    }

    /// The row of the agent's own login, when nothing named that login yet and it is this one.
    async fn own_home_holding(
        &self,
        agent: &str,
        login: &LoginIdentity,
    ) -> Result<Option<AgentAccount>, AccountError> {
        let own = self.own_login_row(agent)?.filter(|own| {
            filled(own.email.as_deref()).is_none() && own.status != AgentAccountStatus::Replaced
        });
        let Some(own) = own else {
            return Ok(None);
        };
        let held = self.home_login_of(&own).await;
        Ok(held
            .is_some_and(|held| same_login(&held, login))
            .then_some(own))
    }

    pub(super) fn add_key_file_account(
        &self,
        agent: &str,
        key_file_path: &str,
    ) -> Result<Result<AgentAccount, AddKeyFileRefusal>, AccountError> {
        let support = self.support(agent);
        let Some(AgentAccountSupport::KeyFile(support)) = support.as_deref() else {
            return Ok(Err(AddKeyFileRefusal::Unsupported));
        };
        let Some(keys) = read_key_file(self.host.disk(), key_file_path, &support.key_env_vars)
        else {
            return Ok(Err(if self.is_readable_file(key_file_path) {
                AddKeyFileRefusal::NoKeys
            } else {
                AddKeyFileRefusal::Unreadable
            }));
        };
        let resolved = self.platform.resolve(&[key_file_path]);
        let accounts = self.accounts_of(agent)?;
        let mut files = accounts
            .iter()
            .filter_map(|account| filled(account.key_file_path.as_deref()));
        if files.any(|file| self.platform.resolve(&[file]) == resolved) {
            return Ok(Err(AddKeyFileRefusal::Duplicate));
        }
        let mut row = new_row(agent, AgentAccountKind::KeyFile);
        row.key_file_path = Some(resolved);
        row.key_names = Some(keys.into_keys().collect());
        let account = self.rows(|rows| rows.insert(&row))?;
        self.changed();
        Ok(Ok(account))
    }
}
