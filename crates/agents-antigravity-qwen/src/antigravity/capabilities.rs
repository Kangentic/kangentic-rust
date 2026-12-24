//! `capability-discovery.ts` and `login-evidence.ts`: what the user's agy can do, asked of agy itself.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::FutureExt;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::{CliRunError, CliTarget, CliTargets, ExecCliOptions};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_shared_domain::utils::quote_cmd_executable;
use kangentic_shared_types::{AgentCapabilities, SessionIdLoginEvidence, StoredCliTarget};
use serde::Serialize;

use crate::js;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const MODELS_TIMEOUT: Duration = Duration::from_secs(10);
const LOGIN_STATUS_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const DOCUMENTED_EFFORT_LEVELS: [&str; 3] = ["low", "medium", "high"];

/// `AntigravityHelpFeatures`: what `agy --help` lists that a launch depends on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelpFeatures {
    /// `--settings`
    pub session_settings: bool,
    /// The values of `--mode`.
    pub modes: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub login_command: bool,
}

/// What the help says about a flag. `None` for one it does not list.
fn help_line_of<'help>(help_text: &'help str, flag: &str) -> Option<&'help str> {
    let line = JsRegex::new(&format!(r"^[ \t]*{flag}(?:[ \t]+(.*?))?\r?$"), "m");
    let found = line.captures(help_text)?;
    Some(found.get(1).map_or("", |rest| rest.as_str()))
}

/// `parseEffortLevels(helpText)`
#[must_use]
pub fn parse_effort_levels(help_text: &str) -> Option<Vec<String>> {
    static LISTED: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\(([a-z]+(?:\|[a-z]+)+)\)", ""));
    let line = help_line_of(help_text, "--effort")?;
    let levels = LISTED.group(line, 1).map_or_else(
        || DOCUMENTED_EFFORT_LEVELS.to_vec(),
        |listed| listed.split('|').collect(),
    );
    Some(levels.into_iter().map(str::to_owned).collect())
}

/// `parseHelpFeatures(helpText)`
#[must_use]
pub fn parse_help_features(help_text: &str) -> HelpFeatures {
    static LISTED: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\(([a-z-]+(?:,\s*[a-z-]+)+)\)", ""));
    static COMMA: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r",\s*", ""));
    let modes = help_line_of(help_text, "--mode").and_then(|line| LISTED.group(line, 1));
    HelpFeatures {
        session_settings: help_line_of(help_text, "--settings").is_some(),
        modes: modes.map_or_else(Vec::new, |modes| {
            COMMA.split(modes).into_iter().map(str::to_owned).collect()
        }),
        login_command: help_line_of(help_text, "login").is_some(),
    }
}

/// `parseModelsOutput(stdout)`: the models by id, each with its name when it has one.
#[must_use]
pub fn parse_models_output(stdout: &str) -> (Vec<String>, IndexMap<String, String>) {
    static MODEL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(\S+)\t(.+)$", ""));
    static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n", ""));
    let mut models: Vec<String> = Vec::new();
    let mut display_names = IndexMap::new();
    for line in LINE_END.split(stdout) {
        let Some(found) = MODEL.captures(line) else {
            continue;
        };
        let part = |group| found.get(group).map_or("", |part| js::trim(part.as_str()));
        let (id, name) = (part(1), part(2));
        if id.is_empty() || models.iter().any(|model| model == id) {
            continue;
        }
        models.push(id.to_owned());
        if !name.is_empty() {
            display_names.insert(id.to_owned(), name.to_owned());
        }
    }
    (models, display_names)
}

/// What a run printed before it failed, when it ran at all.
fn printed_before_failing(error: &CliRunError) -> Option<(&str, &str)> {
    match error {
        CliRunError::Exec(ExecError::Failed(failure)) => Some((&failure.stdout, &failure.stderr)),
        CliRunError::Host(failure) => Some((&failure.stdout, &failure.stderr)),
        _ => None,
    }
}

/// `readAgyHelpText(run)`: agy has printed its help to either stream, and has ended badly after a whole one.
fn help_text_of(run: Result<ExecOutput, CliRunError>) -> Result<String, CliRunError> {
    let error = match run {
        Ok(output) => return Ok(format!("{}\n{}", output.stdout, output.stderr)),
        Err(error) => error,
    };
    let text = printed_before_failing(&error).map(|(stdout, stderr)| format!("{stdout}\n{stderr}"));
    text.filter(|text| !js::trim(text).is_empty()).ok_or(error)
}

/// Whether a failed `agy login --status` says that nobody is signed in.
fn says_signed_out(error: &CliRunError) -> bool {
    static SIGNED_OUT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^Error: not signed in; run '[^']+ login' to sign in\r?$", "m"));
    let CliRunError::Exec(ExecError::Failed(failure)) = error else {
        return false;
    };
    failure.exit_code == Some(1) && SIGNED_OUT.is_match(&failure.stderr)
}

#[derive(Default)]
struct Known {
    /// The last CLI that was read.
    capabilities: Option<(String, AgentCapabilities)>,
    in_flight: Option<(String, SharedAnswer<AgentCapabilities>)>,
    help_features: HashMap<String, HelpFeatures>,
}

struct Reader {
    off_main: Arc<OffMain>,
    targets: Arc<CliTargets>,
    platform: Platform,
    known: Mutex<Known>,
}

/// Asks agy what it can do, and keeps the answer. The app has one.
#[derive(Clone)]
pub struct AntigravityCapabilities(Arc<Reader>);

