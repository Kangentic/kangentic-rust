//! Opens the settings on the tab of the workflow agent.

use crate::app::WorkflowsApp;

pub fn open_workflow_agent_settings(app: &WorkflowsApp) {
    let configs = &app.board.configs;
    configs.set(|state| state.set_last_settings_tab("workflows"));
    configs.set_settings_open(true);
}
