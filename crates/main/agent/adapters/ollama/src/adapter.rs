//! `ollama-adapter.ts`
//!
//! What the original answers with nothing is not here: Ollama has no hooks, no conversation files and nothing that
//! checks a submission.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt;
use std::sync::{Arc, Mutex};

use kangentic_agent_adapters_shared::opencode_goose::spawn::quote_prompt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::{
    CliPrintError, CliRuns, CliStart, RunCliPrintOptions,
};
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::answer::run_cli_print_answer;
use kangentic_agent_launch::launch::{
    DiscoveryWarmup, SPAWN_DISCOVERY_SETTLE, shim_family_key, standard_unix_fallback_paths,
};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentLiveTelemetryUnsupported, AgentPermissionEntry, AnswerCapabilities,
    PermissionMode,
};

use super::discovery::OllamaCli;
use crate::{ConfiguredModel, SettingsChangeSpec, SpawnCommandOptions, filled};
use crate::{held, pattern};

pub const DEFAULT_OLLAMA_MODEL: &str = "llama3.2";

/// `thinkFlag(level)`
#[must_use]
pub fn think_flag(level: &str) -> String {
    format!("--think={level}")
}

/// Why Ollama gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum OllamaRunError {
    #[error("choose a model for Ollama in Settings > Knowledge Graph")]
    NoModel,
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliPrintError),
}

/// Asks an Ollama for its models and levels, and remembers the levels of each path.
#[derive(Clone)]
struct Levels {
    cli: OllamaCli,
    /// Only what a help said. A path without one here has not been asked, or did not answer.
    reported: Arc<Mutex<HashMap<String, Vec<String>>>>,
}

impl Levels {
    fn reported(&self, cli_path: &str) -> Option<Vec<String>> {
        let key = shim_family_key(cli_path, self.cli.platform);
        held(&self.reported).get(&key).cloned()
    }

    async fn discover(&self, cli_path: &str) -> AgentCapabilities {
        let discovery = self.cli.discover(cli_path, None).await;
        if let Some(think_levels) = discovery.think_levels {
            let key = shim_family_key(cli_path, self.cli.platform);
            held(&self.reported).insert(key, think_levels);
            return discovery.capabilities;
        }
        AgentCapabilities {
            effort_levels: Some(self.reported(cli_path).unwrap_or_default()),
            ..discovery.capabilities
        }
    }
}

/// `OllamaAdapter`. The app has one.
pub struct OllamaAdapter {
    detector: AgentDetector,
    warmup: DiscoveryWarmup,
    levels: Levels,
    runs: Arc<CliRuns>,
}

impl fmt::Debug for OllamaAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OllamaAdapter")
            .finish_non_exhaustive()
    }
}

impl OllamaAdapter {
    pub const NAME: &'static str = "ollama";
    pub const DISPLAY_NAME: &'static str = "Ollama";
    pub const SESSION_TYPE: &'static str = "ollama_agent";
    pub const SUPPORTS_CALLER_SESSION_ID: bool = false;
    pub const RESUME_PROMPT_DELIVERY: &'static str = "no-resume";
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::Default;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "ollama";
    /// `runtime.reportsTurnEnd`
    pub const REPORTS_TURN_END: bool = false;
    /// `runtime.activity.kind`
    pub const ACTIVITY: &'static str = "pty";
    /// `getExitSequence()`
    pub const EXIT_SEQUENCE: [&'static str; 2] = ["\x03", "/bye\r"];
    pub const ANSWER_CAPABILITIES: AnswerCapabilities = AnswerCapabilities {
        streaming: false,
        search: false,
        model: true,
        effort: true,
        default_effort: None,
    };

    /// It looks for the folders of nvm, so it blocks.
    #[must_use]
    pub fn new(services: Arc<DetectionServices>, runs: Arc<CliRuns>, home: &str) -> Self {
        let cli = OllamaCli {
            off_main: Arc::clone(&services.off_main),
            targets: Arc::clone(&services.targets),
            platform: services.platform,
        };
        let config = AgentDetectorConfig {
            fallback_paths: standard_unix_fallback_paths(
                &*services.files,
                services.platform,
                home,
                "ollama",
            ),
            supports_wsl_cli: true,
            ..AgentDetectorConfig::new("ollama", Arc::new(Self::parse_version))
        };
        Self {
            detector: AgentDetector::new(config, services),
            warmup: DiscoveryWarmup::new(),
            levels: Levels {
                cli,
                reported: Arc::default(),
            },
            runs,
        }
    }

    /// The detector's `parseVersion(raw)`
    #[must_use]
    pub fn parse_version(raw: &str) -> Option<String> {
        pattern!(INTRODUCTION, r"^ollama version is\s+", "i");
        let version = INTRODUCTION.replace(raw, "");
        filled(Some(js::trim(&version))).map(str::to_owned)
    }

    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        vec![AgentPermissionEntry {
            mode: PermissionMode::Default.into(),
            label: "Chat".to_owned(),
        }]
    }

