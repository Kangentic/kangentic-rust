//! The settings, and what the settings panel and the first steps show: `config-store.ts`.

use std::cell::RefCell;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, Shared as SharedWork};
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::compare_text;
use kangentic_shared_domain::agent::{has_model_id_shape, parse_model_id};
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfig, CommandTerminalPanelPlaces, CommandTerminalRailState,
    ConfigPatch, ConfigSetResult, DesignGuideEdit, GitDetectResult, Number, OnboardingBaseline,
    OnboardingStepKey, OrUnknown, SerializedWorkspace, ThemeChoice, ThemeMode,
};
use kangentic_ui_utils_board::terminal::command_terminal_panel::read_panel_places;
use serde_json::{Map, Value, json};

use crate::handle::{Latest, after_this_moment, handle, state};
use crate::project_cache::ProjectCache;
use crate::setting_ahead::once_saved;
use crate::window::{Answer, Window};
use crate::{Running, Shared, Subscription};

/// How long the list of models stays fresh once it was read again.
const MODEL_RESCAN_COOLDOWN_MS: i64 = 60_000;

/// What the settings need besides [`Window`].
pub trait ConfigWindow: Window {
    /// `config.get`: the settings as the open project has them.
    fn config(&self) -> Answer<AppConfig>;
    /// `config.getGlobal`
    fn global_config(&self) -> Answer<AppConfig>;
    /// `config.set`
    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult>;
    /// `config.setSync`: writes before it returns, because the window closes next.
    fn set_config_now(&self, patch: &ConfigPatch);
    /// `config.getProjectOverridesByPath`
    fn project_overrides(&self, project_path: &str) -> Answer<Option<ConfigPatch>>;
    /// `config.setProjectOverridesByPath`
    fn set_project_overrides(
        &self,
        project_path: &str,
        overrides: &ConfigPatch,
    ) -> Answer<ConfigSetResult>;
    /// `localArtifacts.saveDesignGuide`
    fn save_design_guide(&self, edit: &DesignGuideEdit) -> Answer<ConfigSetResult>;
    /// `app.getVersion`
    fn app_version(&self) -> Answer<String>;
    /// `git.detect`. `None` leaves the argument out.
    fn detect_git(&self, force_refresh: Option<bool>) -> Answer<GitDetectResult>;
    /// `agents.list`. `None` leaves the argument out.
    fn agents(&self, force_refresh: Option<bool>) -> Answer<Vec<AgentDetectionInfo>>;

    /// Takes the focus from a field inside the settings panel, if one has it, so that it saves what was typed.
    fn leave_settings_field(&self);
    /// Keeps the theme for the next start under `kng-resolved-theme`, where the page reads it before
    /// anything else has loaded. A failure costs nothing.
    fn remember_theme(&self, theme: &OrUnknown<ThemeMode>);
    /// Paints the theme: takes every `theme-*` class off the document, and puts `theme-<name>` on it for any
    /// theme but dark.
    fn paint_theme(&self, theme: &OrUnknown<ThemeMode>);
    /// Puts the class `no-motion` on the document, or takes it off.
    fn turn_motion(&self, on: bool);
}

state! {
    /// The settings, with what is only known while the app runs.
    ConfigState,
    /// The parts of [`ConfigState`].
    ConfigField {
        /// The settings the open project has: the person's own, with the project's over them.
        config: Shared<AppConfig> = Config "config",
        global_config: Shared<AppConfig> = GlobalConfig "globalConfig",
        app_version: Option<String> = AppVersion "appVersion",
        agent_list: Shared<Vec<AgentDetectionInfo>> = AgentList "agentList",
        agent_list_loaded: bool = AgentListLoaded "agentListLoaded",
        git_info: Option<Shared<GitDetectResult>> = GitInfo "gitInfo",
        loading: bool = Loading "loading" or true,
        /// Whether the window layouts came from the file once. From then on this window owns them.
        workspace_seeded: bool = WorkspaceSeeded "workspaceSeeded",
        config_loaded: bool = ConfigLoaded "configLoaded",
        settings_open: bool = SettingsOpen "settingsOpen",
        last_settings_tab: Option<String> = LastSettingsTab "lastSettingsTab",
        /// The theme the pointer is over in the settings.
        theme_preview: Option<ThemeMode> = ThemePreview "themePreview",
        /// Set it from the system before [`Configs::follow_appearance`], and again when the system changes.
        system_prefers_dark: bool = SystemPrefersDark "systemPrefersDark",
        onboarding_checklist_open: bool = OnboardingChecklistOpen "onboardingChecklistOpen",
        walkthrough_step: Option<OnboardingStepKey> = WalkthroughStep "walkthroughStep",
        onboarding_steps_completed: Shared<IndexMap<String, Vec<OnboardingStepKey>>> =
            OnboardingStepsCompleted "onboardingStepsCompleted",
        /// The project whose settings show. `None` when the panel shows only the person's own.
        project_settings_path: Option<String> = ProjectSettingsPath "projectSettingsPath",
        project_settings_project_name: Option<String> = ProjectSettingsProjectName "projectSettingsProjectName",
        project_settings_initial_tab: Option<String> = ProjectSettingsInitialTab "projectSettingsInitialTab",
        project_overrides: Option<Shared<ConfigPatch>> = ProjectOverrides "projectOverrides",
    }
}

