//! `accounts.ts`: more than one Claude account.
//!
//! Claude keeps a login for each folder that `CLAUDE_CONFIG_DIR` names. Such a folder leads to the conversations of the
//! default home, has a copy of its settings, and keeps its own login.

mod answers;
mod config;

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::shared::cli_output_shape::describe_unreadable_cli_output;
use kangentic_agent_launch::accounts::{
    AccountIdentity, AccountSupportBase, CopyFile, DeriveContext, DeriveJson, EmptyUsageReadError,
    EmptyUsageReadReason, FolderAccountSupport, HardlinkHolds, HomeIdentity, HomeOf, IdentifyError,
    IdentityReadError, IdentityReadReason, IdleUsageReading, PlanCheck, PlanCheckError,
    PlanCheckFailure, SharedEntry, SharedHow, UsageReadError,
};
use kangentic_shared_types::AgentUsageWindowShape;
use serde_json::Value;

pub use answers::{
    IDLE_USAGE_MAX_AGE_MS, claude_plan_display_name, claude_state_login, is_claude_plan_refusal,
    parse_claude_auth_status, parse_claude_plan_check, read_claude_cached_usage,
};
pub use config::{
    claude_settings_parts, claude_user_config_parts, derive_claude_account_state,
    derive_claude_settings, parse_settings_text,
};

use super::launch::claude_json_lock::{
    ClaudeJsonLock, builtin_claude_home_dir, claude_home_dir, claude_state_path_for_home,
    is_default_claude_home,
};
use super::launch::cli_run::ClaudeCli;
use super::launch::safe_mode::{ClaudeCliVersions, SAFE_MODE_FLAG};
use super::status_parser::RATE_LIMIT_WINDOWS;
use super::transcript::transcript_carry::carry_claude_conversation;
use crate::Machine;
use crate::json;
use crate::turns::locked;

const HOME_VARIABLE: &str = "CLAUDE_CONFIG_DIR";
const STATUS_TIMEOUT: Duration = Duration::from_secs(30);
const USAGE_TIMEOUT: Duration = Duration::from_secs(30);
const PLAN_CHECK_TIMEOUT: Duration = Duration::from_secs(60);

const CONVERSATION_FOLDERS: [&str; 8] = [
    "projects",
    "file-history",
    "session-env",
    "shell-snapshots",
    "todos",
    "tasks",
    "paste-cache",
    "transcripts",
];
const SETUP_FOLDERS: [&str; 8] = [
    "skills",
    "agents",
    "commands",
    "plugins",
    "rules",
    "themes",
    "workflows",
    "output-styles",
];

/// `readFileTracked(path)` of `open-reads.ts`, which another crate brings. A writer of the same file waits for such a
/// read to end, because Windows does not replace a file that is open. It may block.
pub type ReadFileTracked = Arc<dyn Fn(&str) -> io::Result<String> + Send + Sync>;
/// [`RenameWithRetry`](super::transcript::transcript_carry::RenameWithRetry), to keep.
pub type SharedRename = Arc<dyn Fn(&str, &str) -> io::Result<()> + Send + Sync>;

/// The login of a file, by its time of change and its size.
type CachedLogin = (i128, u64, Option<HomeIdentity>);

/// What the accounts of Claude need. The app has one, because it keeps the login of each home.
pub struct ClaudeAccounts {
    machine: Machine,
    cli: Arc<ClaudeCli>,
    versions: Arc<ClaudeCliVersions>,
    lock: ClaudeJsonLock,
    read_file_tracked: ReadFileTracked,
    rename_with_retry: SharedRename,
    logins: Mutex<HashMap<String, CachedLogin>>,
}

impl fmt::Debug for ClaudeAccounts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeAccounts")
            .finish_non_exhaustive()
    }
}

/// The variables of a run on an account. The agent's own login needs none.
fn home_environment(home: Option<&str>) -> Option<Environment> {
    let home = home.filter(|home| !home.is_empty())?;
    Some(Environment::from([(
        HOME_VARIABLE.to_owned(),
        home.to_owned(),
    )]))
}

