//! What the stores hold when the settings panel opens, as `fixtures/record/settings-panel.tsx` names it, and
//! something in the place of its tabs, which another crate has.

use dioxus::prelude::*;
use kangentic_shared_types::Project;
use kangentic_ui_settings_panel::app::{OpenParts, StatsAccountsApp};
use kangentic_ui_settings_panel::settings::app_settings_panel::SettingsTabContext;
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_stores::Shared;
use serde::Deserialize;

/// Draws the name of a tab in its place.
pub struct NamedTabs;

impl OpenParts for NamedTabs {
    fn icon_picker(
        &self,
        _: String,
        onselect: Callback<Option<String>>,
        onclose: Callback<()>,
    ) -> Element {
        rsx! {
            div { "data-testid": "icon-picker",
                button { onclick: move |_| onselect.call(Some("zap".to_owned())), "Zap" }
                button { onclick: move |_| onselect.call(None), "None" }
                button { onclick: move |_| onclose.call(()), "Close" }
            }
        }
    }

    fn settings_tab(&self, tab: SettingsTab, _: SettingsTabContext) -> Element {
        rsx! {
            div { "data-tab": tab.as_str() }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelCase {
    projects: Vec<Project>,
    current_project_id: Option<String>,
    settings_path: Option<String>,
    initial_tab: Option<String>,
    last_tab: Option<String>,
    status_bar_visible: bool,
}

impl PanelCase {
    pub fn fill(self, app: &StatsAccountsApp) {
        app.configs.set(|state| {
            let mut config = (*state.config).clone();
            config.status_bar_visible = self.status_bar_visible;
            state.config = Shared::new(config);
            state.settings_open = true;
            state.project_settings_path = self.settings_path;
            state.project_settings_initial_tab = self.initial_tab;
            state.last_settings_tab = self.last_tab;
        });
        let projects: Vec<Shared<Project>> = self.projects.into_iter().map(Shared::from).collect();
        let current = projects
            .iter()
            .find(|project| Some(&project.id) == self.current_project_id.as_ref())
            .cloned();
        app.projects.set(|state| {
            state.projects = Shared::new(projects);
            state.current_project = current;
            state.hydrated = true;
        });
    }
}
