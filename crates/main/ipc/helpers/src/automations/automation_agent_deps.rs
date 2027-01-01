//! `automation-agent-deps.ts`: what the Automation agent needs of the app. Its agents and its account are
//! [`AnswerAgents`](kangentic_automations::app::AnswerAgents) and
//! [`BackgroundAccounts`](kangentic_automations::app::BackgroundAccounts), which their owners give it.

use std::rc::Rc;

use kangentic_shared_types::AppConfig;
use kangentic_workflows::agent::agent_app::Settings;

/// `automationAgentDeps(context, projectPath).loadConfig()`: the project's settings, and the app's without one.
#[must_use]
pub fn automation_agent_config(
    settings: &dyn Settings,
    project_path: Option<&str>,
) -> Rc<AppConfig> {
    match project_path.filter(|path| !path.is_empty()) {
        Some(path) => settings.effective(path),
        None => settings.global(),
    }
}
