//! What the accounts ask of the rest of the app.

use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::LocalBoxFuture;
use kangentic_accounts::error::AccountError;
use kangentic_accounts::homes::folder::{
    AccountFolderReport, AccountFolders, FolderDisk, FolderError, ProvisionInput,
};
use kangentic_accounts::homes::inherited_home::InheritedHomes;
use kangentic_accounts::moves::session_move::RestartOutcome;
use kangentic_accounts::report::AccountReports;
use kangentic_accounts::service::AccountAdapter;
use kangentic_accounts::service::config_changed::AccountsConfigChanges;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::{CliTargets, ReadEnvironment};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::accounts::{AgentAccountSupport, AnyError};
use kangentic_analytics::analytics::run_state::RunState;
use kangentic_automations::turn_end::RecapTurns;
use kangentic_config::config::{ConfigManager, Values};
use kangentic_config::databases::Databases;
use kangentic_config::outside::{Later, SafeWrite};
use kangentic_database::Stamps;
use kangentic_db_repositories::{AgentAccountRepository, RepositoryError};
use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_ipc_task_lifecycle::app::TaskLocks;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_pty_host::scheduling_gap::GapSource;
use kangentic_pty_sessions::events::Events;
use kangentic_pty_sessions::manager::AccountHome;
use kangentic_pty_sessions::typing::safe_point::SafePointReader;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_shared_types::{AgentAccount, AgentAccountsConfig, Number, OrUnknown};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::app::{Background, Failure, Sessions};
use crate::register_all::send_to_renderer::{PushLog, Renderer};
use crate::sessions::session_reconcile::{RestartRequest, SessionReconcile};

