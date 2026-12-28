//! A start that must not take the screen, and what a build for developers turns on (`background-launch.ts`,
//! `background-preview.ts`, `developer-flag-defaults.ts`).

use std::sync::OnceLock;

/// Tells the app that its window opens behind the others.
pub const BACKGROUND_LAUNCH_ARG: &str = "--kangentic-background-launch";

/// The line in the restart file of a build for developers that asks for the same.
pub const DEV_RESTART_BACKGROUND_LINE: &str = "background";

/// Whether this preview stays behind the other windows. Without an answer it does not.
#[derive(Default)]
pub struct BackgroundPreview(OnceLock<Box<dyn Fn() -> bool + Send + Sync>>);

impl BackgroundPreview {
    /// `installBackgroundPreviewCheck(check)`. The app installs one, once.
    pub fn install(&self, check: impl Fn() -> bool + Send + Sync + 'static) {
        let _ = self.0.set(Box::new(check));
    }

    /// `previewStaysInBackground()`
    #[must_use]
    pub fn stays_in_background(&self) -> bool {
        self.0.get().is_some_and(|check| check())
    }
}

/// A switch under `developer` in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeveloperFlagKey {
    ActivityDebugOverlay,
    PersistConsoleLogs,
    RecordIpcTraffic,
    PreviewInspectionServer,
    PreviewEvalEnabled,
    StallProfiler,
}

impl DeveloperFlagKey {
    /// Its name in the settings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ActivityDebugOverlay => "activityDebugOverlay",
            Self::PersistConsoleLogs => "persistConsoleLogs",
            Self::RecordIpcTraffic => "recordIpcTraffic",
            Self::PreviewInspectionServer => "previewInspectionServer",
            Self::PreviewEvalEnabled => "previewEvalEnabled",
            Self::StallProfiler => "stallProfiler",
        }
    }
}

/// `defaultDeveloperFlag(key, isDevBuild, isEphemeralPreview)`: the value of a switch nobody set.
#[must_use]
pub fn default_developer_flag(
    key: DeveloperFlagKey,
    is_dev_build: bool,
    is_ephemeral_preview: bool,
) -> bool {
    match key {
        DeveloperFlagKey::PreviewInspectionServer
        | DeveloperFlagKey::PreviewEvalEnabled
        | DeveloperFlagKey::PersistConsoleLogs
        | DeveloperFlagKey::StallProfiler => is_dev_build,
        DeveloperFlagKey::RecordIpcTraffic => is_dev_build && is_ephemeral_preview,
        DeveloperFlagKey::ActivityDebugOverlay => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_defaults_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "developer-flag") {
            case.assert_returns(&default_developer_flag(
                case.argument(0),
                case.argument(1),
                case.argument(2),
            ));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "launch-words") {
            case.assert_returns(&[BACKGROUND_LAUNCH_ARG, DEV_RESTART_BACKGROUND_LINE]);
        }
    }

    #[test]
    fn a_preview_comes_forward_unless_the_check_says_no() {
        let preview = BackgroundPreview::default();
        assert!(!preview.stays_in_background());
        preview.install(|| true);
        assert!(preview.stays_in_background());
    }
}
