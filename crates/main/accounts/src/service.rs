//! The accounts of every agent: their list and order, who is signed in to each, their usage, and which one a
//! session starts on.
//!
//! The original runs on one thread, so nothing changes between two waits of a method. Here each such stretch is
//! one turn, and a method that reads or changes the accounts takes its turn before it runs. Those that only ask an
//! adapter or the disk take none. A turn is held while the host is called, and the host may call back on the same
//! thread. So whoever calls the service holds no lock the host takes.
//!
//! The rows and the small files of a home are read in place, on the thread that has the turn. The original does the
//! same, and a turn that went to another thread for each would let others in where the original lets nobody.

mod cards;
mod identity;
mod login;
mod plan;
mod spawn;
mod usage;

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::{ExecFailureKind, ExecRunFailure};
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_agent_launch::accounts::{AgentAccountSupport, AnyError, FolderAccountSupport};
use kangentic_agent_launch::launch::cli_version_tag;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_config::outside::Later;
use kangentic_db_repositories::{AgentAccountInsert, AgentAccountRepository, RepositoryError};
use kangentic_pty_host::request_errors::HOST_STDERR_SETTLE;
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use kangentic_shared_domain::agent::{ListedAgent, is_hidden_account};
use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountOrderMode, AgentAccountStatus, AgentAccountsConfig,
    AgentAccountsList, Number, RateLimitWindow,
};
use parking_lot::ReentrantMutex;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::background::begin_at_once;
use crate::error::AccountError;
use crate::folder::{
    AccountFolderProblemCode, AccountFolderReport, FolderDisk, FolderError, KnownHomes,
    ProvisionInput, accounts_root_of,
};
use crate::identity::filled;
use crate::inherited_home::DefaultHomeOrigin;
use crate::key_file::read_key_file;
use crate::login::AccountLoginCommand;
use crate::order::{automatic_order, has_room};
use crate::report::{
    AccountProblem, AccountProblemCountReason, AccountProblemFacts, AccountReports, caught_of,
};

pub use login::{AddKeyFileRefusal, SignInEnd};
pub use plan::{DoubtCause, PlanOutcome};
pub use spawn::{
    BackgroundRunAccount, ResolvedAccount, SpawnRequest, SpawnResume, conversation_account_of,
    note_launch_not_signed_in, resolve_background_run_account, resolve_spawn_account,
    resume_account_match,
};

/// Failures in a row of a kind that also happens once, before one is reported.
const REPORTED_REPEATS: u32 = 2;

/// What the accounts need of an agent's adapter.
#[derive(Clone)]
pub struct AccountAdapter {
    pub name: String,
    /// `None` for an agent without accounts.
    pub support: Option<Arc<AgentAccountSupport>>,
    pub reports_rate_limits: bool,
}

impl fmt::Debug for AccountAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountAdapter")
            .field("name", &self.name)
            .field("has_accounts", &self.support.is_some())
            .finish_non_exhaustive()
    }
}

impl AccountAdapter {
    fn folder_support(&self) -> Option<&FolderAccountSupport> {
        match self.support.as_deref() {
            Some(AgentAccountSupport::Folder(support)) => Some(support),
            _ => None,
        }
    }

    fn reports_usage(&self) -> bool {
        self.reports_rate_limits
            || self
                .folder_support()
                .is_some_and(|support| support.read_idle_usage.is_some())
    }
}

