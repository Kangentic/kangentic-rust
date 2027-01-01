//! How each event is told, and the look of the toasts: `NotificationsTab.tsx`.

pub mod notification_sound_picker;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{AppConfig, NotificationConfig, NotificationEventKey};
use kangentic_ui_common::controls::number_stepper::NumberStepper;
use kangentic_ui_kit::icon::{BELL, BELL_DOT, BELL_OFF, MESSAGE_SQUARE};
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardRow, CardTableHeads, CardTableRow, SettingTag, SettingsCard,
};
use kangentic_ui_settings_panel::settings::settings_registry::SettingProps;
use kangentic_ui_settings_panel::settings::shared::ToggleSwitch;
use kangentic_ui_stores::Shared;

use crate::fields::tile::{change, glyph, ids, saves, tile};
use crate::notifications_tab::notification_sound_picker::NotificationSoundPicker;

/// Whether an event raises a toast, and whether it raises a desktop notification.
fn channels(config: &NotificationConfig, event: NotificationEventKey) -> (bool, bool) {
    let (toasts, desktop) = (&config.toasts, &config.desktop);
    match event {
        NotificationEventKey::OnAgentIdle => (toasts.on_agent_idle, desktop.on_agent_idle),
        NotificationEventKey::OnAgentCrash => (toasts.on_agent_crash, desktop.on_agent_crash),
        NotificationEventKey::OnPlanComplete => (toasts.on_plan_complete, desktop.on_plan_complete),
        NotificationEventKey::OnWorkflowComplete => {
            (toasts.on_workflow_complete, desktop.on_workflow_complete)
        }
        NotificationEventKey::OnWorkflowStalled => {
            (toasts.on_workflow_stalled, desktop.on_workflow_stalled)
        }
        NotificationEventKey::OnSpawnStalled => (toasts.on_spawn_stalled, desktop.on_spawn_stalled),
    }
}

#[component]
fn NotifyChannelRow(
    event_key: NotificationEventKey,
    config: NotificationConfig,
    setting: SettingProps,
) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let mut refusal = use_signal(|| None::<String>);
    let (toast, desktop) = channels(&config, event_key);
    let event = event_key.as_str();
    let event_name = setting.label.clone();
    let footer = refusal().filter(|reason| !reason.is_empty()).map(|reason| {
        rsx! {
            div { class: "mt-1.5", "data-testid": "notify-sound-refusal-{event}",
                SettingTag { {reason} }
            }
        }
    });
    rsx! {
        CardTableRow {
            search_id: setting.search_id,
            label: setting.label,
            description: setting.description,
            switches: vec![
                rsx! {
                    ToggleSwitch {
                        checked: toast,
                        onchange: move |checked: bool| {
                            update_global.save(change(&format!("notifications.toasts.{event}"), checked));
                        },
                        aria_label: t!("{eventName} toast", eventName = &event_name),
                        test_id: "notify-channel-{event}-toast",
                    }
                },
                rsx! {
                    ToggleSwitch {
                        checked: desktop,
                        onchange: move |checked: bool| {
                            update_global.save(change(&format!("notifications.desktop.{event}"), checked));
                        },
                        aria_label: t!("{eventName} desktop notification", eventName = &event_name),
                        test_id: "notify-channel-{event}-desktop",
                    }
                },
            ],
            side: rsx! {
                NotificationSoundPicker {
                    event_key,
                    event_name: event_name.clone(),
                    config,
                    disabled: !toast && !desktop,
                    onrefused: move |reason| refusal.set(reason),
                }
            },
            footer,
        }
    }
}

#[component]
pub fn NotificationsTab(global_config: Shared<AppConfig>) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let notifications = &global_config.notifications;
    let events = [
        (
            NotificationEventKey::OnAgentIdle,
            setting_props!("notifications.onAgentIdle"),
        ),
        (
            NotificationEventKey::OnAgentCrash,
            setting_props!("notifications.onAgentCrash"),
        ),
        (
            NotificationEventKey::OnPlanComplete,
            setting_props!("notifications.onPlanComplete"),
        ),
        (
            NotificationEventKey::OnWorkflowComplete,
            setting_props!("notifications.onWorkflowComplete"),
        ),
        (
            NotificationEventKey::OnWorkflowStalled,
            setting_props!("notifications.onWorkflowStalled"),
        ),
        (
            NotificationEventKey::OnSpawnStalled,
            setting_props!("notifications.onSpawnStalled"),
        ),
    ];
    let search_ids = events
        .iter()
        .map(|(_, setting)| setting.search_id.to_owned());
    let search_ids: Vec<String> = search_ids.collect();
    rsx! {
        div { class: "space-y-4",
            {tile!(SettingsCard, "notifications.muted", {
                icon: glyph(BELL_OFF),
                checked: notifications.muted,
                onchange: saves(update_global, "notifications.muted"),
            })}
            SettingsCard {
                icon: glyph(BELL),
                label: t!("Events"),
                description: t!("How you hear about each event."),
                search_ids,
                CardTableHeads {
                    label: t!("Event", context: "notification table column"),
                    switch_columns: vec![
                        t!("Toast", context: "notification table column"),
                        t!("Desktop", context: "notification table column"),
                    ],
                    side: t!("Sound", context: "notification table column"),
                }
                for (event_key, setting) in events {
                    NotifyChannelRow {
                        key: "{event_key.as_str()}",
                        event_key,
                        config: notifications.clone(),
                        setting,
                    }
                }
            }
            {tile!(SettingsCard, "notifications.appBadge", {
                icon: glyph(BELL_DOT),
                checked: notifications.app_badge,
                onchange: saves(update_global, "notifications.appBadge"),
            })}
            SettingsCard {
                icon: glyph(MESSAGE_SQUARE),
                label: t!("Toasts"),
                description: t!("How many show at once, and for how long."),
                search_ids: ids(["notifications.toasts.maxCount", "notifications.toasts.durationSeconds"]),
                {tile!(CardRow, "notifications.toasts.maxCount", {
                    inline: true,
                    NumberStepper {
                        value: notifications.toasts.max_count,
                        onchange: saves(update_global, "notifications.toasts.maxCount"),
                        min: 1,
                        max: 10,
                        aria_label: t!("Maximum toasts on screen"),
                        test_id: "notify-toast-max-count",
                    }
                })}
                {tile!(CardRow, "notifications.toasts.durationSeconds", {
                    inline: true,
                    NumberStepper {
                        value: notifications.toasts.duration_seconds,
                        onchange: saves(update_global, "notifications.toasts.durationSeconds"),
                        min: 1,
                        max: 30,
                        aria_label: t!("How long toasts appear, in seconds"),
                        test_id: "notify-toast-duration",
                    }
                })}
            }
        }
    }
}
