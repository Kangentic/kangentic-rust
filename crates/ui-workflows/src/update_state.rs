//! How the state of the update shows in one icon and one line: on the rail, and on the Updates page.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{UpdatePhase, UpdateStatus};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CLOUD_BACKUP, CLOUD_CHECK, CLOUD_DOWNLOAD, CLOUD_EXCLAMATION_POINT};

/// Whether the update waits for the user, or for the agents.
#[must_use]
pub fn update_needs_attention(phase: UpdatePhase) -> bool {
    matches!(
        phase,
        UpdatePhase::Ready | UpdatePhase::Waiting | UpdatePhase::Blocked
    )
}

#[component]
pub fn UpdateStateIcon(phase: UpdatePhase, size: f64) -> Element {
    let icon = match phase {
        UpdatePhase::Checking => {
            return rsx! {
                Icon { icon: CLOUD_BACKUP, size, class: "animate-pulse", "aria-hidden": "true" }
            };
        }
        UpdatePhase::Downloading => CLOUD_DOWNLOAD,
        phase if update_needs_attention(phase) => CLOUD_EXCLAMATION_POINT,
        _ => CLOUD_CHECK,
    };
    rsx! {
        Icon { icon, size, "aria-hidden": "true" }
    }
}

/// `useUpdateStateTip`
#[must_use]
pub fn update_state_tip(status: &UpdateStatus) -> String {
    let version = status.version.as_deref().unwrap_or_default();
    match status.phase {
        UpdatePhase::Checking => t!("Checking for updates"),
        UpdatePhase::Downloading => t!("Downloading version {version}", version = version),
        UpdatePhase::Ready => t!("Version {version} is ready to install", version = version),
        UpdatePhase::Waiting => t!(
            "Restarts into version {version} once agents finish",
            version = version
        ),
        UpdatePhase::Blocked => t!("This install cannot update itself"),
        UpdatePhase::UpToDate => t!("Kangentic is up to date"),
        UpdatePhase::Idle if status.supported => t!("Release notes and updates"),
        UpdatePhase::Idle => t!("This build does not update itself"),
    }
}