    /// `liveTelemetryUnsupported`, in the language of the app.
    #[must_use]
    pub fn live_telemetry_unsupported() -> AgentLiveTelemetryUnsupported {
        AgentLiveTelemetryUnsupported {
            unavailable_label: t!("Telemetry: none"),
            unavailable_title: t!("Ollama does not report live telemetry to Kangentic."),
        }
    }

    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        self.detector.detect(override_path, options).await
    }

    pub fn invalidate_detection_cache(&self) {
        self.detector.invalidate_cache();
        self.warmup.reset();
    }

    /// `discoverCapabilities(cliPath)`. When its help cannot be read, the levels are the ones it named before.
    pub async fn discover_capabilities(&self, cli_path: &str) -> AgentCapabilities {
        self.levels.discover(cli_path).await
    }

    /// `ensureTrust(workingDirectory)`: Ollama asks for no trust. This waits a while for the levels, which
    /// [`Self::build_command`] cannot wait for.
    pub async fn ensure_trust(&self) {
        let discover = |cli_path: &str| {
            let (levels, cli_path) = (self.levels.clone(), cli_path.to_owned());
            async move { Ok::<_, Infallible>(levels.discover(&cli_path).await) }
        };
        let cli_paths = self.detector.live_found_paths();
        self.warmup
            .settle(&cli_paths, discover, SPAWN_DISCOVERY_SETTLE)
            .await;
    }

    /// `acceptedThinkLevel(cliPath, effort)`: any level, until the CLI has said which it takes.
    fn accepted_think_level<'a>(&self, cli_path: &str, effort: Option<&'a str>) -> Option<&'a str> {
        let level = filled(effort.map(js::trim))?;
        let reported = self.levels.reported(cli_path);
        let is_taken = reported.is_none_or(|levels| levels.iter().any(|taken| taken == level));
        is_taken.then_some(level)
    }

    fn platform(&self) -> Platform {
        self.levels.cli.platform
    }

    /// `buildCommand(options)`
    #[must_use]
    pub fn build_command(&self, options: &SpawnCommandOptions) -> String {
        let (shell, platform) = (options.shell.as_deref(), self.platform());
        let quote = |argument: &str| quote_arg(argument, shell, platform);
        let own_path = options.agent_path.as_str();
        let program = options
            .cli_target
            .as_ref()
            .map_or(own_path, CliTarget::linux_cli_path);
        let model = filled(options.model.as_deref().map(js::trim)).unwrap_or(DEFAULT_OLLAMA_MODEL);
        let mut parts = vec![quote(program), "run".to_owned(), quote(model)];
        if let Some(level) = self.accepted_think_level(own_path, options.effort.as_deref()) {
            parts.push(quote(&think_flag(level)));
        }
        if let Some(prompt) = filled(options.prompt.as_deref()) {
            parts.extend([quote("--"), quote_prompt(prompt, shell, platform)]);
        }
        parts.join(" ")
    }

    /// `configuredModelFromCommand(command)`
    #[must_use]
    pub fn configured_model_from_command(command: &str) -> Option<ConfiguredModel> {
        pattern!(
            RUN_MODEL,
            r#"^\s*(?:"[^"]*"|'(?:[^'\\]|\\.)*'|\\.|[^\s"'\\])+\s+run\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#
        );
        let found = RUN_MODEL.captures(command)?;
        let id = (1..=3).find_map(|group| found.get(group))?.as_str();
        (!id.starts_with('-')).then(|| ConfiguredModel {
            id: id.to_owned(),
            display_name: id.to_owned(),
        })
    }

    /// `getInjectionSequence(spec)`: what is typed into a running Ollama.
    #[must_use]
    pub fn injection_sequence(spec: &SettingsChangeSpec) -> Vec<String> {
        let model = spec.new_model().map(|model| format!("/load {model}"));
        let effort = spec
            .new_effort()
            .map(|effort| format!("/set think {effort}"));
        model.into_iter().chain(effort).collect()
    }

    /// `runtime.activity.detectIdle(data)`: whether the terminal ends with the prompt.
    #[must_use]
    pub fn detect_idle(data: &str) -> bool {
        pattern!(ANSI_ESCAPE, r"\x1b\[[0-9;]*[a-zA-Z]", "g");
        pattern!(PROMPT, r"(?:^|\n)>>>\s*$");
        PROMPT.is_match(&ANSI_ESCAPE.replace_all(data, ""))
    }

    /// `detectFirstOutput(data)`
    #[must_use]
    pub const fn detect_first_output(data: &str) -> bool {
        !data.is_empty()
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`. As in the original, the effort is not held against
    /// the levels the CLI named.
    ///
    /// # Errors
    /// When no model is chosen, and when the run gave no answer.
    pub async fn answer_from_context(
        &self,
        prompt: String,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<String, OllamaRunError> {
        let model = filled(model.map(js::trim)).ok_or(OllamaRunError::NoModel)?;
        let mut args = vec!["run".to_owned(), model.to_owned()];
        if self
            .levels
            .reported(cli_path)
            .is_none_or(|levels| !levels.is_empty())
        {
            args.push("--hidethinking".to_owned());
        }
        args.extend(filled(effort.map(js::trim)).map(think_flag));
        let targets = &self.levels.cli.targets;
        let start = CliStart {
            cli_path: cli_path.to_owned(),
            args,
            cwd: cwd.to_owned(),
            cli_target: targets.resolve_cli_target(Some(cli_path), true).await?,
            ..CliStart::default()
        };
        let run = RunCliPrintOptions {
            start,
            prompt,
            ..RunCliPrintOptions::default()
        };
        Ok(run_cli_print_answer(&self.runs, run).await?)
    }
}