impl ConfigState {
    /// Takes fresh settings in. The window layouts stay the ones this window has, unless it has none yet,
    /// because a layout that was just changed may not be in the file.
    fn receive(&mut self, (mut config, mut global): (AppConfig, AppConfig)) {
        if self.workspace_seeded {
            for fetched in [&mut config, &mut global] {
                let held = &self.global_config;
                fetched.workspace_by_project = held.workspace_by_project.clone();
                fetched.command_terminal_workspace = held.command_terminal_workspace.clone();
                fetched.command_terminal_panel = held.command_terminal_panel;
                fetched.command_terminal_panel_by_shape =
                    held.command_terminal_panel_by_shape.clone();
            }
        }
        self.config = config.into();
        self.global_config = global.into();
        self.workspace_seeded = true;
        self.config_loaded = true;
    }

    /// Shows a change that is not saved yet.
    fn show_ahead(&mut self, patch: &ConfigPatch) {
        let overrides = self.project_overrides.as_deref();
        let saved = once_saved(&self.global_config, &self.config, overrides, patch);
        if let Some((own, in_project)) = saved {
            self.global_config = own.into();
            self.config = in_project.into();
        }
    }

    /// Shows these as the overrides of the panel's project.
    fn show_overrides(&mut self, overrides: Option<Shared<ConfigPatch>>) {
        let over = overrides.clone().unwrap_or_default();
        if let Some(config) = with_overrides(&self.global_config, &over) {
            self.config = config.into();
        }
        self.project_overrides = overrides;
    }

    /// Changes both copies of the settings before the main process has saved it.
    fn change_both(&mut self, change: impl Fn(&mut AppConfig)) {
        self.config.change(&change);
        self.global_config.change(&change);
    }

    /// `resolvedTheme`: the theme that is chosen, or that the system asks for.
    #[must_use]
    pub fn resolved_theme(&self) -> OrUnknown<ThemeMode> {
        let choice = ThemeChoice {
            theme: self.config.theme.clone(),
            theme_follows_system: self.config.theme_follows_system,
            theme_light: self.config.theme_light.clone(),
            theme_dark: self.config.theme_dark.clone(),
        };
        choice.resolve(self.system_prefers_dark)
    }

    /// `shownTheme`: the theme under the pointer, or else the chosen one.
    #[must_use]
    pub fn shown_theme(&self) -> OrUnknown<ThemeMode> {
        self.theme_preview
            .map_or_else(|| self.resolved_theme(), OrUnknown::from)
    }

    /// `adoptCommandTerminalRail`: takes the rail another window saved.
    pub fn adopt_command_terminal_rail(&mut self, rail: CommandTerminalRailState) {
        self.change_both(|config| config.command_terminal_rail = rail);
    }

    pub fn set_onboarding_checklist_open(&mut self, open: bool) {
        self.onboarding_checklist_open = open;
    }

    pub fn set_walkthrough_step(&mut self, step: Option<OnboardingStepKey>) {
        self.walkthrough_step = step;
    }

    pub fn mark_onboarding_step_completed(&mut self, project_id: &str, step: OnboardingStepKey) {
        let completed = self.onboarding_steps_completed.get(project_id);
        if completed.is_some_and(|steps| steps.contains(&step)) {
            return;
        }
        self.onboarding_steps_completed
            .change(|steps| steps.entry(project_id.to_owned()).or_default().push(step));
    }

    pub fn set_last_settings_tab(&mut self, tab_id: &str) {
        self.last_settings_tab = Some(tab_id.to_owned());
    }

    pub fn set_theme_preview(&mut self, theme: Option<ThemeMode>) {
        self.theme_preview = theme;
    }

    pub fn clear_project_settings_target(&mut self) {
        self.project_settings_path = None;
        self.project_settings_project_name = None;
        self.project_settings_initial_tab = None;
        self.project_overrides = None;
    }
}