/// `new AgentAccountRepository()`: the accounts in the global database.
pub trait AccountRows: Send + Sync {
    /// Calls `work` once.
    fn with(&self, work: &mut dyn FnMut(&AgentAccountRepository<'_>));
}

/// The real [`AccountRows`].
pub struct SavedAccounts<Kept> {
    pub databases: Arc<Databases>,
    pub stamps: Kept,
}

impl<Kept: Stamps + Send + Sync> AccountRows for SavedAccounts<Kept> {
    fn with(&self, work: &mut dyn FnMut(&AgentAccountRepository<'_>)) {
        let database = self.databases.global_when_needed();
        work(&AgentAccountRepository::new(&database, &self.stamps));
    }
}

/// An agent, as far as its accounts go.
#[derive(Debug, Clone)]
pub struct AccountAgent {
    pub adapter: AccountAdapter,
    pub delivers_session_start_context: bool,
    pub supports_wsl_cli: bool,
    /// `transcriptToolResultsWritten`: its transcript says whether the results of a tool call are in it.
    pub tells_written_results: bool,
}

/// `agentRegistry`, for the accounts.
pub trait AccountAgents: Send + Sync {
    fn get(&self, agent: &str) -> Option<AccountAgent>;

    /// Every agent, in the order of the registry.
    fn all(&self) -> Vec<AccountAdapter>;

    /// `None` for an agent the app does not have.
    fn detect(
        &self,
        agent: &str,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Option<Later<Result<Arc<AgentInfo>, AnyError>>>;
}

impl AccountAgents for AgentRegistry {
    fn get(&self, agent: &str) -> Option<AccountAgent> {
        let adapter = self.get(agent)?;
        Some(AccountAgent {
            adapter: AccountAdapter {
                name: adapter.name().to_owned(),
                support: adapter.accounts().map(Arc::new),
                reports_rate_limits: adapter.has(Feature::ReportsRateLimits),
            },
            delivers_session_start_context: adapter.has(Feature::DeliversSessionStartContext),
            supports_wsl_cli: adapter.has(Feature::SupportsWslCli),
            tells_written_results: adapter.has(Feature::TranscriptToolResultsWritten),
        })
    }

    fn all(&self) -> Vec<AccountAdapter> {
        let agents = self.list().into_iter();
        agents
            .filter_map(|name| Some(AccountAgents::get(self, name)?.adapter))
            .collect()
    }

    fn detect(
        &self,
        agent: &str,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Option<Later<Result<Arc<AgentInfo>, AnyError>>> {
        let detection = self.get(agent)?.detect(override_path, options);
        Some(Box::pin(async move { Ok(detection.await?) }))
    }
}

/// `configManager`, for the accounts.
pub trait AccountSettings: Send + Sync {
    /// `load().agent.accounts`
    fn accounts(&self) -> AgentAccountsConfig;

    fn save_accounts(&self, next: &AgentAccountsConfig);

    /// `load().agent.cliPaths[agent]`: where the user says that the agent's CLI is.
    fn cli_path(&self, agent: &str) -> Option<String>;
}

impl AccountSettings for ConfigManager {
    fn accounts(&self) -> AgentAccountsConfig {
        let settings = self.load();
        let accounts = settings
            .get("agent")
            .and_then(|agent| agent.get("accounts"));
        // Each by itself, so one that somebody broke in the file leaves the other as it is.
        let own = |name| accounts.and_then(|accounts| accounts.get(name));
        let usual = AgentAccountsConfig::default();
        // A mode the app does not know is neither of its two, so the user's order stays.
        let order_mode = own("orderMode").map(|mode| {
            serde_json::from_value(mode.clone())
                .unwrap_or_else(|_| OrUnknown::Unknown(mode.to_string()))
        });
        let switches = own("autoSwitchAtLimit").and_then(Value::as_bool);
        AgentAccountsConfig {
            order_mode: order_mode.unwrap_or(usual.order_mode),
            auto_switch_at_limit: switches.unwrap_or(usual.auto_switch_at_limit),
        }
    }

    fn save_accounts(&self, next: &AgentAccountsConfig) {
        let settings = self.load();
        let agent = settings.get("agent").and_then(Value::as_object);
        let mut agent = agent.cloned().unwrap_or_default();
        agent.insert("accounts".to_owned(), json!(next));
        // The settings themselves tell when a write fails.
        drop(self.save_later(&Values::from_iter([(
            "agent".to_owned(),
            Value::Object(agent),
        )])));
    }

    fn cli_path(&self, agent: &str) -> Option<String> {
        let settings = self.load();
        let path = settings
            .get("agent")?
            .get("cliPaths")?
            .get(agent)?
            .as_str()?;
        Some(path.to_owned())
    }
}

/// The folders of the accounts.
pub trait AccountHomes: Send + Sync {
    fn disk(&self) -> &dyn FolderDisk;

    /// `provisionAccountFolder`
    fn provision(&self, input: ProvisionInput) -> Later<Result<AccountFolderReport, FolderError>>;
}

impl AccountHomes for AccountFolders {
    fn disk(&self) -> &dyn FolderDisk {
        &*self.host().disk
    }

    fn provision(&self, input: ProvisionInput) -> Later<Result<AccountFolderReport, FolderError>> {
        AccountFolders::provision(self, input)
    }
}

/// What the accounts ask about the computer.
pub trait AccountMachine: Send + Sync {
    /// `resolveCliTarget(cliPath, supportsWsl) !== null`: whether the CLI is not on this computer.
    fn is_elsewhere(
        &self,
        cli_path: Option<&str>,
        supports_wsl: bool,
    ) -> Later<Result<bool, AnyError>>;

    /// `appUnfocusedSince`
    fn unfocused_since(&self, since_ms: i64) -> bool;
}

/// The real [`AccountMachine`].
pub struct ThisComputer {
    pub cli_targets: Arc<CliTargets>,
    pub run_state: Arc<RunState>,
}

impl AccountMachine for ThisComputer {
    fn is_elsewhere(
        &self,
        cli_path: Option<&str>,
        supports_wsl: bool,
    ) -> Later<Result<bool, AnyError>> {
        let (targets, cli_path) = (self.cli_targets.clone(), cli_path.map(str::to_owned));
        Box::pin(async move {
            let target = targets
                .resolve_cli_target(cli_path.as_deref(), supports_wsl)
                .await?;
            Ok(target.is_some())
        })
    }

    fn unfocused_since(&self, since_ms: i64) -> bool {
        self.run_state.unfocused_since(since_ms)
    }
}

/// What any thread may use.
#[derive(Clone)]
pub struct AccountOutside {
    pub rows: Arc<dyn AccountRows>,
    pub agents: Arc<dyn AccountAgents>,
    pub settings: Arc<dyn AccountSettings>,
    pub homes: Arc<dyn AccountHomes>,
    pub machine: Arc<dyn AccountMachine>,
    pub writer: Arc<dyn SafeWrite>,
    /// The login shell is asked after the start, and changes it.
    pub inherited: Arc<Mutex<InheritedHomes>>,
    pub environment: ReadEnvironment,
    pub scheduling_gap: Arc<dyn GapSource>,
    pub clock: Arc<dyn Clock>,
    pub reports: Arc<AccountReports>,
    /// `whenBootSettled`: the start of the app is over.
    pub boot_settled: Arc<dyn Fn() -> Later<()> + Send + Sync>,
    /// The variables that name the agents' homes are the ones the app goes on with. The original has them before its
    /// window opens.
    pub homes_settled: Arc<dyn Fn() -> Later<()> + Send + Sync>,
    pub platform: Platform,
    pub config_dir: String,
}

impl AccountOutside {
    /// Reads or writes the accounts.
    pub(super) fn rows<Answer>(
        &self,
        work: impl FnOnce(&AgentAccountRepository<'_>) -> Result<Answer, RepositoryError>,
    ) -> Result<Answer, AccountError> {
        let (mut work, mut answer) = (Some(work), None);
        self.rows.with(&mut |rows| {
            if let Some(work) = work.take() {
                answer = Some(work(rows));
            }
        });
        Ok(answer.ok_or(AccountError::NoRows)??)
    }

    pub(super) fn account(&self, account_id: &str) -> Result<Option<AgentAccount>, AccountError> {
        self.rows(|rows| rows.get_by_id(account_id))
    }

    pub(super) fn support(&self, agent: &str) -> Option<Arc<AgentAccountSupport>> {
        self.agents.get(agent)?.adapter.support
    }

    pub(super) fn now_ms(&self) -> Number {
        self.clock.now_ms().into()
    }

    /// `Math.floor(Date.now() / 1000)`
    pub(super) fn now_seconds(&self) -> Number {
        self.clock.now_ms().div_euclid(1000).into()
    }
}

/// `sessionManager`, for the accounts.
pub trait AccountSessions: Sessions + SafePointReader {
    fn events(&self) -> &Events;

    /// `repointAccount`: how many sessions run as another account from now on.
    fn repoint_account(&self, home_account_id: &str, to_account_id: &str) -> usize;

    /// `readPendingDraft`: what the user typed and did not send.
    fn read_pending_draft(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>>;

    /// `setAccountHomeResolver`
    fn set_account_home_resolver(&self, resolver: Box<dyn Fn(&str) -> AccountHome>);
}

/// `restartSessionForSettingsChange`
pub trait TaskRestarts {
    fn restart(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        request: RestartRequest,
    ) -> LocalBoxFuture<'static, SettingsRestart>;
}

impl TaskRestarts for SessionReconcile {
    fn restart(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        request: RestartRequest,
    ) -> LocalBoxFuture<'static, SettingsRestart> {
        let reconcile = self.clone();
        let [project_id, project_path, task_id] =
            [project_id, project_path, task_id].map(str::to_owned);
        Box::pin(async move {
            reconcile
                .restart_for_settings_change(&project_id, &project_path, &task_id, request)
                .await
        })
    }
}

/// How an agent without a task starts again on another account.
#[derive(Clone)]
pub struct AgentMove {
    pub account_id: String,
    pub prompt: Option<String>,
    /// Asked just before the agent is stopped. When it no longer holds, the move is put off.
    pub still_safe: Rc<dyn Fn() -> bool>,
    pub session_start_context: Option<String>,
}

impl fmt::Debug for AgentMove {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentMove")
            .field("account_id", &self.account_id)
            .finish_non_exhaustive()
    }
}

/// Starts the agents that work on no task again.
pub trait AgentRestarts {
    /// `restartCommandTerminalOn`
    fn command_terminal(
        &self,
        session_id: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>>;

    /// `restartWorkflowAgentOn`
    fn workflow_agent(
        &self,
        workflow_id: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>>;
}

/// `dialog.showOpenDialog`, for a file of keys.
pub trait KeyFilePicker {
    /// Shows hidden files too. `None` when the user picked none.
    fn pick(&self) -> LocalBoxFuture<'static, Result<Option<String>, Failure>>;
}

/// What belongs to the app's own thread.
#[derive(Clone)]
pub struct AccountParts {
    pub sessions: Rc<dyn AccountSessions>,
    pub task_restarts: Rc<dyn TaskRestarts>,
    pub agent_restarts: Rc<dyn AgentRestarts>,
    pub locks: Rc<dyn TaskLocks>,
    pub repos: ProjectRepos,
    pub recaps: Rc<RecapTurns>,
    /// Reads the transcripts.
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub key_files: Rc<dyn KeyFilePicker>,
    pub window: Rc<dyn Renderer>,
    pub push_log: Rc<dyn PushLog>,
    pub config_changes: Arc<AccountsConfigChanges>,
    pub background: Rc<dyn Background>,
    /// The runtime of the app's own thread, and of that thread alone. The accounts hold a lock while they ask the
    /// app something, so a second thread that works on them would wait for the first, which waits for it.
    pub runtime: Handle,
}

macro_rules! opaque {
    ($($name:ident $(<$of:ident>)?),+) => {
        $(impl $(<$of>)? fmt::Debug for $name $(<$of>)? {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })+
    };
}

opaque!(
    SavedAccounts<Kept>,
    ThisComputer,
    AccountOutside,
    AccountParts
);