/// What every account shares with the default home.
///
/// Plan mode writes a plan only where it lands in the account's own `plans`, so that folder is no link. Claude replaces
/// `settings.json` and `keybindings.json` when it saves them, which would break a link.
fn shared_entries(machine: &Machine, lock: &ClaudeJsonLock) -> Vec<SharedEntry> {
    let entry = |name: &str, how| SharedEntry {
        name: name.to_owned(),
        how,
    };
    let folders = |names: [&'static str; 8], conversation_bearing| {
        names.into_iter().map(move |name| SharedEntry {
            name: name.to_owned(),
            how: SharedHow::LinkDir {
                conversation_bearing,
                only_on: None,
            },
        })
    };
    let settings = DeriveJson {
        user_parts: Some(Arc::new(claude_settings_parts)),
        keep_account_parts: true,
        parse: Some(Arc::new(parse_settings_text)),
        write_source: Some("agent_account_settings".to_owned()),
        ..DeriveJson::new(|source, current, context: &mut DeriveContext| {
            derive_claude_settings(source, current, context)
        })
    };
    let (source, target, memory) = (machine.clone(), machine.clone(), machine.clone());
    let state = DeriveJson {
        source_path: Some(Arc::new(move |home| {
            claude_state_path_for_home(&source, home)
        })),
        target_path: Some(Arc::new(move |account| {
            target.join(&[account, ".claude.json"])
        })),
        user_parts: Some(Arc::new(claude_user_config_parts)),
        lock: Some(lock.file_lock()),
        ..DeriveJson::new(derive_claude_account_state)
    };
    // An import, because Claude reads the memory of `~/.claude` for each project below the user's folder already.
    // A copy would be read as a second one.
    let memory = move |home: &str| {
        if is_default_claude_home(&memory, home) {
            return Some("@~/.claude/CLAUDE.md\n".to_owned());
        }
        memory
            .disk
            .read_text(&memory.join(&[home, "CLAUDE.md"]))
            .ok()
    };
    let mut entries: Vec<SharedEntry> = folders(CONVERSATION_FOLDERS, true)
        .chain(folders(SETUP_FOLDERS, false))
        .collect();
    entries.extend([
        entry("plans", SharedHow::OwnDir),
        entry(
            "history.jsonl",
            SharedHow::HardlinkFile {
                holds: HardlinkHolds::PromptHistory,
            },
        ),
        entry("settings.json", SharedHow::DeriveJson(Box::new(settings))),
        entry(
            "keybindings.json",
            SharedHow::CopyFile(CopyFile {
                report_replaced: true,
                ..CopyFile::default()
            }),
        ),
        entry("CLAUDE.md", SharedHow::Text(Arc::new(memory))),
        entry(".claude.json", SharedHow::DeriveJson(Box::new(state))),
    ]);
    entries
}

impl ClaudeAccounts {
    #[must_use]
    pub fn new(
        machine: Machine,
        cli: Arc<ClaudeCli>,
        versions: Arc<ClaudeCliVersions>,
        lock: ClaudeJsonLock,
        read_file_tracked: ReadFileTracked,
        rename_with_retry: SharedRename,
    ) -> Self {
        Self {
            machine,
            cli,
            versions,
            lock,
            read_file_tracked,
            rename_with_retry,
            logins: Mutex::default(),
        }
    }

    /// The `.claude.json` of a home, or of the one the agent uses by itself.
    fn state_path(&self, home: Option<&str>) -> String {
        let own = home.is_none().then(|| claude_home_dir(&self.machine));
        claude_state_path_for_home(&self.machine, home.or(own.as_deref()).unwrap_or_default())
    }

    /// `None` for a file that is missing or half written.
    async fn state(&self, home: Option<&str>) -> Option<Value> {
        let (path, read) = (self.state_path(home), Arc::clone(&self.read_file_tracked));
        let parsed = self
            .machine
            .blocking(move |_| json::parse(&read(&path).ok()?));
        parsed.await
    }

    /// The file is long and this is asked at each end of a turn, so one that did not change is not read again.
    fn home_login(&self, home: Option<&str>) -> Option<HomeIdentity> {
        let path = self.state_path(home);
        let stat = self.machine.disk.stat(&path).ok()?;
        if let Some((modified_ns, size, login)) = locked(&self.logins).get(&path)
            && (*modified_ns, *size) == (stat.modified_ns, stat.size)
        {
            return login.clone();
        }
        let login = claude_state_login(&json::parse(&(self.read_file_tracked)(&path).ok()?)?);
        locked(&self.logins).insert(path, (stat.modified_ns, stat.size, login.clone()));
        login
    }