/// How the settings of a project change.
pub enum OverrideEdit {
    /// Goes over the overrides the panel shows.
    Patch(ConfigPatch),
    /// Is worked out from what the file holds when its turn comes. Use it for a list or a map that something
    /// else may change too.
    FromSaved(Box<dyn FnOnce(&ConfigPatch) -> ConfigPatch>),
}

type Write = SharedWork<LocalBoxFuture<'static, Result<ConfigSetResult, CaughtError>>>;

/// What the settings remember besides their state.
#[derive(Default)]
struct Memory {
    projects: ProjectCache,
    override_reads: Latest,
    /// The changes that show already and are not saved yet, each with its number.
    ahead: RefCell<Vec<(u64, ConfigPatch)>>,
    last_ahead: Latest,
    last_override_write: RefCell<Option<Write>>,
    overrides_ahead: RefCell<Option<OverridesAhead>>,
    rescan: std::cell::Cell<Rescan>,
}

/// Changes of a project's settings that show already and are not saved yet.
struct OverridesAhead {
    path: String,
    /// The settings without them, as far as is known here.
    saved: Option<Shared<ConfigPatch>>,
    changes: Vec<(u64, ConfigPatch)>,
}

impl OverridesAhead {
    fn shown(&self) -> Option<Shared<ConfigPatch>> {
        let mut shown = self.saved.clone();
        for (_, change) in &self.changes {
            let before = shown.map(|shown| ConfigPatch::clone(&shown).0);
            let after = deep_merge_config(before.unwrap_or_default(), &change.0);
            shown = Some(ConfigPatch(after).into());
        }
        shown
    }
}

/// The last time the models were read again because somebody opened a list of them.
#[derive(Clone, Copy, Default)]
enum Rescan {
    #[default]
    Never,
    UnderWay,
    EndedAt(i64),
}

handle! {
    /// The settings, and what changes them.
    Configs: ConfigState, ConfigField, ConfigWindow, Memory
}

fn patch(key: &str, value: Value) -> ConfigPatch {
    ConfigPatch(Map::from_iter([(key.to_owned(), value)]))
}

fn is_set(patch: &ConfigPatch, key: &str) -> bool {
    patch.0.get(key).is_some_and(|value| !value.is_null())
}

impl Configs {
    /// What the projects looked like that were left. A change of the settings makes all of it out of date, so
    /// it is here that every store finds it.
    #[must_use]
    pub fn project_cache(&self) -> &ProjectCache {
        &self.0.memory.projects
    }

    /// Reads both copies of the settings and takes them in. A change on its way to the file goes on showing.
    async fn refresh(&self, change: impl FnOnce(&mut ConfigState)) -> Result<(), CaughtError> {
        self.refresh_after(None, change).await
    }

    /// The same after the change `ended`, which what is read now has, or never will.
    async fn refresh_after(
        &self,
        ended: Option<u64>,
        change: impl FnOnce(&mut ConfigState),
    ) -> Result<(), CaughtError> {
        let (config, global) = (self.window().config(), self.window().global_config());
        let fetched = futures_util::future::try_join(config, global).await;
        let ahead = {
            let mut ahead = self.0.memory.ahead.borrow_mut();
            ahead.retain(|(number, _)| Some(*number) != ended);
            ahead.clone()
        };
        let fetched = fetched?;
        let of_project = self.overrides_on_their_way();
        self.set(|state| {
            state.receive(fetched);
            for (_, patch) in &ahead {
                state.show_ahead(patch);
            }
            if of_project.is_some() {
                state.show_overrides(of_project);
            }
            change(state);
        });
        Ok(())
    }

