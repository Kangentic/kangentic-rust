//! `accounts.ts`: who is signed in to Codex, and what a second account would share with the first.
//!
//! [`CodexAccounts::support`] is built and not offered, as in the original: no second login was there to try it.
//! Only the login of a session is read, for the reports about a missing session id.
//!
//! `CODEX_HOME` moves everything, so an account keeps its own login and links the folders that hold conversations.
//! Each account has its own database. One that was shared broke the resume of a conversation.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use kangentic_agent_common::agent::cli::cli_print::{CliRuns, CliStart, stop_cli};
use kangentic_agent_common::process::{ChildEvent, ExitStatus, NodeError};
use kangentic_agent_common::utility_process::off_main_exec::{ExecFailureKind, ExecRunFailure};
use kangentic_agent_launch::accounts::{
    AccountIdentity, AccountSupportBase, CopyFile, FolderAccountSupport, HardlinkHolds,
    IdentifyError, IdentityReadError, IdentityReadReason, SharedEntry, SharedHow,
};
use kangentic_agent_launch::bounded::bounded_wait;
use kangentic_shared_domain::js;
use kangentic_shared_types::{SessionIdLoginEvidence, StoredCliTarget};
use serde_json::Value;

use super::config_toml::codex_home_dir;
use crate::Machine;
use crate::json::{Record, filled_text, object, parse_record, text};
use crate::shared::{filled, js_regex};

const CONVERSATION_FOLDERS: [&str; 5] = [
    "sessions",
    "archived_sessions",
    "generated_images",
    "attachments",
    "thread-writer-locks",
];
const SETUP_FOLDERS: [&str; 5] = ["rules", "skills", "agents", "themes", "plugins"];
const COPIED_FILES: [&str; 6] = [
    "AGENTS.md",
    "AGENTS.override.md",
    "hooks.json",
    "environments.toml",
    "managed_config.toml",
    ".env",
];
const HOME_VARIABLES: [&str; 2] = ["CODEX_HOME", "CODEX_SQLITE_HOME"];
const LOGIN_STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// `withoutSqliteHome(configToml)`: without the key that would put every account on one database. Only a key above
/// the first table is that one.
#[must_use]
pub fn without_sqlite_home(config_toml: &str) -> String {
    let mut is_in_table = false;
    let kept = config_toml.split('\n').filter(|line| {
        is_in_table |= js_regex!(r"^\s*\[").is_match(line);
        is_in_table || !js_regex!(r"^\s*sqlite_home\s*=").is_match(line)
    });
    kept.collect::<Vec<_>>().join("\n")
}

/// `SHARED_ENTRIES`
fn shared_entries() -> Vec<SharedEntry> {
    let entry = |name: &str, how: SharedHow| SharedEntry {
        name: name.to_owned(),
        how,
    };
    let folder = |name: &str, conversation_bearing: bool| {
        let how = SharedHow::LinkDir {
            conversation_bearing,
            only_on: None,
        };
        entry(name, how)
    };
    let mut entries: Vec<SharedEntry> = CONVERSATION_FOLDERS.map(|name| folder(name, true)).into();
    entries.extend(SETUP_FOLDERS.map(|name| folder(name, false)));
    // Codex adds to these in place, so a hard link holds. It saves `config.toml` by a rename, so that is a copy.
    let history = SharedHow::HardlinkFile {
        holds: HardlinkHolds::PromptHistory,
    };
    let thread_names = SharedHow::HardlinkFile {
        holds: HardlinkHolds::Other,
    };
    let config = SharedHow::CopyFile(CopyFile {
        transform: Some(Arc::new(without_sqlite_home)),
        ..CopyFile::default()
    });
    entries.extend([
        entry("history.jsonl", history),
        entry("session_index.jsonl", thread_names),
        entry("config.toml", config),
    ]);
    entries.extend(COPIED_FILES.map(|name| entry(name, SharedHow::CopyFile(CopyFile::default()))));
    entries
}

/// `Buffer.from(text, 'base64url')`: either alphabet, and what is in neither is passed over.
fn from_base64(text: &str) -> Vec<u8> {
    let config = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true);
    let mut digits: Vec<u8> = text
        .bytes()
        .filter_map(|byte| match byte {
            b'+' => Some(b'-'),
            b'/' => Some(b'_'),
            _ => (byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')).then_some(byte),
        })
        .collect();
    // One digit alone is less than a byte.
    if digits.len() % 4 == 1 {
        digits.pop();
    }
    GeneralPurpose::new(&base64::alphabet::URL_SAFE, config)
        .decode(digits)
        .unwrap_or_default()
}

