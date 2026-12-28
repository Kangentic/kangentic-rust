//! What the stores hold when the usage dashboard draws, as `fixtures/record/dashboard.ts` names it.

use indexmap::IndexMap;
use kangentic_shared_types::{
    OrUnknown, Project, Session, SessionUsage, UsageCustomWindow, UsageDashboardStats,
    UsageDayDrill, UsageStatsScopeKind, UsageTimePeriod,
};
use kangentic_ui_settings_panel::app::StatsAccountsApp;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::usage_dashboard::{DashboardCacheEntry, UsageMetricMode};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardCase {
    pub name: String,
    pub payload: Option<UsageDashboardStats>,
    metric: UsageMetricMode,
    period: OrUnknown<UsageTimePeriod>,
    scope_kind: OrUnknown<UsageStatsScopeKind>,
    viewed_project_id: Option<String>,
    drill: Option<UsageDayDrill>,
    custom_window: Option<UsageCustomWindow>,
    error: Option<String>,
    index_restarting: bool,
    projects: Vec<Project>,
    current_project_id: Option<String>,
    sessions: Vec<Session>,
    session_usage: IndexMap<String, SessionUsage>,
}

impl DashboardCase {
    pub fn fill(self, app: &StatsAccountsApp) {
        let shown = "shown".to_owned();
        app.dashboard.set(|state| {
            state.stats_open = true;
            state.user_touched = true;
            state.metric = self.metric;
            state.period = self.period;
            state.scope_kind = self.scope_kind;
            state.viewed_project_id = self.viewed_project_id;
            state.drill = self.drill;
            state.custom_window = self.custom_window;
            state.error = self.error;
            state.index_restarting = self.index_restarting;
            state.active_key = self.payload.is_some().then(|| shown.clone());
            let entry = self.payload.map(|payload| DashboardCacheEntry {
                payload: payload.into(),
                fetched_at: 0,
            });
            state.cache = Shared::new(entry.map(|entry| (shown, entry)).into_iter().collect());
        });
        let projects: Vec<Shared<Project>> = self.projects.into_iter().map(Shared::from).collect();
        let current = projects
            .iter()
            .find(|project| Some(&project.id) == self.current_project_id.as_ref());
        let current = current.cloned();
        app.projects.set(|state| {
            state.projects = Shared::new(projects);
            state.current_project = current;
        });
        app.sessions.set(|state| {
            state.sessions = Shared::new(self.sessions.into_iter().map(Shared::from).collect());
            let usage = self.session_usage.into_iter();
            state.session_usage =
                Shared::new(usage.map(|(id, usage)| (id, Shared::from(usage))).collect());
        });
    }
}
