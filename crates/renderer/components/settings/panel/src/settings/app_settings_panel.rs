//! What the settings panel shows beside its list of tabs, and how it saves.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::Runtime;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfig, BoardPromptChange, BoardPromptChangeResult, ConfigPatch,
    ConfigSetResult, DesignGuideEdit, Number, Project, ShellGetAvailableResultItem,
};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::icon::{
    BELL, BOT, BRAIN, BUG, FEATHER, FOLDER_COG, GAUGE, GIT_BRANCH, GIT_COMPARE, GLOBE, HAMMER,
    IconData, KEYBOARD, LANGUAGES, MIC, MOUSE_POINTER_CLICK, PALETTE, PLUG, SERVER, SHIELD_CHECK,
    SLIDERS_HORIZONTAL, SMARTPHONE, SQUARE_KANBAN, STICKY_NOTE, TERMINAL, USERS, WALLPAPER,
    WORKFLOW,
};
use kangentic_ui_stores::config::OverrideEdit;
use kangentic_ui_stores::toasts::{NewToast, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, Shared, start};
use serde_json::{Map, Value};

use super::setting_scope::{SettingScope, SettingUpdate, SettingsPanelProvider};
use super::settings_tabs::{SettingsTab, SettingsTabCategory};
use super::shared::{NoSearchResults, SearchTabGroupHeader};
use super::use_settings_project::use_settings_project;
use crate::app::{StatsAccountsApp, use_stats_accounts_app};

/// How long a setting that cannot be saved is quiet after it said so.
const FAILED_WRITE_TOAST_COOLDOWN_MS: i64 = 60_000;
const FAILED_WRITE_TOAST_MS: f64 = 12_000.0;

/// `TAB_ICONS`
#[must_use]
pub const fn tab_icon(tab: SettingsTab) -> IconData {
    match tab {
        SettingsTab::General => FOLDER_COG,
        SettingsTab::Theme => PALETTE,
        SettingsTab::Terminal => TERMINAL,
        SettingsTab::Agent => BOT,
        SettingsTab::Git => GIT_BRANCH,
        SettingsTab::Browser => GLOBE,
        SettingsTab::Shortcuts => HAMMER,
        SettingsTab::BoardPrompts => FEATHER,
        SettingsTab::Language => LANGUAGES,
        SettingsTab::Accounts => USERS,
        SettingsTab::Board => SQUARE_KANBAN,
        SettingsTab::Task => STICKY_NOTE,
        SettingsTab::Changes => GIT_COMPARE,
        SettingsTab::Behavior => SLIDERS_HORIZONTAL,
        SettingsTab::Performance => GAUGE,
        SettingsTab::Workflows => WORKFLOW,
        SettingsTab::Dictation => MIC,
        SettingsTab::KnowledgeGraph => BRAIN,
        SettingsTab::Hotkeys => KEYBOARD,
        SettingsTab::McpServer => PLUG,
        SettingsTab::BrowserAutomation => MOUSE_POINTER_CLICK,
        SettingsTab::Artifacts => WALLPAPER,
        SettingsTab::Notifications => BELL,
        SettingsTab::Mobile => SMARTPHONE,
        SettingsTab::Ssh => SERVER,
        SettingsTab::Privacy => SHIELD_CHECK,
        SettingsTab::Developer => BUG,
    }
}

/// `GLOBAL_ONLY_TABS`: the tabs there are with no project open.
#[must_use]
pub fn global_only_tabs() -> &'static [SettingsTab] {
    let first =
        SettingsTab::ALL.partition_point(|tab| tab.category() == SettingsTabCategory::Project);
    SettingsTab::ALL.get(first..).unwrap_or_default()
}

/// Which setting a change is about: the keys down to the first object that has not exactly one.
fn setting_cooldown_key(patch: &ConfigPatch) -> String {
    let mut segments = Vec::new();
    let mut level = Some(&patch.0);
    while let Some(members) = level.filter(|members| members.len() == 1) {
        let Some((key, value)) = members.iter().next() else {
            break;
        };
        segments.push(key.as_str());
        level = value.as_object();
    }
    if segments.is_empty() {
        "config".to_owned()
    } else {
        segments.join(".")
    }
}

/// The settings of a project: the person's own with the project's over them. A value of the wrong kind, from a
/// file somebody wrote by hand, is left out, where the original holds it.
fn effective_config(global: &AppConfig, overrides: &ConfigPatch) -> Option<AppConfig> {
    let Ok(Value::Object(global)) = serde_json::to_value(global) else {
        return None;
    };
    let read =
        |members: Map<String, Value>| serde_json::from_value::<AppConfig>(members.into()).ok();
    let whole = read(deep_merge_config(global.clone(), &overrides.0));
    whole.or_else(|| {
        let mut kept = global;
        for change in single_changes(&overrides.0) {
            let next = deep_merge_config(kept.clone(), &change);
            if read(next.clone()).is_some() {
                kept = next;
            }
        }
        read(kept)
    })
}