    /// The file a sign-in writes. macOS keeps the login in the Keychain, so there is none to watch.
    fn login_files(&self, home: Option<&str>) -> Vec<String> {
        if self.machine.platform == Platform::MacOs {
            return Vec::new();
        }
        let own = home.is_none().then(|| claude_home_dir(&self.machine));
        let home = home.or(own.as_deref()).unwrap_or_default();
        vec![self.machine.join(&[home, ".credentials.json"])]
    }

    /// Asks who is signed in. A home where nobody is ends the run with a failure, and still prints its answer.
    async fn identify(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<AccountIdentity, IdentifyError> {
        let environment = home_environment(home);
        let ran = self.cli.run(
            cli_path,
            &["auth", "status"],
            STATUS_TIMEOUT,
            environment.as_ref(),
        );
        let (output, failure) = match ran.await {
            Ok(output) => (output, None),
            Err(error) => (error.printed().to_owned(), Some(error)),
        };
        let Some(identity) = parse_claude_auth_status(&output) else {
            let error = match failure {
                Some(failure) => IdentityReadError {
                    run_failure: Some(failure.run_failure()),
                    cause: Some(Box::new(failure)),
                    ..IdentityReadError::new(IdentityReadReason::RunFailed)
                },
                None => IdentityReadError {
                    output: Some(describe_unreadable_cli_output(&output)),
                    ..IdentityReadError::new(IdentityReadReason::Unreadable)
                },
            };
            return Err(error.into());
        };
        if !identity.signed_in {
            return Ok(identity);
        }
        // The name the user knows the plan by, once Claude has it.
        let state = self.state(home).await;
        let plan = state.as_ref().and_then(claude_plan_display_name);
        Ok(AccountIdentity {
            plan: plan.or(identity.plan),
            ..identity
        })
    }

    /// Lets Claude read its usage again, which costs no turn, and takes it from the file Claude keeps it in. What it
    /// prints has the same numbers as prose.
    async fn read_idle_usage(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<IdleUsageReading, UsageReadError> {
        if !self.versions.takes_safe_mode(cli_path) {
            return Err(EmptyUsageReadError::new(EmptyUsageReadReason::CliTooOld).into());
        }
        let environment = home_environment(home);
        let arguments = ["-p", "/usage", "--no-session-persistence", SAFE_MODE_FLAG];
        let ran = self
            .cli
            .run(cli_path, &arguments, USAGE_TIMEOUT, environment.as_ref());
        if let Err(error) = ran.await {
            // The text of a run may name a folder. Its first line stays in the log here.
            let text = error.to_string();
            let line = text.split('\n').next().unwrap_or_default();
            tracing::warn!("[ACCOUNTS] Claude usage run failed: {line}");
            return Err(EmptyUsageReadError {
                run_failure: Some(error.run_failure()),
                cause: Some(Box::new(error)),
                ..EmptyUsageReadError::new(EmptyUsageReadReason::RunFailed)
            }
            .into());
        }
        let Some(state) = self.state(home).await else {
            return Err(EmptyUsageReadError::new(EmptyUsageReadReason::StateUnreadable).into());
        };
        let now_ms = self.machine.clock.now_ms();
        read_claude_cached_usage(&state, now_ms, IDLE_USAGE_MAX_AGE_MS, &self.machine.zone)
    }

    /// Runs one short turn, to see whether Claude takes the account. A refused one ends with a failure, and still prints
    /// its answer.
    async fn check_plan(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<PlanCheck, PlanCheckFailure> {
        if !self.versions.takes_safe_mode(cli_path) {
            return Err(PlanCheckError::default().into());
        }
        let environment = home_environment(home);
        let arguments = [
            "-p",
            "hi",
            "--output-format",
            "json",
            "--no-session-persistence",
            SAFE_MODE_FLAG,
        ];
        let ran = self.cli.run(
            cli_path,
            &arguments,
            PLAN_CHECK_TIMEOUT,
            environment.as_ref(),
        );
        let (output, failure) = match ran.await {
            Ok(output) => (output, None),
            Err(error) => (error.printed().to_owned(), Some(error)),
        };
        parse_claude_plan_check(&output).ok_or_else(|| {
            let cause = failure.map(|failure| Box::new(failure) as _);
            PlanCheckError { cause }.into()
        })
    }

    /// `CLAUDE_ACCOUNT_SUPPORT`
    #[must_use]
    pub fn support(self: &Arc<Self>) -> FolderAccountSupport {
        let home_of = |home: fn(&Machine) -> String| -> HomeOf {
            let machine = self.machine.clone();
            Arc::new(move || home(&machine))
        };
        let owned =
            |words: &[&str]| -> Vec<String> { words.iter().map(|&word| word.to_owned()).collect() };
        let (identify, usage, check) = (Arc::clone(self), Arc::clone(self), Arc::clone(self));
        let (login, files, carry) = (Arc::clone(self), Arc::clone(self), Arc::clone(self));
        FolderAccountSupport {
            base: AccountSupportBase {
                overriding_credential_env_vars: owned(&[
                    "ANTHROPIC_API_KEY",
                    "ANTHROPIC_AUTH_TOKEN",
                    "CLAUDE_CODE_OAUTH_TOKEN",
                    "ANTHROPIC_PROFILE",
                ]),
                // Claude has the same word for a moment too many asked at once. The account's usage tells the two apart.
                is_usage_limit_failure: Some(Arc::new(|detail| detail.contains("rate_limit"))),
                is_plan_refusal: Some(Arc::new(is_claude_plan_refusal)),
                usage_windows: Some(usage_windows()),
            },
            account_env: Arc::new(|account, _| {
                IndexMap::from([(HOME_VARIABLE.to_owned(), account.to_owned())])
            }),
            home_env_vars: owned(&[HOME_VARIABLE]),
            default_home: home_of(claude_home_dir),
            builtin_home: Some(home_of(builtin_claude_home_dir)),
            account_data_subfolder: None,
            login_args: owned(&["auth", "login"]),
            login_email_args: Some(Arc::new(|email| {
                vec!["--email".to_owned(), email.to_owned()]
            })),
            read_home_identity: Some(Arc::new(move |home| {
                let (accounts, home) = (Arc::clone(&login), home.map(str::to_owned));
                Box::pin(async move {
                    let machine = accounts.machine.clone();
                    machine
                        .blocking(move |_| accounts.home_login(home.as_deref()))
                        .await
                })
            })),
            login_files: Some(Arc::new(move |home| files.login_files(home))),
            login_is_interactive: false,
            home_logins_kept_apart: true,
            shared_entries: shared_entries(&self.machine, &self.lock),
            carry_conversation: Some(Arc::new(move |input| {
                let accounts = Arc::clone(&carry);
                Box::pin(async move {
                    let machine = accounts.machine.clone();
                    let carried = machine.blocking(move |machine| {
                        carry_claude_conversation(machine, &input, &*accounts.rename_with_retry)
                    });
                    Ok(carried.await?)
                })
            })),
            conversations_stay_on_account: false,
            unproven: false,
            is_conversation_refusal: None,
            identify: Arc::new(move |cli_path, home| {
                let accounts = Arc::clone(&identify);
                let (cli_path, home) = (cli_path.to_owned(), home.map(str::to_owned));
                Box::pin(async move { accounts.identify(&cli_path, home.as_deref()).await })
            }),
            read_idle_usage: Some(Arc::new(move |cli_path, home| {
                let accounts = Arc::clone(&usage);
                let (cli_path, home) = (cli_path.to_owned(), home.map(str::to_owned));
                Box::pin(async move {
                    accounts
                        .read_idle_usage(&cli_path, home.as_deref())
                        .await
                        .map(Some)
                })
            })),
            check_plan: Some(Arc::new(move |cli_path, home| {
                let accounts = Arc::clone(&check);
                let (cli_path, home) = (cli_path.to_owned(), home.map(str::to_owned));
                Box::pin(async move { accounts.check_plan(&cli_path, home.as_deref()).await })
            })),
        }
    }
}

/// Every window a Claude plan can have.
fn usage_windows() -> Vec<AgentUsageWindowShape> {
    let windows = RATE_LIMIT_WINDOWS
        .iter()
        .map(|window| AgentUsageWindowShape {
            id: window.id.to_owned(),
            label: window.label.to_owned(),
            icon_kind: window.icon_kind.into(),
            window_duration_seconds: Some(window.window_duration_seconds.into()),
        });
    windows.collect()
}
