//! `warp-adapter.ts`: Oz, the command line of Warp.
//!
//! What the original answers with nothing is not here: Oz has no hooks to remove, no folder to trust, no conversation
//! to read, no way to check a submission and no run without a terminal.

use std::fmt;
use std::io;
use std::sync::{Arc, LazyLock};

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, cli_path_for_target};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::accounts::KeyFileAccountSupport;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentLiveTelemetryUnsupported,
    PermissionMode,
};

use super::mcp_config::write_warp_mcp_config;
use super::version_detector::warp_detector;
use crate::Machine;
use crate::adapter::*;

pub const WARP: AgentDeclaration = AgentDeclaration {
    name: "warp",
    display_name: "Oz CLI",
    session_type: "warp_agent",
    // On Windows Oz runs as `warp.exe`, which is also the terminal of that name.
    process_names: &[],
    remote_cli_name: "oz",
    key_env_vars: &["WARP_API_KEY"],
    kangentic_mcp: AgentDetectionInfoKangenticMcp::PerSession,
    supports_caller_session_id: false,
    captures_interactive_session_id: false,
    resume_prompt_delivery: ResumePromptDelivery::NoResume,
    reports_compaction: false,
    reports_agent_start: false,
    takes_system_prompt: false,
    supports_wsl_cli: true,
    reports_turn_end: false,
    idle_prompt_ends_open_turn: false,
    follows_session_start_moves: false,
    activity: ActivityDetection::Pty,
    // The profile in the user's Warp account decides, and no flag does.
    permissions: &[(
        PermissionMode::Default,
        "Default (set by your Warp agent profile)",
    )],
    default_permission: PermissionMode::Default,
    exit_sequence: &["\x03"],
};

/// Oz. The app has one.
pub struct WarpAdapter {
    machine: Machine,
    detector: AgentDetector,
}

impl fmt::Debug for WarpAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WarpAdapter")
            .finish_non_exhaustive()
    }
}

impl WarpAdapter {
    #[must_use]
    pub fn new(machine: Machine, services: Arc<DetectionServices>) -> Self {
        Self {
            detector: warp_detector(&machine, services),
            machine,
        }
    }

    /// Each account is a file with a key. The CLI's own login is one for the whole computer.
    #[must_use]
    pub fn accounts(&self) -> KeyFileAccountSupport {
        WARP.key_file_accounts()
    }

    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        self.detector.detect(override_path, options).await
    }

    #[must_use]
    pub const fn detector(&self) -> &AgentDetector {
        &self.detector
    }

    /// Oz takes a model, and has no list of them that a program can read.
    #[must_use]
    pub fn capabilities(&self) -> AgentCapabilities {
        AgentCapabilities {
            supports_model_override: Some(true),
            ..AgentCapabilities::default()
        }
    }

    /// The command that starts a run. It writes the session's `mcp.json`, so it blocks.
    ///
    /// # Errors
    /// When that file cannot be written.
    pub fn build_command(&self, options: &SpawnCommandOptions) -> io::Result<String> {
        let platform = self.machine.platform;
        let place = options.place();
        let quoted = |argument: &str| quote_arg(argument, options.shell.as_deref(), platform);
        let cli_path = options
            .cli_target
            .as_ref()
            .map_or(options.agent_path.as_str(), CliTarget::linux_cli_path);
        let mut parts = vec![quoted(cli_path), "agent".to_owned(), "run".to_owned()];
        let mut add = |flag: &str, value: String| parts.extend([flag.to_owned(), value]);
        if !options.cwd.is_empty() {
            add(
                "-C",
                match place {
                    Some(_) => quoted(&cli_path_for_target(&options.cwd, place, platform)),
                    None => quoted(&options.cwd),
                },
            );
        }
        if !options.task_id.is_empty() {
            add("--name", quoted(&options.task_id));
        }
        let model = options.model.as_deref().map(js::trim);
        if let Some(model) = model.filter(|model| !model.is_empty()) {
            add("--model", quoted(model));
        }
        if let Some(config_path) = write_warp_mcp_config(&self.machine, options)? {
            add("--mcp", quoted(&config_path));
        }
        // What comes after `--` is no flag, so a prompt may start with `-`. PowerShell takes a bare one away.
        if let Some(prompt) = quoted_prompt(options, platform) {
            parts.extend([quoted("--"), "--prompt".to_owned(), prompt]);
        }
        Ok(parts.join(" "))
    }

    /// Oz shows none of it to the app.
    #[must_use]
    pub fn live_telemetry_unsupported(&self) -> AgentLiveTelemetryUnsupported {
        AgentLiveTelemetryUnsupported {
            unavailable_label: t!("Telemetry: none"),
            unavailable_title: t!(
                "Oz CLI does not report live telemetry to Kangentic.\nIts own output in the terminal shows what the run did."
            ),
        }
    }

    /// Oz prints at once, and takes no screen of its own.
    #[must_use]
    pub const fn detect_first_output(&self, data: &str) -> bool {
        shows_warp(data)
    }
}

/// [`WarpAdapter::detect_first_output`], for the terminal host, which has no adapter.
#[must_use]
pub const fn shows_warp(data: &str) -> bool {
    !data.is_empty()
}

/// The model a command from [`WarpAdapter::build_command`] names. It is its own label. What a prompt says about
/// `--model` does not count, and a ` -- ` in the name of a folder does not end the flags.
#[must_use]
pub fn configured_model_from_command(command: &str) -> Option<String> {
    static END_OF_FLAGS: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"\s(?:--|'--'|"--")\s+--prompt(?:\s|$)"#, ""));
    static MODEL: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"\s--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#, ""));
    let flags = END_OF_FLAGS
        .split(command)
        .into_iter()
        .next()
        .unwrap_or(command);
    let id = (1..=3).find_map(|group| MODEL.group(flags, group))?;
    let id = js::trim(id);
    (!id.is_empty()).then(|| id.to_owned())
}
