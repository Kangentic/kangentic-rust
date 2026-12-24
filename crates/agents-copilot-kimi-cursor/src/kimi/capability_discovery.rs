//! What the installed Kimi can be told: its models, their effort levels, and whether a launch may name one.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli_target::{CliTarget, ExecCliOptions};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::utils::quote_cmd_executable;
use kangentic_shared_types::AgentCapabilities;

use super::adapter::KimiAdapter;
use super::config_toml::KimiCodeConfig;
use crate::blocking;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const HELP_MAX_BUFFER: usize = 1024 * 1024;

/// `helpTextHasModelFlag(helpText)`
#[must_use]
pub fn help_text_has_model_flag(help_text: &str) -> bool {
    static MODEL_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"(?:^|\s)--model\b", "m"));
    MODEL_FLAG.is_match(help_text)
}

/// `capabilitiesFromConfig(config, supportsModelOverride)`
#[must_use]
pub fn capabilities_from_config(config: &KimiCodeConfig, supports_model_override: bool) -> AgentCapabilities {
    let models: Vec<String> = config.models.iter().map(|model| model.alias.clone()).collect();
    let names = config.models.iter().filter_map(|model| {
        let name = model.display_name.clone()?;
        Some((model.alias.clone(), name))
    });
    let names: IndexMap<String, String> = names.collect();
    let efforts = config.models.iter().flat_map(|model| &model.support_efforts);
    let efforts: IndexSet<String> = efforts.cloned().collect();
    AgentCapabilities {
        supports_model_override: Some(supports_model_override),
        models: Some(models).filter(|models| supports_model_override && !models.is_empty()),
        model_display_names: Some(names).filter(|names| !names.is_empty()),
        effort_levels: Some(efforts.into_iter().collect()),
        ..AgentCapabilities::default()
    }
}

impl KimiAdapter {
    /// `discoverCapabilities(cliPath)`. A CLI that says nothing takes no model.
    pub async fn discover_capabilities(&self, cli_path: &str) -> AgentCapabilities {
        let targets = &self.services.detection.targets;
        let target = targets.resolve_cli_target(Some(cli_path), true).await;
        let target = target.ok().flatten();
        let help_text = self.read_help_text(cli_path, target.as_ref()).await;
        let home = Arc::clone(&self.home);
        let config = blocking(move || home.config(target.as_ref().map(CliTarget::place))).await;
        capabilities_from_config(&config, help_text_has_model_flag(&help_text))
    }

    /// Empty when the CLI did not answer.
    async fn read_help_text(&self, cli_path: &str, target: Option<&CliTarget>) -> String {
        let detection = &self.services.detection;
        let arguments = ["--help".to_owned()];
        if let Some(target) = target {
            let options = ExecCliOptions {
                cwd: None,
                timeout: HELP_TIMEOUT,
                max_buffer: Some(HELP_MAX_BUFFER),
                env: None,
            };
            let run = detection.targets.exec_cli_for_target(target, &arguments, options);
            return run.await.map(|output| output.stdout).unwrap_or_default();
        }
        let is_windows = detection.platform.is_windows();
        let options = ExecOptions {
            cwd: None,
            env: None,
            timeout: Some(HELP_TIMEOUT),
            max_buffer: Some(HELP_MAX_BUFFER),
            windows_hide: is_windows,
        };
        let output = if is_windows {
            let command = format!("{} --help", quote_cmd_executable(cli_path));
            detection.off_main.exec_async(&command, options).await
        } else {
            let run = detection.off_main.exec_file_async(cli_path, &arguments, options);
            run.await
        };
        output.map(|output| output.stdout).unwrap_or_default()
    }
}