/// What the service asks of the rest of the app.
pub trait AccountServiceHost: Send + Sync + 'static {
    /// Calls `work` once with the accounts in the global database.
    fn with_accounts(&self, work: &mut dyn FnMut(&AgentAccountRepository<'_>));
    fn adapter(&self, agent: &str) -> Option<AccountAdapter>;
    fn adapters(&self) -> Vec<AccountAdapter>;
    fn config(&self) -> AgentAccountsConfig;
    fn write_config(&self, next: AgentAccountsConfig);
    fn disk(&self) -> &dyn FolderDisk;
    /// `provisionAccountFolder`, which is [`AccountFolders::provision`](crate::folder::AccountFolders::provision).
    fn refresh_folder(
        &self,
        input: ProvisionInput,
    ) -> Later<Result<AccountFolderReport, FolderError>>;
    /// Where the agent's CLI is, or `None` when it is not there.
    fn cli_path(&self, agent: &str) -> Later<Result<Option<String>, AnyError>>;
    /// The same for the list, which starts no CLI. An earlier run of the app may have found the answer.
    fn listed_cli_path(&self, agent: &str) -> Later<Result<Option<String>, AnyError>>;
    fn cli_version(&self, agent: &str) -> Later<Result<Option<String>, AnyError>>;
    /// Whether the CLI runs where the account folders of this computer do not reach, such as in WSL.
    fn uses_remote_target(
        &self,
        agent: &str,
        known_cli_path: Option<&str>,
    ) -> Later<Result<bool, AnyError>>;
    /// Called when the provider newly refuses an account.
    ///
    /// # Errors
    /// When what follows the order failed. That is reported here.
    fn on_refused(&self, account_id: &str) -> Result<(), AnyError>;
    /// Called after every change of the list.
    ///
    /// # Errors
    /// When a listener failed. That is only logged here.
    fn on_changed(&self) -> Result<(), AnyError>;
    /// The agents the list showed last time.
    fn read_listed_agents(&self) -> Option<Vec<ListedAgent>>;
    /// False when they were not saved.
    fn save_listed_agents(&self, agents: &[ListedAgent]) -> bool;
    /// The environment the app runs in.
    fn environment(&self) -> Environment;
    /// [`InheritedHomes::origin`](crate::inherited_home::InheritedHomes::origin).
    fn default_home_origin(&self, agent: &str, home_variables: &[String]) -> DefaultHomeOrigin;
    /// Marks the time before a run of a CLI.
    fn scheduling_gap(&self) -> &dyn GapSource;
    /// Reads the usage of accounts whose reading is too old to say who comes first.
    fn read_before_ranking(&self, accounts: Vec<AgentAccount>) -> Later<Result<(), AnyError>>;
    /// The sessions in the home of the first account run as the second from now on. Answers how many did not yet.
    ///
    /// # Errors
    /// When they could not be moved. That is reported here.
    fn repoint_sessions(
        &self,
        home_account_id: &str,
        to_account_id: &str,
    ) -> Result<usize, AnyError>;
    /// Whether no window of the app had the focus since then.
    fn app_unfocused_since(&self, since_ms: Number) -> bool;
    fn now_ms(&self) -> Number;
}

/// Failed reads in a row, and how many of them failed while the computer did not run the pty host.
#[derive(Debug, Clone, Copy, Default)]
struct HostGapStreak {
    reads: u32,
    host_gap_reads: u32,
    counted: bool,
}

#[derive(Default)]
struct State {
    empty_usage: HashMap<String, usage::EmptyUsageStreak>,
    identity_failures: HashMap<String, identity::RunFailureStreak>,
    /// When a doubt last made a check turn run, by account.
    doubt_checks: HashMap<String, Number>,
    plan_checks: HashMap<String, SharedAnswer<Result<PlanOutcome, Caught>>>,
    identity_reads_started: u64,
    /// How many sign-ins of the app ended, by agent.
    sign_ins_ended: HashMap<String, u64>,
    own_login_reads: HashMap<String, identity::OwnLoginRead>,
    outside_sign_ins_counted: HashSet<String>,
    /// The rows whose first sign-in did not end.
    being_signed_in: HashSet<String>,
    set_aside_checks: HashMap<String, identity::SetAsideCheck>,
    last_serial: u64,
    /// `None` until the file was read.
    listed_agents: Option<Option<Vec<ListedAgent>>>,
    is_tab_checking: bool,
    tab_checked: bool,
}

struct Inner {
    host: Arc<dyn AccountServiceHost>,
    reports: Arc<AccountReports>,
    runtime: Handle,
    platform: Platform,
    config_dir: String,
    turn: Arc<ReentrantMutex<()>>,
    /// Never held while the host is called.
    state: Mutex<State>,
}

/// `AccountService`. The app has one, and hands it to what starts sessions as `Some` once it is there.
///
/// A method that answers later runs up to its first wait at once, and goes on whether or not anybody waits.
#[derive(Clone)]
pub struct AccountService(Arc<Inner>);

impl fmt::Debug for AccountService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountService")
            .finish_non_exhaustive()
    }
}

