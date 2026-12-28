//! What the settings let an agent do in a browser pane.

use kangentic_shared_types::AppConfigBrowserAutomation;
use serde::{Deserialize, Serialize};

/// The browser automation settings with every gap filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedBrowserAutomationConfig {
    pub enabled: bool,
    pub allow_interaction: bool,
    pub allow_navigation: bool,
    pub allow_eval: bool,
    pub restrict_navigation_to_localhost: bool,
}

/// `None` stands for settings that hold nothing about it, and for settings that could not be read. Running
/// any script a caller sends is off until the user turns it on.
#[must_use]
pub fn resolve_browser_automation_config(
    stored: Option<&AppConfigBrowserAutomation>,
) -> ResolvedBrowserAutomationConfig {
    let flag = |read: fn(&AppConfigBrowserAutomation) -> Option<bool>, fallback: bool| {
        stored.and_then(read).unwrap_or(fallback)
    };
    ResolvedBrowserAutomationConfig {
        enabled: flag(|config| config.enabled, true),
        allow_interaction: flag(|config| config.allow_interaction, true),
        allow_navigation: flag(|config| config.allow_navigation, true),
        allow_eval: flag(|config| config.allow_eval, false),
        restrict_navigation_to_localhost: flag(
            |config| config.restrict_navigation_to_localhost,
            false,
        ),
    }
}
