//! Which notifications show, and what they sound like.

use kangentic_shared_types::{
    NotificationConfig, NotificationConfigDesktop, NotificationConfigToasts, NotificationEventKey,
    NotificationSound, OrUnknown,
};
use serde::{Deserialize, Serialize};

/// The task id of a notification about a Command Terminal, which has no task.
pub const COMMAND_TERMINAL_NOTIFICATION_TASK_ID: &str = "__command_terminal__";

/// The sounds the app comes with.
pub const BUILT_IN_SOUNDS: [NotificationSound; 4] = [
    NotificationSound::Chime,
    NotificationSound::Rise,
    NotificationSound::Fall,
    NotificationSound::Tick,
];
pub const CUSTOM_SOUND_EXTENSIONS: [&str; 4] = ["wav", "mp3", "ogg", "m4a"];
pub const CUSTOM_SOUND_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// A longer sound is cut off here.
pub const EVENT_SOUND_MAX_MS: u64 = 10_000;

/// The settings in force: with everything muted, no event shows anywhere.
#[must_use]
pub fn effective_notification_config(config: &NotificationConfig) -> NotificationConfig {
    let mut effective = config.clone();
    if config.muted {
        effective.desktop = NotificationConfigDesktop {
            on_agent_idle: false,
            on_agent_crash: false,
            on_plan_complete: false,
            on_workflow_complete: false,
            on_workflow_stalled: false,
            on_spawn_stalled: false,
        };
        effective.toasts = NotificationConfigToasts {
            on_agent_idle: false,
            on_agent_crash: false,
            on_plan_complete: false,
            on_workflow_complete: false,
            on_workflow_stalled: false,
            on_spawn_stalled: false,
            ..effective.toasts
        };
    }
    effective
}

/// The event's sound: off while muted, and for a custom sound whose file is not set. `None` for an event
/// the settings do not have.
#[must_use]
pub fn resolve_event_sound(
    config: &NotificationConfig,
    event: NotificationEventKey,
) -> Option<OrUnknown<NotificationSound>> {
    let event = OrUnknown::Known(event);
    let sound = config.sounds.get(&event);
    let has_file = config
        .custom_sounds
        .get(&event)
        .is_some_and(|name| !name.is_empty());
    if config.muted || (sound.is_some_and(|sound| *sound == NotificationSound::Custom) && !has_file)
    {
        return Some(NotificationSound::Off.into());
    }
    sound.cloned()
}

/// Who plays a desktop notification's sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSoundPlan {
    /// Whether the system shows it without a sound. `None` leaves that to the system.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub silent: Option<bool>,
    pub play_in_window: bool,
}

#[must_use]
pub fn desktop_sound_plan(
    sound: Option<&OrUnknown<NotificationSound>>,
    has_window: bool,
) -> DesktopSoundPlan {
    let (silent, play_in_window) = match sound {
        None => (None, false),
        Some(OrUnknown::Known(NotificationSound::Off)) => (Some(true), false),
        Some(OrUnknown::Known(NotificationSound::System)) => (Some(false), false),
        Some(_) => (Some(has_window), has_window),
    };
    DesktopSoundPlan {
        silent,
        play_in_window,
    }
}