/// One patch for each value that is no object.
fn single_changes(patch: &Map<String, Value>) -> Vec<Map<String, Value>> {
    let one = |key: &String, value: Value| Map::from_iter([(key.clone(), value)]);
    let changes = patch.iter().flat_map(|(key, value)| match value {
        Value::Object(members) => single_changes(members)
            .into_iter()
            .map(|change| one(key, change.into()))
            .collect(),
        _ => vec![one(key, value.clone())],
    });
    changes.collect()
}

/// What a tab shows and calls. `GeneralTab` and the like take only what they use.
#[derive(Clone, PartialEq)]
pub struct SettingsTabContext {
    /// The settings of the project that shows, over the person's own.
    pub config: Shared<AppConfig>,
    pub global_config: Shared<AppConfig>,
    pub agent_list: Shared<Vec<AgentDetectionInfo>>,
    /// Empty until they are found.
    pub shells: Rc<Vec<ShellGetAvailableResultItem>>,
    pub fonts: Rc<Vec<String>>,
    /// Always there for the tab of the prompts, which is drawn anew for another project.
    pub project: Option<Shared<Project>>,
    /// Goes to another tab.
    pub navigate: Callback<SettingsTab>,
    /// Saves the design guide. A failure ends in a toast.
    pub save_design_guide: Callback<DesignGuideEdit>,
    /// Saves a change of the prompts of the project with this path. A failure ends in a toast and in `None`.
    pub save_board_prompt:
        Callback<(String, BoardPromptChange), Running<Option<BoardPromptChangeResult>>>,
}

/// Saves settings, and says when one was not saved.
#[derive(Clone)]
struct SettingWrites {
    app: StatsAccountsApp,
    /// When each setting last said so.
    last_toasts: Rc<RefCell<HashMap<String, i64>>>,
}

impl SettingWrites {
    fn new(app: StatsAccountsApp) -> Self {
        Self {
            app,
            last_toasts: Rc::default(),
        }
    }

    fn toast(&self, message: String, reported: bool) {
        let toast = NewToast::timed(ToastVariant::Error, t!("Setting not saved"), message);
        self.app.toasts.add_toast(NewToast {
            reported,
            stay: ToastStay::Timed {
                duration_ms: Some(Number::from(FAILED_WRITE_TOAST_MS)),
            },
            ..toast
        });
    }

    fn report_failure(&self, error: &CaughtError) -> (String, bool) {
        self.app.window.report_failure("settings", "write", error);
        let fallback = t!("The change was not written.");
        let fields = ipc_failure_toast_fields_or(error, Some(&fallback), None);
        (fields.message, fields.reported)
    }

    fn watch(&self, write: Running<Result<ConfigSetResult, CaughtError>>, key: String) {
        let this = self.clone();
        self.app.window.spawn(Box::pin(async move {
            let (message, reported) = match write.await {
                Ok(result) if result.persisted => return,
                Ok(_) => (t!("Kangentic could not write its settings file."), false),
                Err(error) => this.report_failure(&error),
            };
            let now = this.app.window.now();
            let last = this.last_toasts.borrow().get(&key).copied().unwrap_or(0);
            if now - last >= FAILED_WRITE_TOAST_COOLDOWN_MS {
                this.last_toasts.borrow_mut().insert(key, now);
                this.toast(message, reported);
            }
        }));
    }

    fn update(&self, update: SettingUpdate) {
        let key = setting_cooldown_key(&update.patch);
        let configs = &self.app.configs;
        let write = match update.scope {
            SettingScope::Project => configs.update_project_override(
                OverrideEdit::Patch(update.patch),
                update.project_path.as_deref(),
            ),
            SettingScope::Global => configs.update_setting(update.patch),
        };
        self.watch(write, key);
    }

    fn save_board_prompt(
        &self,
        project_path: String,
        change: &BoardPromptChange,
    ) -> Running<Option<BoardPromptChangeResult>> {
        let this = self.clone();
        let saved = self.app.window.apply_prompt_change(&project_path, change);
        let work = async move {
            let error = match saved.await {
                Ok(result) => return Some(result),
                Err(error) => error,
            };
            let (message, reported) = this.report_failure(&error);
            if this.app.configs.get().project_settings_path.as_ref() == Some(&project_path) {
                this.toast(message, reported);
            }
            None
        };
        start(|rest| self.app.window.spawn(rest), work)
    }
}