/// `jwtClaims(token)`: what a login token says. It is never kept or logged.
fn jwt_claims(token: Option<&Value>) -> Option<Record> {
    let payload = token?.as_str()?.split('.').nth(1)?;
    parse_record(&String::from_utf8_lossy(&from_base64(filled(Some(
        payload,
    ))?)))
}

/// `planName(planType)`: `edu_plus` is shown as "Edu plus".
fn plan_name(plan_type: Option<&str>) -> Option<String> {
    let plan_type = filled(plan_type).filter(|plan| *plan != "unknown")?;
    let words = js_regex!("[_-]+").replace_all(plan_type, " ");
    let mut letters = js::trim(&words).chars();
    let first = letters.next().map(|letter| match letter.len_utf16() {
        1 => letter.to_uppercase().to_string(),
        // `charAt(0)` is half of it, which has no capital.
        _ => letter.to_string(),
    });
    Some(first.unwrap_or_default() + letters.as_str())
}

const fn signed_in(
    is_signed_in: bool,
    email: Option<String>,
    plan: Option<String>,
) -> AccountIdentity {
    AccountIdentity {
        signed_in: is_signed_in,
        email,
        org_id: None,
        plan,
        has_subscription: None,
    }
}

/// `identifyCodexAuthFile(text)`: whose login an `auth.json` holds. A login by key names nobody. `None` when it is no
/// login.
#[must_use]
pub fn identify_codex_auth_file(auth_file: &str) -> Option<AccountIdentity> {
    let parsed = parse_record(auth_file)?;
    let tokens = object(&parsed, "tokens");
    if let Some(claims) = tokens.and_then(|tokens| jwt_claims(tokens.get("id_token"))) {
        let of_profile = || text(object(&claims, "https://api.openai.com/profile")?, "email");
        let email = text(&claims, "email")
            .or_else(of_profile)
            .map(str::to_owned);
        let auth = object(&claims, "https://api.openai.com/auth");
        let plan = plan_name(auth.and_then(|auth| text(auth, "chatgpt_plan_type")));
        return Some(signed_in(true, email, plan));
    }
    let has_login = tokens.is_some() || filled_text(&parsed, "OPENAI_API_KEY").is_some();
    has_login.then(|| signed_in(true, None, None))
}

/// What `codex login status` ended with.
enum LoginStatus {
    SignedIn(bool),
    /// It gave no answer.
    NoAnswer {
        kind: ExecFailureKind,
        exit_code: Option<i64>,
        cause: Option<NodeError>,
    },
}

impl LoginStatus {
    const fn no_answer(kind: ExecFailureKind) -> Self {
        Self::NoAnswer {
            kind,
            exit_code: None,
            cause: None,
        }
    }

    fn of_exit(status: &ExitStatus) -> Self {
        match status.code {
            Some(0) => Self::SignedIn(true),
            Some(1) => Self::SignedIn(false),
            Some(code) => Self::NoAnswer {
                kind: ExecFailureKind::ExitCode,
                exit_code: Some(code),
                cause: None,
            },
            None => Self::no_answer(ExecFailureKind::Signal),
        }
    }
}

/// Asks Codex who is signed in to a home.
#[derive(Clone)]
pub struct CodexAccounts {
    pub machine: Machine,
    pub runs: Arc<CliRuns>,
}

impl std::fmt::Debug for CodexAccounts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CodexAccounts")
            .finish_non_exhaustive()
    }
}

impl CodexAccounts {
    /// `codexLoginStatus(cliPath, home)`: for a login that is not in `auth.json`, such as one in a keyring.
    async fn login_status(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<LoginStatus, IdentifyError> {
        let home_variables = filled(home)
            .into_iter()
            .flat_map(|home| HOME_VARIABLES.map(|name| (name.to_owned(), Some(home.to_owned()))));
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            args: vec!["login".to_owned(), "status".to_owned()],
            cwd: self.machine.temp.clone(),
            env: home_variables.collect(),
            cli_target: None,
        };
        let started = self.runs.spawn_cli(&start);
        let mut run = started.map_err(|error| IdentifyError::Other(Box::new(error)))?;
        let answer = pin!(async {
            loop {
                match run.child.events.recv().await {
                    Some(ChildEvent::Exit(status)) => break LoginStatus::of_exit(&status),
                    Some(ChildEvent::Failed(error)) => {
                        break LoginStatus::NoAnswer {
                            kind: ExecFailureKind::SpawnError,
                            exit_code: None,
                            cause: Some(error),
                        };
                    }
                    Some(_) => {}
                    None => std::future::pending().await,
                }
            }
        });
        if let Some(status) = bounded_wait(answer, LOGIN_STATUS_TIMEOUT).await {
            return Ok(status);
        }
        stop_cli(&run.stopper);
        Ok(LoginStatus::no_answer(ExecFailureKind::Timeout))
    }

