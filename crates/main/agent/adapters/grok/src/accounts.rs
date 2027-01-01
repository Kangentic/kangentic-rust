//! `accounts.ts`: accounts of Grok, each a folder with a login of its own, and what each has left of its plan.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_print::{CliRuns, CliStart, stop_cli};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::process::ChildEvent;
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_common::utility_process::off_main_cli::OffMainChild;
use kangentic_agent_launch::accounts::{
    AccountIdentity, AccountSupportBase, FolderAccountSupport, IdleUsageReading,
    UnreadableUsageError, UsageReadError, unreadable_usage_keys_of,
};
use kangentic_agent_launch::bounded::bounded_wait;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, RateLimitWindow, RateLimitWindowIconKind};
use serde_json::{Value, json};

use super::session_paths::grok_home_directory;
use crate::json::{Record, filled_text, is_truthy, object, parse, parse_record, text};
use crate::text::filled;
use crate::{Machine, blocking};

const AUTH_PATH_VARIABLE: &str = "GROK_AUTH_PATH";
const AUTH_FILE: &str = "auth.json";
const BILLING_READ_TIMEOUT: Duration = Duration::from_secs(20);

/// `identifyGrokAuthFile(text)`: whether a login is in it, and whose. `None` is a file that is not there.
#[must_use]
pub fn identify_grok_auth_file(auth_file: Option<&str>) -> AccountIdentity {
    let parsed = auth_file.and_then(parse_record).unwrap_or_default();
    let entries = js::in_property_order(&parsed).into_iter();
    let logins = entries.filter_map(|(_, entry)| entry.as_object());
    let logins: Vec<&Record> = logins
        .filter(|entry| filled_text(entry, "key").is_some())
        .collect();
    let email = logins.iter().find_map(|entry| filled_text(entry, "email"));
    AccountIdentity {
        signed_in: !logins.is_empty(),
        email: email.map(str::to_owned),
        org_id: None,
        plan: None,
        has_subscription: None,
    }
}

/// `parseGrokBilling(result)`: the one window Grok has. `None` when the answer is not in the form it had.
#[must_use]
pub fn parse_grok_billing(machine: &Machine, result: &Value) -> Option<Vec<RateLimitWindow>> {
    let config = object(result.as_object()?, "config")?;
    let no_period = Record::new();
    let period = object(config, "currentPeriod").unwrap_or(&no_period);
    let time_of = |of_period: &str, of_config: &str| {
        let written = text(period, of_period).or_else(|| text(config, of_config))?;
        js::parse_date(written, &machine.time_zone).map(|time| time as f64)
    };
    let start = time_of("start", "billingPeriodStart");
    let end = time_of("end", "billingPeriodEnd");
    let used = config.get("creditUsagePercent").and_then(Value::as_f64);
    let is_weekly = text(period, "type").is_some_and(|kind| kind.to_uppercase().contains("WEEK"));
    let label = if is_weekly {
        "7d weekly"
    } else {
        "Plan credits"
    };
    let duration = start.zip(end).filter(|(start, end)| end > start);
    Some(vec![RateLimitWindow {
        id: "grok-credits".to_owned(),
        label: label.to_owned(),
        icon_kind: RateLimitWindowIconKind::Period.into(),
        used_percentage: Number::new(used.unwrap_or(0.0).clamp(0.0, 100.0)),
        resets_at: Number::new(end.map_or(0.0, |end| (end / 1000.0).floor())),
        agent: None,
        account_id: None,
        window_duration_seconds: duration
            .map(|(start, end)| Number::new(js::round((end - start) / 1000.0))),
        generation: None,
    }])
}

/// Asks Grok about a home's login.
#[derive(Clone)]
pub struct GrokAccounts {
    pub machine: Machine,
    pub runs: Arc<CliRuns>,
    /// `os.tmpdir()`, where Grok is asked, because no project has a say there.
    pub temporary_directory: String,
}

impl GrokAccounts {
    /// `ownAuthPath()`
    fn own_auth_path(&self) -> String {
        let machine = &self.machine;
        let environment = (machine.environment)();
        let set = variable(&environment, AUTH_PATH_VARIABLE, machine.platform).map(js::trim);
        match filled(set) {
            Some(path) => machine.platform.resolve(&[path]),
            None => self.auth_path_in(&grok_home_directory(machine, None)),
        }
    }

    fn auth_path_in(&self, home: &str) -> String {
        self.machine.platform.join(&[home, AUTH_FILE])
    }

    /// `identifyGrokAccount(cliPath, home)`: who is signed in to a home, or to Grok's own.
    #[must_use]
    pub fn identify(&self, home: Option<&str>) -> AccountIdentity {
        let path =
            filled(home).map_or_else(|| self.own_auth_path(), |home| self.auth_path_in(home));
        identify_grok_auth_file(self.machine.disk.read_text(&path).ok().as_deref())
    }

    /// `readGrokBilling(cliPath, home)`: what Grok answers about its plan. `None` when it gives no answer.
    async fn read_billing(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<Option<Value>, UsageReadError> {
        let auth_path = filled(home).map(|home| self.auth_path_in(home));
        let env = auth_path.map(|path| (AUTH_PATH_VARIABLE.to_owned(), Some(path)));
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            args: ["agent", "--no-leader", "stdio"].map(str::to_owned).into(),
            cwd: self.temporary_directory.clone(),
            env: env.into_iter().collect(),
            cli_target: None,
        };
        let started = self.runs.spawn_cli(&start);
        let mut run = started.map_err(|error| UsageReadError::Other(Box::new(error)))?;
        let answer = bounded_wait(ask_for_billing(&mut run), BILLING_READ_TIMEOUT).await;
        stop_cli(&run.stopper);
        Ok(answer.flatten())
    }