/// The open tab, or while there is a search every tab it finds something in.
#[component]
pub fn SettingsContent(
    active_tab: SettingsTab,
    is_searching: bool,
    search_query: String,
    matching_tabs: Vec<SettingsTab>,
    navigate_to_tab: Callback<SettingsTab>,
    shells: Rc<Vec<ShellGetAvailableResultItem>>,
    fonts: Rc<Vec<String>>,
) -> Element {
    let app = use_stats_accounts_app();
    let configs = app.configs.store();
    let global_config = use_store(configs, |state| state.global_config.clone());
    let overrides = use_store(configs, |state| state.project_overrides.clone());
    let agent_list = use_store(configs, |state| state.agent_list.clone());
    let project = use_settings_project();
    let config = use_memo_with((global_config.clone(), overrides), |(global, overrides)| {
        let merged = overrides
            .as_ref()
            .and_then(|overrides| effective_config(global, overrides));
        merged.map_or_else(|| global.clone(), Shared::new)
    });
    let writes = use_hook(|| SettingWrites::new(app.clone()));
    // Of the page, since a tab can still save when the panel is gone, as after a file dialog.
    let update_setting = use_hook(|| {
        let writes = writes.clone();
        let update = move |update| writes.update(update);
        Runtime::current().in_scope(ScopeId::ROOT, || Callback::new(update))
    });
    let save_design_guide = use_callback({
        let writes = writes.clone();
        move |edit: DesignGuideEdit| {
            let write = writes.app.configs.save_design_guide(&edit);
            writes.watch(write, "artifacts.designGuideChanges".to_owned());
        }
    });
    let save_board_prompt =
        use_callback(move |(project_path, change): (String, BoardPromptChange)| {
            writes.save_board_prompt(project_path, &change)
        });
    let settings = SettingsTabContext {
        config,
        global_config,
        agent_list,
        shells,
        fonts,
        project,
        navigate: navigate_to_tab,
        save_design_guide,
        save_board_prompt,
    };
    rsx! {
        SettingsPanelProvider { update_setting,
            if !is_searching {
                TabInPlace { tab: active_tab, settings }
            } else if matching_tabs.is_empty() {
                NoSearchResults { query: search_query }
            } else {
                for (index , tab) in matching_tabs.into_iter().enumerate() {
                    div { key: "{tab.as_str()}",
                        SearchTabGroupHeader { tab, first: index == 0, onnavigate: navigate_to_tab }
                        div { class: "space-y-4",
                            TabInPlace { tab, settings: settings.clone() }
                        }
                    }
                }
            }
        }
    }
}

/// A tab with a life of its own: another tab, or the prompts of another project, starts anew.
#[component]
fn TabInPlace(tab: SettingsTab, settings: SettingsTabContext) -> Element {
    let path = match (tab, &settings.project) {
        (SettingsTab::BoardPrompts, None) => return rsx! {},
        (SettingsTab::BoardPrompts, Some(project)) => project.path.clone(),
        _ => String::new(),
    };
    rsx! {
        for tab in [tab] {
            DrawnTab { key: "{tab.as_str()}:{path}", tab, settings: settings.clone() }
        }
    }
}

#[component]
fn DrawnTab(tab: SettingsTab, settings: SettingsTabContext) -> Element {
    use_stats_accounts_app().open.settings_tab(tab, settings)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn patch(value: &Value) -> ConfigPatch {
        ConfigPatch(value.as_object().cloned().unwrap())
    }

    // The cases of `settingCooldownKey` in the original's own words: one key per level, down to the first that
    // holds more than one.
    #[test]
    fn a_change_is_known_by_the_setting_it_is_about() {
        let key = |value: Value| setting_cooldown_key(&patch(&value));
        assert_eq!(key(json!({ "theme": "night" })), "theme");
        assert_eq!(
            key(json!({ "terminal": { "fontSize": 14 } })),
            "terminal.fontSize"
        );
        assert_eq!(
            key(json!({ "terminal": { "fontSize": 14, "shell": "" } })),
            "terminal"
        );
        assert_eq!(
            key(json!({ "terminal": { "list": ["a"] } })),
            "terminal.list"
        );
        assert_eq!(key(json!({ "terminal": {} })), "terminal");
        assert_eq!(key(json!({ "a": 1, "b": 2 })), "config");
    }

    #[test]
    fn a_value_of_the_wrong_kind_costs_only_itself() {
        let global = AppConfig::default();
        let overrides = patch(&json!({ "statusBarVisible": "no", "terminal": { "fontSize": 21 } }));
        let config = effective_config(&global, &overrides).unwrap();
        assert_eq!(config.status_bar_visible, global.status_bar_visible);
        assert_eq!(config.terminal.font_size, 21.0);
    }

    #[test]
    fn with_no_project_there_are_only_the_tabs_of_the_system() {
        let tabs = global_only_tabs();
        assert_eq!(tabs.first(), Some(&SettingsTab::Accounts));
        assert!(
            tabs.iter()
                .all(|tab| tab.category() == SettingsTabCategory::System)
        );
    }
}