impl AntigravityCapabilities {
    #[must_use]
    pub fn new(off_main: Arc<OffMain>, targets: Arc<CliTargets>, platform: Platform) -> Self {
        Self(Arc::new(Reader {
            off_main,
            targets,
            platform,
            known: Mutex::default(),
        }))
    }

    /// `antigravityHelpFeatures(cliPath)`: `None` for a CLI whose help was not read yet.
    #[must_use]
    pub fn help_features(&self, cli_path: &str) -> Option<HelpFeatures> {
        self.0.known().help_features.get(cli_path).cloned()
    }

    /// Notes what a CLI's help lists, as a read of it does.
    pub fn note_help_features(&self, cli_path: &str, features: HelpFeatures) {
        let mut known = self.0.known();
        known.help_features.insert(cli_path.to_owned(), features);
    }

    /// `discoverAntigravityCapabilities(cliPath, forceRefresh)`: one read for all who ask while it runs. A forced
    /// one always reads for itself.
    pub async fn discover(&self, cli_path: &str, force_refresh: bool) -> AgentCapabilities {
        let reader = Arc::clone(&self.0);
        if force_refresh {
            return reader.read(cli_path).await;
        }
        let read = {
            let mut known = self.0.known();
            if let Some((_, capabilities)) = known.capabilities.as_ref().filter(|(path, _)| path == cli_path)
            {
                return capabilities.clone();
            }
            match &known.in_flight {
                Some((path, read)) if path == cli_path => read.clone(),
                _ => {
                    let path = cli_path.to_owned();
                    let read = async move { reader.read(&path).await }.boxed().shared();
                    known.in_flight = Some((cli_path.to_owned(), read.clone()));
                    read
                }
            }
        };
        let capabilities = read.clone().await;
        let mut known = self.0.known();
        if known
            .in_flight
            .as_ref()
            .is_some_and(|(_, in_flight)| in_flight.ptr_eq(&read))
        {
            known.in_flight = None;
        }
        capabilities
    }

    /// `antigravityLoginEvidence({ cliPath, cliTarget })`: only an agy on this computer that lists the command is
    /// asked. What it prints names the account, so none of it is logged.
    pub async fn login_evidence(
        &self,
        cli_path: Option<&str>,
        cli_target: Option<&StoredCliTarget>,
    ) -> SessionIdLoginEvidence {
        let has_command = |path: &&str| {
            self.help_features(path)
                .is_some_and(|features| features.login_command)
        };
        let Some(cli_path) = cli_path.filter(|_| cli_target.is_none()).filter(has_command) else {
            return SessionIdLoginEvidence::Unknown;
        };
        let run = self
            .0
            .run(cli_path, &["login", "--status"], LOGIN_STATUS_TIMEOUT, None);
        match run.await {
            Ok(_) => SessionIdLoginEvidence::SignedIn,
            Err(error) if says_signed_out(&error) => SessionIdLoginEvidence::SignedOut,
            Err(_) => SessionIdLoginEvidence::Unknown,
        }
    }
}

impl Reader {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `runCliStreams(cliPath, args, timeoutMs, target)`
    async fn run(
        &self,
        cli_path: &str,
        args: &[&str],
        timeout: Duration,
        target: Option<&CliTarget>,
    ) -> Result<ExecOutput, CliRunError> {
        let owned: Vec<String> = args.iter().map(|&argument| argument.to_owned()).collect();
        if let Some(target) = target {
            let options = ExecCliOptions {
                timeout,
                max_buffer: Some(MAX_OUTPUT_BYTES),
                ..ExecCliOptions::default()
            };
            return self.targets.exec_cli_for_target(target, &owned, options).await;
        }
        let options = ExecOptions {
            timeout: Some(timeout),
            max_buffer: Some(MAX_OUTPUT_BYTES),
            windows_hide: self.platform.is_windows(),
            ..ExecOptions::default()
        };
        let run = if self.platform.is_windows() {
            let command = format!("{} {}", quote_cmd_executable(cli_path), args.join(" "));
            self.off_main.exec_async(&command, options).await
        } else {
            self.off_main.exec_file_async(cli_path, &owned, options).await
        };
        run.map_err(CliRunError::Exec)
    }

    /// `readAntigravityCapabilities(cliPath)`. It never fails: an agy that cannot be asked can do nothing.
    async fn read(&self, cli_path: &str) -> AgentCapabilities {
        static MODEL_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"--model\s", ""));
        let mut capabilities = AgentCapabilities {
            supports_model_override: Some(false),
            effort_levels: Some(Vec::new()),
            ..AgentCapabilities::default()
        };
        let Ok(target) = self.targets.resolve_cli_target(Some(cli_path), true).await else {
            return capabilities;
        };
        let help = self
            .run(cli_path, &["--help"], HELP_TIMEOUT, target.as_ref())
            .await;
        let mut supports_model_override = false;
        if let Ok(help_text) = help_text_of(help) {
            supports_model_override = MODEL_FLAG.is_match(&help_text);
            capabilities.supports_model_override = Some(supports_model_override);
            capabilities.effort_levels = Some(parse_effort_levels(&help_text).unwrap_or_default());
            let features = parse_help_features(&help_text);
            self.known().help_features.insert(cli_path.to_owned(), features);
        }
        if supports_model_override {
            let listed = self
                .run(cli_path, &["models"], MODELS_TIMEOUT, target.as_ref())
                .await;
            if let Ok(output) = listed {
                let (models, display_names) = parse_models_output(&output.stdout);
                capabilities.models = Some(models).filter(|models| !models.is_empty());
                capabilities.model_display_names = Some(display_names).filter(|names| !names.is_empty());
            }
        }
        self.known().capabilities = Some((cli_path.to_owned(), capabilities.clone()));
        capabilities
    }
}
