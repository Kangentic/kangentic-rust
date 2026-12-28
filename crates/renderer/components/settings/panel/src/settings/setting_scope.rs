//! Whether a setting is saved for every project or for one, and the way a tile saves it.

use dioxus::prelude::*;
use kangentic_shared_types::ConfigPatch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingScope {
    Global,
    Project,
}

impl SettingScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Project => "project",
        }
    }
}

/// A change of the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingUpdate {
    pub patch: ConfigPatch,
    pub scope: SettingScope,
    /// The project it was made for. `None` when that is the one the panel shows.
    pub project_path: Option<String>,
}

/// `SettingsPanelContext`: who saves a change.
#[derive(Clone, Copy, PartialEq)]
struct UpdateSetting(Callback<SettingUpdate>);

/// Gives everything inside a way to save: `SettingsPanelProvider`.
#[component]
pub fn SettingsPanelProvider(
    update_setting: Callback<SettingUpdate>,
    children: Element,
) -> Element {
    use_context_provider(|| UpdateSetting(update_setting));
    children
}

/// Saves a change of one scope: `useScopedUpdate(scope)`. With no panel around it does nothing. In the panel it still
/// saves when the panel is gone.
#[derive(Clone, Copy, PartialEq)]
pub struct ScopedUpdate {
    scope: SettingScope,
    update: Option<UpdateSetting>,
}

impl ScopedUpdate {
    /// For the project the panel shows.
    pub fn save(&self, patch: ConfigPatch) {
        self.save_for(patch, None);
    }

    /// For the project the change was made in, which may no longer be the one that shows.
    pub fn save_for(&self, patch: ConfigPatch, project_path: Option<String>) {
        if let Some(UpdateSetting(update)) = self.update {
            update.call(SettingUpdate {
                patch,
                scope: self.scope,
                project_path,
            });
        }
    }
}

#[must_use]
pub fn use_scoped_update(scope: SettingScope) -> ScopedUpdate {
    ScopedUpdate {
        scope,
        update: use_hook(try_consume_context::<UpdateSetting>),
    }
}