    /// `identifyCodexAccount(cliPath, home)`: who is signed in to a home, or to Codex's own.
    ///
    /// # Errors
    /// When Codex gave no answer, which does not mean that nobody is signed in.
    pub async fn identify(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<AccountIdentity, IdentifyError> {
        let own_home = home.map(str::to_owned);
        let read = move |machine: &Machine| {
            let home = own_home.unwrap_or_else(|| codex_home_dir(machine, None));
            machine
                .disk
                .read_text(&machine.platform.join(&[&home, "auth.json"]))
        };
        let auth_file = self.machine.blocking(read).await;
        if let Some(identity) = auth_file
            .ok()
            .and_then(|text| identify_codex_auth_file(&text))
        {
            return Ok(identity);
        }
        match self.login_status(cli_path, home).await? {
            LoginStatus::SignedIn(is_signed_in) => Ok(signed_in(is_signed_in, None, None)),
            LoginStatus::NoAnswer {
                kind,
                exit_code,
                cause,
            } => Err(IdentityReadError {
                cause: cause.map(|cause| Box::new(cause) as _),
                run_failure: Some(ExecRunFailure { kind, exit_code }),
                ..IdentityReadError::new(IdentityReadReason::RunFailed)
            }
            .into()),
        }
    }

    /// `codexLoginEvidence(options)`: whether the home a session ran in holds a login. Unknown for a Codex in a
    /// distro or on a host, whose home is not here.
    pub async fn login_evidence(
        &self,
        cli_path: Option<&str>,
        cli_target: Option<&StoredCliTarget>,
        account_home: Option<&str>,
    ) -> SessionIdLoginEvidence {
        let Some(cli_path) = filled(cli_path).filter(|_| cli_target.is_none()) else {
            return SessionIdLoginEvidence::Unknown;
        };
        match self.identify(cli_path, account_home).await {
            Ok(identity) if identity.signed_in => SessionIdLoginEvidence::SignedIn,
            Ok(_) => SessionIdLoginEvidence::SignedOut,
            Err(_) => SessionIdLoginEvidence::Unknown,
        }
    }

    /// `CODEX_ACCOUNT_SUPPORT`. The adapter does not offer it, so Codex has no accounts in the app.
    #[must_use]
    pub fn support(&self) -> FolderAccountSupport {
        let (machine, accounts) = (self.machine.clone(), self.clone());
        let is_refusal = |detail: &str| {
            js_regex!("encrypted content|organization_id did not match", "i").is_match(detail)
        };
        FolderAccountSupport {
            base: AccountSupportBase {
                // Codex takes these ahead of a login.
                overriding_credential_env_vars: ["CODEX_ACCESS_TOKEN", "CODEX_API_KEY"]
                    .map(str::to_owned)
                    .into(),
                ..AccountSupportBase::default()
            },
            account_env: Arc::new(|folder, _| {
                let variables = HOME_VARIABLES.map(|name| (name.to_owned(), folder.to_owned()));
                variables.into_iter().collect()
            }),
            home_env_vars: HOME_VARIABLES.map(str::to_owned).into(),
            default_home: Arc::new(move || codex_home_dir(&machine, None)),
            builtin_home: None,
            account_data_subfolder: None,
            login_args: vec!["login".to_owned()],
            login_email_args: None,
            read_home_identity: None,
            login_files: None,
            login_is_interactive: false,
            home_logins_kept_apart: false,
            shared_entries: shared_entries(),
            carry_conversation: None,
            // A rollout holds text only the login that made it can read.
            conversations_stay_on_account: true,
            unproven: true,
            is_conversation_refusal: Some(Arc::new(is_refusal)),
            identify: Arc::new(move |cli_path, home| {
                let (accounts, cli_path) = (accounts.clone(), cli_path.to_owned());
                let home = home.map(str::to_owned);
                Box::pin(async move { accounts.identify(&cli_path, home.as_deref()).await })
            }),
            read_idle_usage: None,
            check_plan: None,
        }
    }
}
