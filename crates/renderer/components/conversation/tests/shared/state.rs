//! Puts a scene of `fixtures/layout-state.ts` into the port's stores.

use kangentic_shared_types::AppConfig;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastActionIcon, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::FakeLayout;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenAction {
    label: String,
    icon: Option<String>,
    tip: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenToast {
    title: String,
    message: String,
    #[serde(default)]
    variant: Option<String>,
    title_tag: Option<String>,
    since: Option<String>,
    #[serde(default)]
    reported: bool,
    #[serde(default)]
    opens: bool,
    duration_ms: Option<f64>,
    #[serde(default)]
    persistent: bool,
    action: Option<GivenAction>,
}

/// Lays `patch` over `base`, one level of an object at a time.
fn lay_over(base: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *base = patch.clone();
        return;
    };
    if !base.is_object() {
        *base = json!({});
    }
    let fields = base.as_object_mut().unwrap();
    for (key, value) in patch {
        lay_over(fields.entry(key.clone()).or_insert(Value::Null), value);
    }
}

/// What `state` gives for `name`, and nothing when it says nothing of it.
fn given<T: DeserializeOwned>(state: &Value, name: &str) -> Option<T> {
    let value = state.get(name)?;
    let value = serde_json::from_value(value.clone());
    Some(value.unwrap_or_else(|error| panic!("{name}: {error}")))
}

macro_rules! put {
    ($state:expr => $($field:expr => $name:literal;)*) => {
        $(if let Some(value) = given($state, $name) { $field = value; })*
    };
}

impl FakeLayout {
    /// Only what is given changes. What a click on a toast does is written to what was asked, as `did`.
    pub fn fill(&self, state: &Value) {
        let app = &self.app;
        app.projects.set(|projects| {
            put! { state =>
                projects.current_project => "project";
                projects.hydrated => "projectsHydrated";
            }
            put! { state => projects.projects => "projects"; }
            put! { state => projects.boards_by_project => "boardsByProject"; }
        });
        app.board.set(|board| {
            put! { state => board.tasks => "tasks"; }
            put! { state => board.archived_tasks => "archivedTasks"; }
            put! { state => board.swimlanes => "swimlanes"; }
            put! { state =>
                board.active_view => "activeView";
                board.open_board_id => "openBoardId";
                board.board_manager_open => "boardManagerOpen";
            }
        });
        app.sessions.set(|sessions| {
            put! { state => sessions.sessions => "sessions"; }
            put! { state => sessions.session_activity => "sessionActivity"; }
            put! { state =>
                sessions.sessions_hydrated => "sessionsHydrated";
                sessions.command_bar_opening => "commandBarOpening";
                sessions.pending_detail_windows_project_id => "pendingDetailWindowsProjectId";
            }
        });
        app.configs.set(|config| {
            if let Some(patch) = state.get("config") {
                let mut whole = serde_json::to_value(&*config.config).unwrap();
                lay_over(&mut whole, patch);
                let whole: AppConfig = serde_json::from_value(whole).unwrap();
                config.config = Shared::new(whole);
                config.global_config = config.config.clone();
            }
            put! { state =>
                config.settings_open => "settingsOpen";
                config.app_version => "appVersion";
                config.agent_list => "agentList";
                config.agent_list_loaded => "agentListLoaded";
                config.git_info => "gitInfo";
                config.onboarding_checklist_open => "checklistOpen";
                config.walkthrough_step => "walkthroughStep";
            }
        });
        app.updater.set(|updater| {
            put! { state =>
                updater.status => "updateStatus";
                updater.launch_checked => "launchChecked";
                updater.page_open => "updatesOpen";
            }
        });
        app.usage
            .set(|usage| put! { state => usage.stats_open => "statsOpen"; });
        app.monitor
            .set(|monitor| put! { state => monitor.monitor_open => "monitorOpen"; });
        app.knowledge_graph
            .set(|graph| put! { state => graph.graph_open => "graphOpen"; });
        app.workflows_page
            .set(|page| put! { state => page.page_open => "workflowsOpen"; });
        app.announcements.set(|news| {
            put! { state =>
                news.history => "news";
                news.page_open => "newsOpen";
                news.expanded_id => "expandedNews";
            }
        });
        app.workflows.set(|workflows| {
            put! { state => workflows.entries => "workflows"; }
        });
        if let Some(keys) = given::<Vec<String>>(state, "poppedOut") {
            self.pop_outs.set(|pop_outs| pop_outs.set_open(keys));
        }
        for toast in given::<Vec<GivenToast>>(state, "toasts").unwrap_or_default() {
            self.show_toast(toast);
        }
    }

    /// Writes down that something was done.
    fn does(&self, what: String) -> Callback {
        let window = self.dialogs.window.clone();
        Callback::new(move || window.asked.borrow_mut().push(("did", json!([what]))))
    }

    fn show_toast(&self, toast: GivenToast) {
        let variant = match toast.variant.as_deref() {
            Some("success") => ToastVariant::Success,
            Some("warning") => ToastVariant::Warning,
            Some("error") => ToastVariant::Error,
            _ => ToastVariant::Info,
        };
        let icon = |name: &str| match name {
            "review" => ToastActionIcon::Review,
            "settings" => ToastActionIcon::Settings,
            "retry" => ToastActionIcon::Retry,
            "lock" => ToastActionIcon::Lock,
            _ => ToastActionIcon::Update,
        };
        let stay = if toast.persistent {
            ToastStay::Persistent {
                action: toast.action.map(|action| ToastAction {
                    on_click: self.does(format!("press {}", action.label)),
                    icon: action.icon.as_deref().map(icon),
                    tip: action.tip,
                    label: action.label,
                }),
                on_dismiss: Some(self.does(format!("close {}", toast.title))),
            }
        } else {
            ToastStay::Timed {
                duration_ms: toast.duration_ms.map(kangentic_shared_types::Number::new),
            }
        };
        let id = self.app.toasts.add_toast(NewToast {
            on_open: toast
                .opens
                .then(|| self.does(format!("open {}", toast.title))),
            title: toast.title,
            title_tag: toast.title_tag,
            message: toast.message,
            variant,
            since: toast.since,
            reported: toast.reported,
            stay,
        });
        let now = kangentic_shared_types::Number::from(self.app.clock.now());
        // The ids count up, so a page and its port show the same ones. The window of the dialogs has a time of its own.
        self.app.toasts.set(|state| {
            let place = state
                .toasts
                .iter()
                .position(|toast| toast.id == id)
                .unwrap();
            let is_taken = |id: &String| state.toasts.iter().any(|toast| toast.id == *id);
            let ids = (place + 1..).map(|number| format!("toast-{number}"));
            let id = ids.into_iter().find(|id| !is_taken(id)).unwrap();
            state.toasts.change(|toasts| {
                let mut toast = (*toasts[place]).clone();
                toast.id = id;
                toast.running_since = toast.running_since.map(|_| now);
                toasts[place] = Shared::new(toast);
            });
        });
    }
}