    /// `readGrokIdleUsage(cliPath, home)`
    ///
    /// # Errors
    /// When Grok cannot be started, or its answer is not in the form it had.
    pub async fn read_idle_usage(
        &self,
        cli_path: &str,
        home: Option<&str>,
    ) -> Result<Option<IdleUsageReading>, UsageReadError> {
        let Some(result) = self.read_billing(cli_path, home).await? else {
            return Ok(None);
        };
        match parse_grok_billing(&self.machine, &result) {
            // Without the time of the read, because a percentage that Grok leaves out is taken as 0 here. That guess must
            // never look like an early reset.
            Some(windows) => Ok(Some(windows.into())),
            None => {
                let keys = match &result {
                    Value::Object(result) => unreadable_usage_keys_of(result),
                    Value::String(_) => "string".to_owned(),
                    Value::Number(_) => "number".to_owned(),
                    Value::Bool(_) => "boolean".to_owned(),
                    Value::Array(_) | Value::Null => "object".to_owned(),
                };
                Err(UsageReadError::Unreadable(UnreadableUsageError { keys }))
            }
        }
    }

    /// `GROK_ACCOUNT_SUPPORT`. The adapter does not offer it yet, as in the original.
    #[must_use]
    pub fn support(&self) -> FolderAccountSupport {
        static USAGE_LIMIT: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(
                "rate_limit|invalid_request|out of credits|usage limit|credit limit|spending cap|spending-limit|usage-exhausted",
                "i",
            )
        });
        let (for_environment, for_identity, for_usage) = (self.clone(), self.clone(), self.clone());
        let machine = self.machine.clone();
        let credential_variables = [
            "GROK_AUTH",
            "GROK_AUTH_PROVIDER_COMMAND",
            "GROK_DEPLOYMENT_KEY",
        ];
        FolderAccountSupport {
            base: AccountSupportBase {
                overriding_credential_env_vars: credential_variables.map(str::to_owned).into(),
                is_usage_limit_failure: Some(Arc::new(|detail| USAGE_LIMIT.is_match(detail))),
                ..AccountSupportBase::default()
            },
            account_env: Arc::new(move |account_folder, _| {
                let auth_path = for_environment.auth_path_in(account_folder);
                IndexMap::from([(AUTH_PATH_VARIABLE.to_owned(), auth_path)])
            }),
            home_env_vars: vec![AUTH_PATH_VARIABLE.to_owned()],
            default_home: Arc::new(move || grok_home_directory(&machine, None)),
            builtin_home: None,
            account_data_subfolder: None,
            login_args: vec!["login".to_owned()],
            login_email_args: None,
            read_home_identity: None,
            login_files: None,
            login_is_interactive: false,
            home_logins_kept_apart: false,
            shared_entries: Vec::new(),
            carry_conversation: None,
            conversations_stay_on_account: false,
            unproven: true,
            is_conversation_refusal: None,
            identify: Arc::new(move |_cli_path, home| {
                let (accounts, home) = (for_identity.clone(), home.map(str::to_owned));
                Box::pin(
                    async move { Ok(blocking(move || accounts.identify(home.as_deref())).await) },
                )
            }),
            read_idle_usage: Some(Arc::new(move |cli_path, home| {
                let (accounts, cli_path) = (for_usage.clone(), cli_path.to_owned());
                let home = home.map(str::to_owned);
                Box::pin(async move { accounts.read_idle_usage(&cli_path, home.as_deref()).await })
            })),
            check_plan: None,
        }
    }
}

fn request(id: u32, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// A conversation with `grok agent stdio`, one line of JSON for each message. `None` when it ends without an answer
/// or answers with an error.
async fn ask_for_billing(run: &mut OffMainChild) -> Option<Value> {
    let handle = &run.child.handle;
    let send =
        |message: &Value| handle.write_stdin(format!("{}\n", js::stringify(message)).as_bytes());
    let files = json!({ "readTextFile": false, "writeTextFile": false });
    let client = json!({ "fs": files, "terminal": false });
    let hello = json!({ "protocolVersion": 1, "clientCapabilities": client });
    send(&request(1, "initialize", hello));
    let mut unread = String::new();
    loop {
        match run.child.events.recv().await? {
            ChildEvent::Stdout(chunk) => unread.push_str(&String::from_utf8_lossy(&chunk)),
            ChildEvent::Failed(_) | ChildEvent::Exit(_) | ChildEvent::Close(_) => return None,
            ChildEvent::Spawned | ChildEvent::Stderr(_) | ChildEvent::StdinFailed(_) => continue,
        }
        while let Some((line, rest)) = unread.split_once('\n') {
            let message = parse(js::trim(line));
            unread = rest.to_owned();
            let Some(Value::Object(mut message)) = message else {
                continue;
            };
            // One with a method is a message of Grok's own, not an answer.
            if text(&message, "method").is_some() {
                continue;
            }
            let id = message.get("id").and_then(Value::as_f64);
            let is_error = is_truthy(message.get("error"));
            if id == Some(1.0) {
                if is_error {
                    return None;
                }
                send(&request(2, "_x.ai/billing", json!({})));
            } else if id == Some(2.0) {
                let result = message.remove("result").filter(|result| !result.is_null());
                return result.filter(|_| !is_error);
            }
        }
    }
}
