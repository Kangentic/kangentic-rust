//! What the installed Kimi can be told: its models, their effort levels, and whether a launch may name one.

use std::sync::{Arc, LazyLock};

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_types::AgentCapabilities;

use super::adapter::KimiAdapter;
use super::config_toml::KimiCodeConfig;
use crate::blocking;
use crate::cli::help_text;

/// `helpTextHasModelFlag(helpText)`
#[must_use]
pub fn help_text_has_model_flag(help_text: &str) -> bool {
    static MODEL_FLAG: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"(?:^|\s)--model\b", "m"));
    MODEL_FLAG.is_match(help_text)
}

/// `capabilitiesFromConfig(config, supportsModelOverride)`
#[must_use]
pub fn capabilities_from_config(
    config: &KimiCodeConfig,
    supports_model_override: bool,
) -> AgentCapabilities {
    let models: Vec<String> = config
        .models
        .iter()
        .map(|model| model.alias.clone())
        .collect();
    let names = config.models.iter().filter_map(|model| {
        let name = model.display_name.clone()?;
        Some((model.alias.clone(), name))
    });
    let names: IndexMap<String, String> = names.collect();
    let efforts = config
        .models
        .iter()
        .flat_map(|model| &model.support_efforts);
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
        let help_text = help_text(&self.services.detection, cli_path, target.as_ref()).await;
        let home = Arc::clone(&self.home);
        let config = blocking(move || home.config(target.as_ref().map(CliTarget::place))).await;
        capabilities_from_config(&config, help_text_has_model_flag(&help_text))
    }
}