    pub fn load_config(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| state.loading = true);
            this.refresh(|state| state.loading = false).await
        })
    }

    pub fn update_config(
        &self,
        patch: ConfigPatch,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        self.save(patch, None)
    }

    /// [`Self::update_config`] for a setting that somebody changed. It shows at once, and no longer when it was not
    /// saved. The original shows it when the file is written and read again.
    pub fn update_setting(
        &self,
        patch: ConfigPatch,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        let number = self.0.memory.last_ahead.next();
        self.0
            .memory
            .ahead
            .borrow_mut()
            .push((number, patch.clone()));
        self.set(|state| state.show_ahead(&patch));
        self.save(patch, Some(number))
    }

    fn save(
        &self,
        patch: ConfigPatch,
        ahead: Option<u64>,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let saved = this.window().set_config(&patch).await;
            if saved.is_ok() || ahead.is_some() {
                let read = this.refresh_after(ahead, |_| {}).await;
                if saved.is_ok() {
                    read?;
                }
            }
            let result = saved?;
            this.project_cache().invalidate_all();
            if is_set(&patch, "agent") || is_set(&patch, "discoveredModelsByAgent") {
                drop(this.load_agent_list(None));
            }
            Ok(result)
        })
    }

    pub fn save_design_guide(
        &self,
        edit: &DesignGuideEdit,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        let this = self.clone();
        let saved = self.window().save_design_guide(edit);
        self.start(async move {
            let result = saved.await?;
            this.refresh(|_| {}).await?;
            Ok(result)
        })
    }

    pub fn mark_project_onboarded(&self, project_id: &str) {
        let state = self.get();
        let onboarded = state
            .config
            .onboarded_project_ids
            .as_deref()
            .unwrap_or_default();
        if !onboarded.iter().any(|known| known == project_id) {
            let onboarded: Vec<&str> = onboarded
                .iter()
                .map(String::as_str)
                .chain([project_id])
                .collect();
            drop(self.update_config(patch("onboardedProjectIds", json!(onboarded))));
        }
    }

    /// Keeps how a project was set up when it was new, once, so that the first steps see what changed.
    pub fn capture_onboarding_baseline(&self, project_id: &str, baseline: OnboardingBaseline) {
        let mut baselines = self
            .get()
            .config
            .onboarding_baseline
            .clone()
            .unwrap_or_default();
        if !baselines.contains_key(project_id) {
            baselines.insert(project_id.to_owned(), baseline);
            drop(self.update_config(patch("onboardingBaseline", json!(baselines))));
        }
    }

    /// Starts the first steps of a project over.
    pub fn reset_onboarding(&self, project_id: &str) -> Running<Result<(), CaughtError>> {
        let (this, project_id) = (self.clone(), project_id.to_owned());
        self.start(async move {
            this.set(|state| {
                state.onboarding_steps_completed.change(|steps| {
                    steps.shift_remove(&project_id);
                });
                state.walkthrough_step = None;
            });
            let config = this.get().config.clone();
            let mut onboarded = config.onboarded_project_ids.clone().unwrap_or_default();
            onboarded.retain(|known| *known != project_id);
            let mut baselines = config.onboarding_baseline.clone().unwrap_or_default();
            baselines.shift_remove(&project_id);
            let mut patch = patch("onboardedProjectIds", json!(onboarded));
            patch
                .0
                .insert("onboardingBaseline".to_owned(), json!(baselines));
            this.update_config(patch).await.map(drop)
        })
    }

    fn place_workspace(&self, project_id: &str, workspace: SerializedWorkspace) -> ConfigPatch {
        let mut workspaces = self.get().global_config.workspace_by_project.clone();
        workspaces.insert(project_id.to_owned(), workspace);
        self.set(|state| {
            state.change_both(|config| config.workspace_by_project.clone_from(&workspaces))
        });
        patch("workspaceByProject", json!(workspaces))
    }

    pub fn save_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        drop(
            self.window()
                .set_config(&self.place_workspace(project_id, workspace)),
        );
    }

    pub fn flush_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.window()
            .set_config_now(&self.place_workspace(project_id, workspace));
    }

    pub fn set_column_collapsed(&self, project_id: &str, swimlane_id: &str, collapsed: bool) {
        let mut by_project = self
            .get()
            .global_config
            .collapsed_columns_by_project
            .clone()
            .unwrap_or_default();
        let mut columns = by_project.get(project_id).cloned().unwrap_or_default();
        if columns.iter().any(|column| column == swimlane_id) == collapsed {
            return;
        }
        if collapsed {
            columns.push(swimlane_id.to_owned());
        } else {
            columns.retain(|column| column != swimlane_id);
        }
        if columns.is_empty() {
            by_project.shift_remove(project_id);
        } else {
            by_project.insert(project_id.to_owned(), columns);
        }
        self.save_both("collapsedColumnsByProject", json!(by_project), |config| {
            config.collapsed_columns_by_project = Some(by_project.clone());
        });
    }

    /// Keeps the board a project was left on.
    pub fn set_open_board(&self, project_id: &str, board_id: &str) {
        let boards = self.get().global_config.open_board_by_project.clone();
        let mut boards = boards.unwrap_or_default();
        if boards.get(project_id).is_some_and(|open| open == board_id) {
            return;
        }
        boards.insert(project_id.to_owned(), board_id.to_owned());
        self.save_both("openBoardByProject", json!(boards), |config| {
            config.open_board_by_project = Some(boards.clone());
        });
    }

    /// Forgets it, for a project that is gone.
    pub(crate) fn clear_open_board(&self, project_id: &str) {
        let boards = self.get().global_config.open_board_by_project.clone();
        let mut boards = boards.unwrap_or_default();
        if boards.shift_remove(project_id).is_some() {
            self.save_both("openBoardByProject", json!(boards), |config| {
                config.open_board_by_project = Some(boards.clone());
            });
        }
    }

    /// Folds a project's boards away in the left panel, or shows them.
    pub fn set_project_folded(&self, project_id: &str, folded: bool) {
        let projects = self.get().global_config.folded_projects.clone();
        let mut projects = projects.unwrap_or_default();
        if projects.iter().any(|project| project == project_id) == folded {
            return;
        }
        if folded {
            projects.push(project_id.to_owned());
        } else {
            projects.retain(|project| project != project_id);
        }
        self.save_both("foldedProjects", json!(projects), |config| {
            config.folded_projects = Some(projects.clone());
        });
    }

    /// Changes a setting here at once, and sends it to be saved.
    pub(crate) fn save_both(&self, key: &str, value: Value, change: impl Fn(&mut AppConfig)) {
        self.set(|state| state.change_both(change));
        drop(self.window().set_config(&patch(key, value)));
    }

    fn place_command_terminal_workspace(&self, workspace: &SerializedWorkspace) -> ConfigPatch {
        self.set(|state| {
            state.change_both(|config| config.command_terminal_workspace = Some(workspace.clone()));
        });
        patch("commandTerminalWorkspace", json!(workspace))
    }

    pub fn save_command_terminal_workspace(&self, workspace: &SerializedWorkspace) {
        drop(
            self.window()
                .set_config(&self.place_command_terminal_workspace(workspace)),
        );
    }

    pub fn flush_command_terminal_workspace(&self, workspace: &SerializedWorkspace) {
        self.window()
            .set_config_now(&self.place_command_terminal_workspace(workspace));
    }

    pub fn save_command_terminal_panel_places(&self, entries: CommandTerminalPanelPlaces) {
        let saved = &self.get().global_config;
        let mut places = read_panel_places(&json!(saved.command_terminal_panel_by_shape));
        places.extend(entries);
        self.save_both("commandTerminalPanelByShape", json!(places), |config| {
            config.command_terminal_panel_by_shape.clone_from(&places);
        });
    }

    pub fn save_command_terminal_rail(&self, rail: CommandTerminalRailState) {
        self.save_both("commandTerminalRail", json!(rail), |config| {
            config.command_terminal_rail = rail;
        });
    }

    pub fn save_command_terminal_open_project(&self, project_id: Option<&str>) {
        self.save_both(
            "commandTerminalOpenProjectId",
            json!(project_id),
            |config| {
                config.command_terminal_open_project_id = project_id.map(str::to_owned);
            },
        );
    }

    fn place_monitor_workspace(&self, workspace: &SerializedWorkspace) -> ConfigPatch {
        self.set(|state| {
            state.change_both(|config| config.monitor_workspace = Some(workspace.clone()))
        });
        patch("monitorWorkspace", json!(workspace))
    }

    pub fn save_monitor_workspace(&self, workspace: &SerializedWorkspace) {
        drop(
            self.window()
                .set_config(&self.place_monitor_workspace(workspace)),
        );
    }

    pub fn flush_monitor_workspace(&self, workspace: &SerializedWorkspace) {
        self.window()
            .set_config_now(&self.place_monitor_workspace(workspace));
    }

    pub fn load_app_version(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let version = this.window().app_version().await?;
            this.set(|state| state.app_version = Some(version));
            Ok(())
        })
    }

    pub fn detect_git(&self, force_refresh: Option<bool>) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let found = this.window().detect_git(force_refresh).await?;
            this.set(|state| state.git_info = Some(found.into()));
            Ok(())
        })
    }

    pub fn load_agent_list(&self, force_refresh: Option<bool>) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let agents = this.window().agents(force_refresh).await?;
            this.set(|state| {
                state.agent_list = agents.into();
                state.agent_list_loaded = true;
            });
            Ok(())
        })
    }

    /// Adds a model an agent ran to the list the pickers offer.
    pub fn remember_discovered_model(&self, agent: &str, model: &str) {
        if agent.is_empty() || model.is_empty() || !has_model_id_shape(model) {
            return;
        }
        let mut by_agent = self.get().config.discovered_models_by_agent.clone();
        let models = by_agent.entry(agent.to_owned()).or_default();
        if models.iter().any(|known| known == model) {
            return;
        }
        models.push(model.to_owned());
        models.sort_by(|left, right| compare_text(left, right));
        drop(self.update_config(patch("discoveredModelsByAgent", json!(by_agent))));
    }

    pub fn remember_model_context_window(
        &self,
        agent: &str,
        model: &str,
        context_window_size: Number,
    ) {
        if agent.is_empty() || model.is_empty() {
            return;
        }
        let has_size = context_window_size > 0.0;
        if !has_size {
            return;
        }
        let base_id = parse_model_id(model).base_id;
        let mut by_agent = self
            .get()
            .config
            .discovered_context_windows_by_agent
            .clone();
        let windows = by_agent.entry(agent.to_owned()).or_default();
        if windows.get(&base_id) == Some(&context_window_size) {
            return;
        }
        windows.insert(base_id, context_window_size);
        drop(self.update_config(patch("discoveredContextWindowsByAgent", json!(by_agent))));
    }

    /// Asks the agents for their models again, at most once a minute.
    pub fn rescan_models(&self) {
        let rescan = &self.0.memory.rescan;
        match rescan.get() {
            Rescan::UnderWay => return,
            Rescan::EndedAt(ended) if self.window().now() - ended < MODEL_RESCAN_COOLDOWN_MS => {
                return;
            }
            Rescan::Never | Rescan::EndedAt(_) => rescan.set(Rescan::UnderWay),
        }
        let this = self.clone();
        drop(self.start(async move {
            drop(this.load_agent_list(Some(true)).await);
            this.0
                .memory
                .rescan
                .set(Rescan::EndedAt(this.window().now()));
        }));
    }

    pub fn set_settings_open(&self, open: bool) {
        if open {
            self.set(|state| state.settings_open = true);
            return;
        }
        // Before the project is forgotten, or what was typed is saved to no project.
        self.window().leave_settings_field();
        self.set(|state| {
            state.settings_open = false;
            state.clear_project_settings_target();
        });
        let this = self.clone();
        drop(self.start(async move { this.refresh(|_| {}).await }));
    }

    /// Closes the settings, and tells whether they were open.
    #[must_use]
    pub fn leave_settings(&self) -> bool {
        let open = self.get().settings_open;
        if open {
            self.set_settings_open(false);
        }
        open
    }

    pub fn open_project_settings(
        &self,
        project_path: &str,
        project_name: &str,
        initial_tab: Option<&str>,
    ) {
        self.set(|state| {
            if state.project_settings_path.as_deref() != Some(project_path) {
                state.project_overrides = None;
            }
            state.settings_open = true;
            state.project_settings_path = Some(project_path.to_owned());
            state.project_settings_project_name = Some(project_name.to_owned());
            state.project_settings_initial_tab =
                initial_tab.filter(|tab| !tab.is_empty()).map(str::to_owned);
        });
        let this = self.clone();
        drop(self.start(async move {
            if let Err(error) = this.load_project_overrides().await {
                this.window().report_failure("settings", "load", &error);
            }
        }));
    }

    pub fn load_project_overrides(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let path = this.get().project_settings_path.clone();
            let Some(path) = path.filter(|path| !path.is_empty()) else {
                return Ok(());
            };
            let read = this.0.memory.override_reads.next();
            let overrides = this.window().project_overrides(&path).await?;
            if this.shows(&path) && this.0.memory.override_reads.is(read) {
                let shown = this.once_ahead(overrides.map(Shared::new));
                this.set(|state| state.project_overrides = shown);
            }
            Ok(())
        })
    }

    fn shows(&self, project_path: &str) -> bool {
        self.get().project_settings_path.as_deref() == Some(project_path)
    }

    /// Changes the settings of the project the panel shows, or of the one at `target`. The writes run one
    /// after the other, in the order they were asked for.
    pub fn update_project_override(
        &self,
        edit: OverrideEdit,
        target: Option<&str>,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        let asked = self.asked_override(edit, target);
        self.save_project_override(asked, None)
    }

    /// [`Self::update_project_override`] for a setting that somebody changed. As with [`Self::update_setting`], it shows at
    /// once, and no longer when it was not saved.
    pub fn update_project_setting(
        &self,
        patch: ConfigPatch,
        target: Option<&str>,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        let asked = self.asked_override(OverrideEdit::Patch(patch.clone()), target);
        let path = asked.target.clone().or_else(|| asked.path.clone());
        let shown_path = path.filter(|path| !path.is_empty() && self.shows(path));
        let number = shown_path.map(|path| {
            let number = self.0.memory.last_ahead.next();
            let mut ahead = self.0.memory.overrides_ahead.borrow_mut();
            if ahead.as_ref().is_none_or(|ahead| ahead.path != path) {
                *ahead = Some(OverridesAhead {
                    path,
                    saved: self.get().project_overrides.clone(),
                    changes: Vec::new(),
                });
            }
            if let Some(ahead) = ahead.as_mut() {
                ahead.changes.push((number, patch));
            }
            number
        });
        if number.is_some() {
            self.show_overrides_again();
        }
        self.save_project_override(asked, number)
    }

    fn asked_override(&self, edit: OverrideEdit, target: Option<&str>) -> AskedOverride {
        let state = self.get();
        AskedOverride {
            edit,
            target: target.map(str::to_owned),
            path: state.project_settings_path.clone(),
            // Without the changes on their way, as in the original. One of them may never be saved.
            overrides: self.saved_overrides(),
        }
    }

    /// What the panel shows of these settings of its project.
    fn once_ahead(&self, saved: Option<Shared<ConfigPatch>>) -> Option<Shared<ConfigPatch>> {
        let mut ahead = self.0.memory.overrides_ahead.borrow_mut();
        let path = self.get().project_settings_path.clone();
        match ahead.as_mut() {
            Some(ahead) if Some(&ahead.path) == path.as_ref() => {
                ahead.saved = saved;
                ahead.shown()
            }
            _ => saved,
        }
    }

    /// The settings of the project the panel shows, without what is not saved yet.
    fn saved_overrides(&self) -> Option<Shared<ConfigPatch>> {
        let state = self.get();
        let shown = state.project_overrides.clone()?;
        let ahead = self.0.memory.overrides_ahead.borrow();
        match ahead.as_ref() {
            Some(ahead) if Some(&ahead.path) == state.project_settings_path.as_ref() => {
                ahead.saved.clone()
            }
            _ => Some(shown),
        }
    }

    /// Shows the settings of the project with the changes that are on their way.
    fn show_overrides_again(&self) {
        let shown = match self.0.memory.overrides_ahead.borrow().as_ref() {
            Some(ahead) if self.shows(&ahead.path) => ahead.shown(),
            _ => return,
        };
        self.set(|state| state.show_overrides(shown));
    }

    /// The settings of the panel's project, while a change of them is on its way.
    fn overrides_on_their_way(&self) -> Option<Shared<ConfigPatch>> {
        let ahead = self.0.memory.overrides_ahead.borrow();
        let ahead = ahead.as_ref()?;
        let is_shown = self.shows(&ahead.path) && !ahead.changes.is_empty();
        is_shown.then(|| ahead.shown()).flatten()
    }

    /// The change with this number is saved, or never will be.
    fn end_override_ahead(&self, number: u64) {
        if let Some(ahead) = self.0.memory.overrides_ahead.borrow_mut().as_mut() {
            ahead.changes.retain(|(change, _)| *change != number);
        }
    }

    /// Nothing is on its way any more, so what shows is what is saved.
    fn forget_overrides_ahead(&self) {
        let mut ahead = self.0.memory.overrides_ahead.borrow_mut();
        if ahead.as_ref().is_some_and(|ahead| ahead.changes.is_empty()) {
            *ahead = None;
        }
    }

    fn save_project_override(
        &self,
        asked: AskedOverride,
        ahead: Option<u64>,
    ) -> Running<Result<ConfigSetResult, CaughtError>> {
        let this = self.clone();
        let earlier = self.0.memory.last_override_write.take();
        let write: Write = async move {
            if let Some(earlier) = earlier {
                drop(earlier.await);
            }
            after_this_moment().await;
            let written = this.write_project_override(asked, ahead).await;
            if let Some(ahead) = ahead {
                if written.is_err() {
                    this.end_override_ahead(ahead);
                    this.show_overrides_again();
                    // What the project's shared file sets is in none of the parts put together there.
                    let again = this.clone();
                    drop(this.start(async move { again.refresh(|_| {}).await }));
                }
                this.forget_overrides_ahead();
            }
            written
        }
        .boxed_local()
        .shared();
        self.0
            .memory
            .last_override_write
            .replace(Some(write.clone()));
        self.start(write)
    }

    async fn write_project_override(
        &self,
        asked: AskedOverride,
        ahead: Option<u64>,
    ) -> Result<ConfigSetResult, CaughtError> {
        let from_saved = matches!(asked.edit, OverrideEdit::FromSaved(_));
        let path = match &asked.target {
            Some(target) => Some(target.clone()),
            None if from_saved => asked.path,
            None => self.get().project_settings_path.clone().or(asked.path),
        };
        let Some(path) = path.filter(|path| !path.is_empty()) else {
            return Ok(ConfigSetResult { persisted: true });
        };
        let shown = self.saved_overrides();
        let current = if from_saved {
            self.window()
                .project_overrides(&path)
                .await?
                .unwrap_or_default()
        } else if asked.target.is_none() {
            shown
                .or(asked.overrides)
                .map(|overrides| ConfigPatch::clone(&overrides))
                .unwrap_or_default()
        } else if let Some(shown) = shown.filter(|_| self.shows(&path)) {
            ConfigPatch::clone(&shown)
        } else {
            self.window()
                .project_overrides(&path)
                .await?
                .unwrap_or_default()
        };
        let patch = match asked.edit {
            OverrideEdit::Patch(patch) => patch,
            OverrideEdit::FromSaved(edit) => edit(&current),
        };
        let merged = ConfigPatch(deep_merge_config(current.0, &patch.0));
        let result = self.window().set_project_overrides(&path, &merged).await?;
        let cli_paths = patch.0.get("agent").and_then(|agent| agent.get("cliPaths"));
        if cli_paths.is_some_and(|paths| !paths.is_null()) {
            drop(self.load_agent_list(None));
        }
        if let Some(ahead) = ahead {
            self.end_override_ahead(ahead);
        }
        if self.shows(&path) && (!from_saved || result.persisted) {
            // An answer to an earlier read holds what the file had before this write.
            self.0.memory.override_reads.next();
            let shown = self.once_ahead(Some(merged.into())).unwrap_or_default();
            self.set(|state| {
                if !from_saved && let Some(config) = with_overrides(&state.global_config, &shown) {
                    state.config = config.into();
                }
                state.project_overrides = Some(shown);
            });
        }
        Ok(result)
    }

    /// Paints the theme and turns motion on or off whenever a change of the settings asks for it, until what
    /// comes back is dropped.
    #[must_use = "dropping it ends it"]
    pub fn follow_appearance(&self) -> Subscription {
        let this = self.clone();
        let last = RefCell::new(self.get());
        self.store().subscribe(move |_, _| {
            let state = this.get();
            let before = last.replace(state.clone());
            this.follow_theme(&before, &state);
            if state.config.animations_enabled != before.config.animations_enabled {
                this.window().turn_motion(state.config.animations_enabled);
            }
        })
    }

    fn follow_theme(&self, before: &ConfigState, state: &ConfigState) {
        let resolved = state.resolved_theme();
        if resolved != before.resolved_theme() {
            self.window().remember_theme(&resolved);
            // The theme somebody pointed at is the one they picked, so the preview is over.
            if state.theme_preview.map(OrUnknown::from).as_ref() == Some(&resolved) {
                self.set(|state| state.theme_preview = None);
                return;
            }
        }
        let shown = state.shown_theme();
        if shown != before.shown_theme() {
            self.window().paint_theme(&shown);
        }
    }
}