fn facts<const COUNT: usize>(facts: [(&str, Value); COUNT]) -> AccountProblemFacts {
    facts
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// An answer that is there at once still comes after its caller went on, as that of a promise does.
async fn after_caller() {
    tokio::task::yield_now().await;
}

/// Waits for an answer of the host, and lets the caller go on first when it is there at once.
async fn host_answer<Answer>(mut answer: Later<Answer>) -> Answer {
    let mut has_waited = false;
    let answer = std::future::poll_fn(|context| {
        let polled = answer.as_mut().poll(context);
        has_waited |= polled.is_pending();
        polled
    })
    .await;
    if !has_waited {
        after_caller().await;
    }
    answer
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs a method of the original, each stretch between two waits in a turn of its own.
    fn begin<Answer: Send + 'static>(
        &self,
        work: impl Future<Output = Answer> + Send + 'static,
    ) -> Later<Answer> {
        let turn = Arc::clone(&self.turn);
        let mut work = Box::pin(work);
        let in_turns = std::future::poll_fn(move |context| {
            let _turn = turn.lock();
            work.as_mut().poll(context)
        });
        begin_at_once(&self.runtime, in_turns)
    }

    fn rows<Answer>(
        &self,
        work: impl FnOnce(&AgentAccountRepository<'_>) -> Result<Answer, RepositoryError>,
    ) -> Result<Answer, AccountError> {
        let (mut work, mut answer) = (Some(work), None);
        self.host.with_accounts(&mut |rows| {
            if let Some(work) = work.take() {
                answer = Some(work(rows));
            }
        });
        Ok(answer.ok_or(AccountError::NoRows)??)
    }

    fn account(&self, account_id: &str) -> Result<Option<AgentAccount>, AccountError> {
        self.rows(|rows| rows.get_by_id(account_id))
    }

    fn accounts_of(&self, agent: &str) -> Result<Vec<AgentAccount>, AccountError> {
        self.rows(|rows| rows.list_for_agent(agent))
    }

    fn support(&self, agent: &str) -> Option<Arc<AgentAccountSupport>> {
        self.host.adapter(agent)?.support
    }

    fn now_seconds(&self) -> Number {
        Number::new((self.host.now_ms().get() / 1000.0).floor())
    }

    /// Whether Automatic order can place the agent's accounts, which it does by their usage.
    fn follows_order_mode(&self, agent: &str) -> bool {
        self.host
            .adapter(agent)
            .is_none_or(|adapter| adapter.reports_usage())
    }

    fn is_automatic(&self) -> bool {
        self.host.config().order_mode == AgentAccountOrderMode::Automatic
    }

    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AccountError> {
        let accounts = self.listed_for(agent)?;
        if !self.is_automatic() || !self.follows_order_mode(agent) {
            return Ok(accounts);
        }
        let now_seconds = self.now_seconds();
        let mut sorted: Vec<AgentAccount> = automatic_order(&accounts, now_seconds)
            .into_iter()
            .cloned()
            .collect();
        let Some(picked_id) = self.rows(|rows| rows.picked_for(agent))? else {
            return Ok(sorted);
        };
        let picked = sorted.iter().position(|account| account.id == picked_id);
        match picked.filter(|index| has_room(&sorted[*index], now_seconds)) {
            Some(index) => sorted[..=index].rotate_right(1),
            None => {
                if self.rows(|rows| rows.clear_pick(agent))? {
                    tracing::info!(
                        "[ACCOUNTS] The account Switch to picked for {agent} can no longer run; Automatic order resumes"
                    );
                }
            }
        }
        Ok(sorted)
    }

    fn listed_for(&self, agent: &str) -> Result<Vec<AgentAccount>, AccountError> {
        let mut accounts = self.accounts_of(agent)?;
        accounts.retain(|account| !is_hidden_account(account));
        Ok(accounts)
    }

    /// The row of the login the user's own terminal has.
    fn own_login_row(&self, agent: &str) -> Result<Option<AgentAccount>, AccountError> {
        let mut accounts = self.accounts_of(agent)?.into_iter();
        Ok(accounts.find(|account| account.kind == AgentAccountKind::Default))
    }

    fn reveal_if_hidden(&self, account: &AgentAccount, why: &str) -> Result<(), AccountError> {
        if is_hidden_account(account) {
            self.rows(|rows| rows.reveal(&account.id))?;
            let agent = &account.agent;
            tracing::info!("[ACCOUNTS] The removed own login of {agent} {why}; it is listed again");
        }
        Ok(())
    }

    fn reveal_own_login_when_alone(&self, agent: &str) -> Result<(), AccountError> {
        if self.listed_for(agent)?.is_empty()
            && let Some(own) = self.own_login_row(agent)?
        {
            self.reveal_if_hidden(&own, "is its only account again")?;
        }
        Ok(())
    }

    fn folders_of(&self, agent: &str) -> String {
        let root = accounts_root_of(self.platform, &self.config_dir);
        self.platform.join(&[&root, agent])
    }

    /// Makes the first free numbered folder.
    fn reserve_folder(&self, agent: &str) -> Result<String, AccountError> {
        let base = self.folders_of(agent);
        self.host.disk().create_directories(&base)?;
        let mut index = 2;
        loop {
            let folder = self.platform.join(&[&base, &index.to_string()]);
            match self.host.disk().create_new_directory(&folder) {
                Ok(()) => return Ok(folder),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => index += 1,
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn ensure_default_account(&self, agent: &str) -> Result<Option<AgentAccount>, AccountError> {
        if self.support(agent).is_none() {
            return Ok(None);
        }
        if let Some(own) = self.own_login_row(agent)? {
            return Ok(Some(own));
        }
        let own = new_row(agent, AgentAccountKind::Default);
        self.rows(|rows| rows.insert(&own)).map(Some)
    }

    /// Brings the account's folder in step with the home. False when no session may run in it.
    async fn refresh_folder(&self, account: &AgentAccount) -> Result<bool, AccountError> {
        let support = self.support(&account.agent);
        let (Some(AgentAccountSupport::Folder(support)), Some(folder)) =
            (support.as_deref(), filled(account.folder_path.as_deref()))
        else {
            return Ok(false);
        };
        let input = ProvisionInput {
            account_folder: folder.to_owned(),
            default_home: (support.default_home)(),
            entries: support.shared_entries.clone(),
            account_data_subfolder: support.account_data_subfolder.clone(),
            known_homes: KnownHomes {
                builtin_home: support.builtin_home.as_ref().map(|home| home()),
                accounts_root: Some(accounts_root_of(self.platform, &self.config_dir)),
            },
        };
        let report = self.host.refresh_folder(input).await?;
        for problem in &report.problems {
            let reported = match problem.code {
                AccountFolderProblemCode::LinkFailed => AccountProblem::FolderLinkFailed,
                AccountFolderProblemCode::UserOwned => AccountProblem::FolderEntryUserOwned,
                AccountFolderProblemCode::KeptAside => AccountProblem::FolderEntriesKeptAside,
                AccountFolderProblemCode::ChangeReplaced => AccountProblem::FolderChangeReplaced,
                AccountFolderProblemCode::HistoryPrivate => continue,
            };
            let mut known = facts([
                ("entry", json!(problem.entry)),
                ("blocksAccount", json!(report.conversation_link_failed)),
            ]);
            if let Some(shape) = problem.shape {
                known.extend(facts([("reason", json!(shape)), ("shape", json!(shape))]));
            }
            if let Some(target) = problem.link_target {
                known.extend(facts([("link_target", json!(target))]));
            }
            known.extend(facts([(
                "default_home",
                json!(self.default_home_origin(&account.agent)),
            )]));
            self.report(reported, &account.agent, known);
        }
        let id = &account.id;
        if report.history_private != account.history_private {
            self.rows(|rows| rows.set_history_private(id, report.history_private))?;
        }
        if report.conversation_link_failed {
            if account.status != AgentAccountStatus::Replaced {
                self.rows(|rows| rows.update_status(id, AgentAccountStatus::LinkFailed))?;
            }
            return Ok(false);
        }
        if account.status == AgentAccountStatus::LinkFailed {
            self.rows(|rows| rows.update_status(id, AgentAccountStatus::Ok))?;
        }
        Ok(true)
    }

    /// The variables of a run on the account, or `None` when it cannot run.
    fn env_for(
        &self,
        account: &AgentAccount,
        support: Option<&AgentAccountSupport>,
    ) -> Option<Environment> {
        let Some(support) = support.filter(|_| account.kind != AgentAccountKind::Default) else {
            return Some(Environment::new());
        };
        match support {
            AgentAccountSupport::Folder(support) if account.kind == AgentAccountKind::Folder => {
                let folder = filled(account.folder_path.as_deref())?;
                Some((support.account_env)(folder, &(support.default_home)()))
            }
            AgentAccountSupport::KeyFile(support) if account.kind == AgentAccountKind::KeyFile => {
                let file = filled(account.key_file_path.as_deref())?;
                let mut keys = read_key_file(self.host.disk(), file, &support.key_env_vars)?;
                if let Some(variable) = filled(support.env_file_var.as_deref()) {
                    keys.insert(variable.to_owned(), file.to_owned());
                }
                Some(keys)
            }
            _ => None,
        }
    }

    fn report(&self, problem: AccountProblem, agent: &str, facts: AccountProblemFacts) {
        self.reports
            .problem(problem, agent, facts, None, &Tags::new());
    }

    fn report_error(
        &self,
        problem: AccountProblem,
        agent: &str,
        facts: AccountProblemFacts,
        error: &(dyn Error + 'static),
    ) {
        let caught = caught_of(error);
        self.reports
            .problem(problem, agent, facts, Some(&caught), &Tags::new());
    }

    /// `accountsReporter.report`
    fn report_failure(&self, error: &Caught, stage: &str) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reports.failures.report(error, details);
    }

    fn changed(&self) {
        if let Err(error) = self.host.on_changed() {
            tracing::warn!("[ACCOUNTS] A change listener failed: {error}");
        }
    }

    /// False when nothing says.
    async fn uses_remote_target(&self, agent: &str, known_cli_path: Option<&str>) -> bool {
        host_answer(self.host.uses_remote_target(agent, known_cli_path))
            .await
            .unwrap_or(false)
    }

    async fn cli_path(&self, agent: &str) -> Result<Option<String>, AccountError> {
        let path = host_answer(self.host.cli_path(agent)).await?;
        Ok(path.filter(|path| !path.is_empty()))
    }

    fn default_home_origin(&self, agent: &str) -> DefaultHomeOrigin {
        let variables = match self.support(agent).as_deref() {
            Some(AgentAccountSupport::Folder(support)) => support.home_env_vars.clone(),
            _ => Vec::new(),
        };
        self.host.default_home_origin(agent, &variables)
    }

    /// For a run that timed out, whether the computer did not run the pty host meanwhile.
    async fn host_gap_of_timeout(
        &self,
        since: GapMark,
        run_failure: Option<&ExecRunFailure>,
    ) -> Option<SchedulingGap> {
        run_failure.filter(|failure| failure.kind == ExecFailureKind::Timeout)?;
        // The host writes its line only once it runs again.
        tokio::time::sleep(HOST_STDERR_SETTLE).await;
        Some(self.host.scheduling_gap().since(&since))
    }

    /// Counts a streak once, in place of a report, when no read of it failed for another reason.
    fn count_in_place_of_report(
        &self,
        problem: AccountProblem,
        agent: &str,
        streak: &mut HostGapStreak,
    ) -> bool {
        if streak.host_gap_reads != streak.reads {
            return false;
        }
        if !std::mem::replace(&mut streak.counted, true) {
            let reason = AccountProblemCountReason::RunTimedOutHostNotScheduled;
            self.reports.count(problem, agent, reason);
        }
        true
    }

    async fn run_failed_tags(
        &self,
        agent: &str,
        run_failure: Option<&ExecRunFailure>,
        host_gap: Option<SchedulingGap>,
    ) -> Tags {
        let mut tags = Tags::new();
        let kind = run_failure.map_or("unknown", |failure| failure.kind.as_str());
        tags.insert("run_failure".to_owned(), kind.to_owned());
        if let Some(failure) =
            run_failure.filter(|failure| failure.kind == ExecFailureKind::ExitCode)
        {
            let code = failure.exit_code.filter(|code| (0..=255).contains(code));
            let code = code.map_or_else(|| "other".to_owned(), |code| code.to_string());
            tags.insert("run_exit".to_owned(), code);
        }
        if let Some(host_gap) = host_gap {
            tags.insert("host_gap".to_owned(), host_gap.to_string());
        }
        self.add_cli_version(&mut tags, agent).await;
        tags
    }

    async fn add_cli_version(&self, tags: &mut Tags, agent: &str) {
        let version = host_answer(self.host.cli_version(agent))
            .await
            .unwrap_or(None);
        let version = cli_version_tag(version.as_deref()).to_owned();
        tags.insert("agent_cli_version".to_owned(), version);
    }

    fn remove(&self, account_id: &str) -> Result<bool, AccountError> {
        let Some(account) = self.account(account_id)? else {
            return Ok(false);
        };
        if account.kind == AgentAccountKind::Default {
            let is_alone = || -> Result<bool, AccountError> {
                let listed = self.listed_for(&account.agent)?;
                Ok(!listed.iter().any(|other| other.id != account_id))
            };
            if is_hidden_account(&account) || is_alone()? {
                return Ok(false);
            }
            self.rows(|rows| rows.hide(account_id))?;
        } else {
            self.rows(|rows| rows.delete(account_id))?;
            self.reveal_own_login_when_alone(&account.agent)?;
        }
        {
            let mut state = self.state();
            state.being_signed_in.remove(account_id);
            state.set_aside_checks.remove(account_id);
            state.empty_usage.remove(account_id);
            state.identity_failures.remove(account_id);
        }
        self.changed();
        Ok(true)
    }

    fn reorder(&self, agent: &str, ordered_ids: &[String]) -> Result<(), AccountError> {
        self.rows(|rows| rows.reorder(agent, ordered_ids))?;
        let config = self.host.config();
        if self.follows_order_mode(agent) && config.order_mode != AgentAccountOrderMode::Manual {
            self.host.write_config(AgentAccountsConfig {
                order_mode: AgentAccountOrderMode::Manual.into(),
                ..config
            });
            self.rows(|rows| rows.clear_all_picks())?;
        }
        self.rows(|rows| rows.clear_pick(agent))?;
        self.changed();
        Ok(())
    }

    fn switch_to(&self, account_id: &str) -> Result<bool, AccountError> {
        let account = self.account(account_id)?;
        let Some(account) = account
            .filter(|account| !is_hidden_account(account) && has_room(account, self.now_seconds()))
        else {
            return Ok(false);
        };
        let agent = &account.agent;
        if self.is_automatic() && self.follows_order_mode(agent) {
            self.rows(|rows| rows.set_pick(agent, account_id))?;
        } else {
            let mut ids = vec![account_id.to_owned()];
            let others = self.ordered(agent)?.into_iter().map(|other| other.id);
            ids.extend(others.filter(|id| id != account_id));
            self.rows(|rows| rows.reorder(agent, &ids))?;
            self.rows(|rows| rows.clear_pick(agent))?;
        }
        self.changed();
        Ok(true)
    }

    fn note_session_not_signed_in(&self, account_id: &str) -> Result<(), AccountError> {
        let account = self.account(account_id)?.filter(|account| {
            account.kind == AgentAccountKind::Folder && account.status == AgentAccountStatus::Ok
        });
        let Some(account) = account else {
            return Ok(());
        };
        self.rows(|rows| rows.update_status(account_id, AgentAccountStatus::SignedOut))?;
        self.changed();
        if self.is_unproven(&account.agent) {
            let problem = AccountProblem::SessionNotSignedIn;
            self.report(problem, &account.agent, AccountProblemFacts::new());
        }
        Ok(())
    }

    fn is_unproven(&self, agent: &str) -> bool {
        matches!(self.support(agent).as_deref(), Some(AgentAccountSupport::Folder(support)) if support.unproven)
    }

    fn envs_for_background_stop(
        &self,
        agent: &str,
        account_id: Option<&str>,
    ) -> Result<Vec<Option<Environment>>, AccountError> {
        let Some(support) = self.support(agent) else {
            return Ok(vec![None]);
        };
        let mut candidates = self.accounts_of(agent)?;
        let is_known = filled(account_id)
            .is_some_and(|wanted| candidates.iter().any(|account| account.id == wanted));
        if is_known {
            candidates.retain(|account| Some(account.id.as_str()) == account_id);
        } else {
            candidates.sort_by_key(|account| account.kind != AgentAccountKind::Default);
        }
        let mut envs: Vec<Option<Environment>> = candidates
            .iter()
            .filter_map(|account| self.env_for(account, Some(&support)))
            .map(|env| Some(env).filter(|env| !env.is_empty()))
            .collect();
        if envs.is_empty() || (!is_known && !envs.contains(&None)) {
            envs.insert(0, None);
        }
        Ok(envs)
    }
}

/// A row with nothing but its kind.
fn new_row(agent: &str, kind: AgentAccountKind) -> AgentAccountInsert {
    AgentAccountInsert {
        agent: agent.to_owned(),
        kind,
        folder_path: None,
        key_file_path: None,
        key_names: None,
        email: None,
        org_id: None,
        plan: None,
        status: None,
    }
}

impl AccountService {
    /// What is started here runs on `runtime`.
    #[must_use]
    pub fn new(
        host: Arc<dyn AccountServiceHost>,
        reports: Arc<AccountReports>,
        platform: Platform,
        config_dir: String,
        runtime: Handle,
    ) -> Self {
        Self(Arc::new(Inner {
            host,
            reports,
            runtime,
            platform,
            config_dir,
            turn: Arc::default(),
            state: Mutex::default(),
        }))
    }

    /// Starts a method that answers later.
    fn start<Answer: Send + 'static, Work>(
        &self,
        work: impl FnOnce(Arc<Inner>) -> Work,
    ) -> Later<Answer>
    where
        Work: Future<Output = Answer> + Send + 'static,
    {
        self.0.begin(work(Arc::clone(&self.0)))
    }

    /// Whether Automatic order can place the agent's accounts, which it does by their usage.
    #[must_use]
    pub fn follows_order_mode(&self, agent: &str) -> bool {
        self.0.follows_order_mode(agent)
    }

    /// The agent's accounts in the order they run, without a removed one.
    ///
    /// # Errors
    /// When the database fails. That holds for every method here that can fail and says no more.
    pub fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.ordered(agent)
    }

    /// The folder the next account would get.
    #[must_use]
    pub fn next_folder_path(&self, agent: &str) -> String {
        let (inner, base) = (&self.0, self.0.folders_of(agent));
        let mut index = 2;
        loop {
            let folder = inner.platform.join(&[&base, &index.to_string()]);
            if !inner.host.disk().exists(&folder) {
                return folder;
            }
            index += 1;
        }
    }

    /// The row of the agent's own login, which is made when it is not there. `None` for an agent without accounts.
    ///
    /// # Errors
    /// When the database fails.
    pub fn ensure_default_account(
        &self,
        agent: &str,
    ) -> Result<Option<AgentAccount>, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.ensure_default_account(agent)
    }

    /// Brings the account's folder in step with the home. False when no session may run in it.
    #[must_use]
    pub fn refresh_folder(&self, account: AgentAccount) -> Later<Result<bool, AccountError>> {
        self.start(|inner| async move { inner.refresh_folder(&account).await })
    }

    /// `reportProblem`
    pub fn report_problem(
        &self,
        problem: AccountProblem,
        agent: &str,
        facts: AccountProblemFacts,
        error: Option<&Caught>,
        tags: &Tags,
    ) {
        self.0.reports.problem(problem, agent, facts, error, tags);
    }

    /// A session on the account found it signed out.
    ///
    /// # Errors
    /// When the database fails.
    pub fn note_session_not_signed_in(&self, account_id: &str) -> Result<(), AccountError> {
        let _turn = self.0.turn.lock();
        self.0.note_session_not_signed_in(account_id)
    }

    /// The provider refused a turn on the account. It takes no session until a check turn is answered, and one
    /// starts now.
    ///
    /// # Errors
    /// When the database fails.
    pub fn note_plan_refused(&self, account_id: &str, raw_code: &str) -> Result<(), AccountError> {
        let _turn = self.0.turn.lock();
        self.0.note_plan_refused(account_id, raw_code)
    }

    /// Asks the provider whether it takes the account. Callers that ask meanwhile get the same answer.
    #[must_use]
    pub fn check_plan(&self, account_id: &str) -> Later<Result<PlanOutcome, AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { Ok(inner.check_plan(&account_id).await?) })
    }

    /// The same when a run failed or a reading is stale, and not again for a while. It never reports a failed check
    /// to the caller.
    #[must_use]
    pub fn check_plan_when_in_doubt(
        &self,
        account_id: &str,
        cause: DoubtCause,
    ) -> Later<Result<(), AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { inner.doubt_check(&account_id, cause).await.map(drop) })
    }

    /// How the agent keeps its accounts apart. `None` when it has none.
    #[must_use]
    pub fn support(&self, agent: &str) -> Option<Arc<AgentAccountSupport>> {
        self.0.support(agent)
    }

    #[must_use]
    pub fn runs_where_homes_do_not_reach(&self, agent: &str, cli_path: &str) -> Later<bool> {
        let (agent, cli_path) = (agent.to_owned(), cli_path.to_owned());
        self.start(|inner| async move { inner.uses_remote_target(&agent, Some(&cli_path)).await })
    }

    /// Whether the agent's accounts were never tried with a real second one.
    #[must_use]
    pub fn is_unproven(&self, agent: &str) -> bool {
        self.0.is_unproven(agent)
    }

    /// What the settings page lists. The first time in a run it has the cards of the last one, and a change follows
    /// once this run looked for each CLI.
    #[must_use]
    pub fn list_for_tab(&self) -> Later<Result<AgentAccountsList, AccountError>> {
        self.start(|inner| async move { inner.list_for_tab().await })
    }

    /// One card for each agent whose CLI is there.
    #[must_use]
    pub fn cards(
        &self,
    ) -> Later<Result<Vec<kangentic_shared_types::AgentAccountsCard>, AccountError>> {
        self.start(|inner| async move { inner.cards().await })
    }

    /// Asks the CLI who is signed in to the account, and keeps the list in step with the answer.
    #[must_use]
    pub fn refresh_identity(
        &self,
        account_id: &str,
    ) -> Later<Result<Option<AgentAccount>, AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { inner.refresh_identity(&account_id).await })
    }

    /// Reads from its files who is signed in to the account's home. The CLI runs only when that is somebody else
    /// than the list has.
    #[must_use]
    pub fn check_home_identity(&self, account_id: &str) -> Later<Result<(), AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { inner.check_home_identity(&account_id).await })
    }

    /// Sets aside each row that names a login another row has. False when there is none.
    ///
    /// # Errors
    /// When the database fails.
    pub fn reconcile_duplicate_logins(&self, agent: &str) -> Result<bool, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.reconcile_duplicate_logins(agent)
    }

    /// Reads the usage of an account no session runs on. False when nothing was read.
    #[must_use]
    pub fn refresh_usage(&self, account_id: &str) -> Later<Result<bool, AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { inner.refresh_usage(&account_id).await })
    }

    /// Keeps the windows a session reported, by the account each names. Answers which accounts changed.
    ///
    /// # Errors
    /// When the database fails.
    pub fn record_usage(&self, windows: &[RateLimitWindow]) -> Result<Vec<String>, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.record_usage(windows)
    }

    /// What signs in to the account. `None` when nothing can.
    #[must_use]
    pub fn login_command(
        &self,
        account_id: &str,
    ) -> Later<Result<Option<AccountLoginCommand>, AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { inner.login_command(&account_id).await })
    }

    /// Adds an account with a folder of its own, which waits for its sign-in. `None` for an agent whose accounts
    /// are not folders.
    #[must_use]
    pub fn create_folder_account(
        &self,
        agent: &str,
    ) -> Later<Result<Option<AgentAccount>, AccountError>> {
        let agent = agent.to_owned();
        self.start(|inner| async move { inner.create_folder_account(&agent).await })
    }

    /// Says what a sign-in that ended means for the list.
    #[must_use]
    pub fn complete_login(&self, account_id: &str) -> Later<Result<SignInEnd, AccountError>> {
        let account_id = account_id.to_owned();
        self.start(|inner| async move { inner.complete_login(&account_id).await })
    }

    /// Adds an account that is a file of keys.
    ///
    /// # Errors
    /// When the database fails.
    pub fn add_key_file_account(
        &self,
        agent: &str,
        key_file_path: &str,
    ) -> Result<Result<AgentAccount, AddKeyFileRefusal>, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.add_key_file_account(agent, key_file_path)
    }

    /// Takes the account off the list. The agent's own login is only hidden, and stays while it is alone. False
    /// when nothing changed.
    ///
    /// # Errors
    /// When the database fails.
    pub fn remove(&self, account_id: &str) -> Result<bool, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.remove(account_id)
    }

    /// Keeps the order the user dragged. From then on Order is Manual, unless the agent's usage is not read and so
    /// Automatic order never placed its accounts.
    ///
    /// # Errors
    /// When the database fails.
    pub fn reorder(&self, agent: &str, ordered_ids: &[String]) -> Result<(), AccountError> {
        let _turn = self.0.turn.lock();
        self.0.reorder(agent, ordered_ids)
    }

    /// Drops the pick of every agent. False when there was none.
    ///
    /// # Errors
    /// When the database fails.
    pub fn clear_picks(&self) -> Result<bool, AccountError> {
        let _turn = self.0.turn.lock();
        let dropped = self.0.rows(|rows| rows.clear_all_picks())?;
        if dropped {
            self.0.changed();
        }
        Ok(dropped)
    }

    /// Puts the account first. False when it cannot run.
    ///
    /// # Errors
    /// When the database fails.
    pub fn switch_to(&self, account_id: &str) -> Result<bool, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.switch_to(account_id)
    }

    /// The environments to stop a background session in, one after the other. `None` is the app's own.
    ///
    /// # Errors
    /// When the database fails.
    pub fn envs_for_background_stop(
        &self,
        agent: &str,
        account_id: Option<&str>,
    ) -> Result<Vec<Option<IndexMap<String, String>>>, AccountError> {
        let _turn = self.0.turn.lock();
        self.0.envs_for_background_stop(agent, account_id)
    }

    /// The account a new session starts on, with its folder in step. `None` for an agent without accounts.
    #[must_use]
    pub fn resolve_for_spawn(
        &self,
        request: SpawnRequest,
    ) -> Later<Result<Option<ResolvedAccount>, AccountError>> {
        self.start(|inner| async move { inner.resolve_for_spawn(&request).await })
    }
}

impl Inner {
    fn is_readable_file(&self, path: &str) -> bool {
        let disk = self.host.disk();
        let is_file = disk
            .stat(path)
            .is_ok_and(|stat| stat.kind == EntryKind::File);
        // Node's check of the right to read says yes to every file on Windows.
        is_file && (self.platform.is_windows() || disk.read_start(path, 1).is_ok())
    }
}
