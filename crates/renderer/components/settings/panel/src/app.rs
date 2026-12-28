//! What these screens need of the rest of the app. Whoever starts a window gives one [`StatsAccountsApp`] to its
//! components. A test gives fakes.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, KeybindingsProbeGlobalResultValue, RateLimitWindow,
    RateLimitWindowIconKind, ShellGetAvailableResultItem, TerminalColorOverrides,
};
use kangentic_terminal_view::draw::color::Theme;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_kit::IconData;
use kangentic_ui_stores::Store;
use kangentic_ui_stores::accounts::Accounts;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_stores::window::Answer;

use crate::settings::accounts::login_terminal::LoginWindow;
use crate::settings::app_settings_panel::SettingsTabContext;
use crate::settings::settings_tabs::SettingsTab;

/// The parts of a [`StatsAccountsApp`].
pub struct StatsAccountsParts {
    pub dashboard: UsageDashboard,
    pub projects: Projects,
    pub sessions: Store<SessionState>,
    pub configs: Configs,
    pub accounts: Accounts,
    pub toasts: Toasts,
    pub window: Rc<dyn SettingsWindow>,
    pub open: Rc<dyn OpenParts>,
}

/// The app, as the code of these screens sees it. A clone is the same one.
#[derive(Clone)]
pub struct StatsAccountsApp(Rc<StatsAccountsParts>);

impl StatsAccountsApp {
    #[must_use]
    pub fn new(parts: StatsAccountsParts) -> Self {
        Self(Rc::new(parts))
    }
}

impl PartialEq for StatsAccountsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for StatsAccountsApp {
    type Target = StatsAccountsParts;

    fn deref(&self) -> &StatsAccountsParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_stats_accounts_app_provider(app: impl FnOnce() -> StatsAccountsApp) -> StatsAccountsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_stats_accounts_app() -> StatsAccountsApp {
    use_context::<StatsAccountsApp>()
}

/// What the settings panel asks of the main process, besides what the stores do.
pub trait SettingsWindow: LoginWindow {
    /// `shell.getAvailable`
    fn available_shells(&self) -> Answer<Vec<ShellGetAvailableResultItem>>;
    /// `font.getAvailable`
    fn available_fonts(&self) -> Answer<Vec<String>>;
    /// `boardConfig.applyPromptChange`
    fn apply_prompt_change(
        &self,
        project_path: &str,
        change: &BoardPromptChange,
    ) -> Answer<BoardPromptChangeResult>;
    /// `keybindings.probeGlobal`: whether another program has each of these combos.
    fn probe_global(
        &self,
        combos: &[String],
    ) -> Answer<IndexMap<String, KeybindingsProbeGlobalResultValue>>;
    /// `analytics.trackFeatureUsed`
    fn track_feature_used(&self, feature: &'static str);
}

/// What another crate has. Each answer that is written here is a quiet one, for a page without that crate. A
/// function whose name starts with `use_` is a hook, so call it on every draw.
pub trait OpenParts {
    /// `useValuePulse`: gives the element a class for a moment when `value` changes and `reset_key` does not.
    fn use_value_pulse(&self, value: &str, reset_key: &str) -> ElementRef {
        let _ = (value, reset_key);
        use_element_ref()
    }

    /// `useWindowResizing`: whether the window is changing its size, and for a moment after.
    fn use_window_resizing(&self) -> bool {
        false
    }

    /// Draws `IconPickerDialog` with `hideNone`. A pick with no icon only closes it.
    fn icon_picker(
        &self,
        selected_icon: String,
        onselect: Callback<Option<String>>,
        onclose: Callback<()>,
    ) -> Element {
        let _ = (selected_icon, onselect, onclose);
        rsx! {}
    }

    /// Draws a tab of the settings panel, from `settings/tabs/`. Each drawn tab is a component of its own, so
    /// this may call hooks.
    fn settings_tab(&self, tab: SettingsTab, settings: SettingsTabContext) -> Element {
        let _ = (tab, settings);
        rsx! {}
    }

    /// `RATE_LIMIT_ICON`
    fn rate_limit_icon(&self, kind: RateLimitWindowIconKind) -> Option<IconData> {
        let _ = kind;
        None
    }

    /// Draws `RateLimitTrack`, an empty one with no window. `now` is milliseconds since 1970.
    fn rate_limit_track(
        &self,
        limit_window: Option<&RateLimitWindow>,
        now: f64,
        class: &str,
    ) -> Element {
        let _ = (limit_window, now, class);
        rsx! {}
    }

    /// `formatResetMoment`: how long until a window resets.
    fn format_reset_moment(&self, epoch_seconds: f64, now: f64) -> String {
        let _ = (epoch_seconds, now);
        String::new()
    }

    /// `formatResetTime`: when a window resets, as a sentence.
    fn format_reset_time(&self, epoch_seconds: f64) -> String {
        let _ = epoch_seconds;
        String::new()
    }

    /// `buildTerminalTheme`
    fn terminal_theme(&self, colors: &TerminalColorOverrides) -> Theme {
        let _ = colors;
        Theme::default()
    }
}

/// A page with nothing of the other crates.
pub struct NoOpenParts;

impl OpenParts for NoOpenParts {}