/// A change of a project's settings, with what the panel showed when it was asked for.
struct AskedOverride {
    edit: OverrideEdit,
    target: Option<String>,
    path: Option<String>,
    overrides: Option<Shared<ConfigPatch>>,
}

/// The settings with a project's over them. A value of the wrong kind, from a file somebody wrote by hand, is
/// left out. The original holds it all the same, and shows every other value too.
fn with_overrides(global: &AppConfig, overrides: &ConfigPatch) -> Option<AppConfig> {
    let Ok(Value::Object(global)) = serde_json::to_value(global) else {
        return None;
    };
    let over_global = |overrides: &Map<String, Value>| -> Option<AppConfig> {
        serde_json::from_value(deep_merge_config(global.clone(), overrides).into()).ok()
    };
    over_global(&overrides.0).or_else(|| {
        over_global(&fitting_part(&overrides.0, &|part| {
            over_global(part).is_some()
        }))
    })
}

/// The values that fit, each tried with those before it. Of an object that does not fit, the part that does.
fn fitting_part(
    values: &Map<String, Value>,
    fits: &dyn Fn(&Map<String, Value>) -> bool,
) -> Map<String, Value> {
    let mut kept = Map::new();
    for (key, value) in values {
        let with = |value: Value| {
            let mut kept = kept.clone();
            kept.insert(key.clone(), value);
            kept
        };
        let mut next = with(value.clone());
        if !fits(&next)
            && let Value::Object(members) = value
        {
            let part = fitting_part(members, &|part| fits(&with(part.clone().into())));
            next = with(part.into());
        }
        if fits(&next) {
            kept = next;
        }
    }
    kept
}
