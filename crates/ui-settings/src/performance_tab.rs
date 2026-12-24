//! Rendering, how many agents run at once, and when they are paused: `PerformanceTab.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::gpu_health::SetAccelerationAndRestart;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_types::{AppConfig, AppConfigGraphicsAccelerationOffBy, Number};
use kangentic_ui_backlog::asking::{Show as _, ask, go_on};
use kangentic_ui_common::dialogs::confirm_dialog::ConfirmDialog;
use kangentic_ui_common::number_stepper::NumberStepper;
use kangentic_ui_kit::icon::{
    CIRCLE_PAUSE, GAUGE, GLOBE, LAPTOP, LIST_ORDERED, ROTATE_CW, TRIANGLE_EXCLAMATION_POINT,
};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_stats_accounts::app::use_stats_accounts_app;
use kangentic_ui_stats_accounts::setting_props;
use kangentic_ui_stats_accounts::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_stats_accounts::settings::settings_card::{
    CardAttachedLine, CardRow, CardTile, CardToggleRow, SettingsCard,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

use crate::tile::{glyph, ids, saves, tile};

#[expect(
    clippy::cast_possible_truncation,
    reason = "a count of agents or minutes, which is whole and small"
)]
fn whole(number: Number) -> i64 {
    number.get() as i64
}

#[component]
pub fn PerformanceTab(global_config: Shared<AppConfig>) -> Element {
    let core = use_core();
    let app = use_stats_accounts_app();
    let update_global = use_scoped_update(SettingScope::Global);
    let agent = &global_config.agent;
    let agent_queue_on = agent_session_cap(Some(agent)).is_some();
    let turned_off_by_app = !global_config.graphics_acceleration_enabled
        && global_config.graphics_acceleration_off_by == Some(AppConfigGraphicsAccelerationOffBy::App.into());
    // What the switch was set to, until the person has said whether to restart.
    let mut pending = use_signal(|| None::<bool>);
    let is_restarting = use_hook(|| Rc::new(Cell::new(false)));
    let confirm = move |enabled: bool| {
        if is_restarting.replace(true) {
            return;
        }
        let (core, app, is_restarting) = (core.clone(), app.clone(), Rc::clone(&is_restarting));
        drop(go_on(async move {
            match ask(&core, SetAccelerationAndRestart { enabled }).await {
                Ok(()) => drop(app.configs.load_config()),
                Err(error) => {
                    tracing::error!(?error, "Graphics acceleration restart failed");
                    app.toasts.add_toast(NewToast::timed(
                        ToastVariant::Error,
                        t!("Couldn't restart"),
                        t!("Restart Kangentic to apply the change."),
                    ));
                }
            }
            is_restarting.set(false);
            pending.show(None);
        }));
    };
    let idle_minutes = setting_props!("agent.idleTimeoutMinutes");
    let idle_minutes = agent.idle_timeout_enabled.then(|| CardAttachedLine {
        label: idle_minutes.label.clone(),
        search_id: Some(idle_minutes.search_id.to_owned()),
        control: rsx! {
            NumberStepper {
                value: whole(agent.idle_timeout_minutes),
                onchange: saves(update_global, "agent.idleTimeoutMinutes"),
                min: 1,
                max: 240,
                aria_label: idle_minutes.label,
                test_id: "idle-timeout-minutes",
            }
        },
    });
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(GAUGE),
                label: t!("Rendering"),
                description: t!("Hardware rendering and motion across the whole app."),
                search_ids: ids(["graphicsAccelerationEnabled", "animationsEnabled"]),
                {tile!(CardToggleRow, "graphicsAccelerationEnabled", {
                    checked: global_config.graphics_acceleration_enabled,
                    onchange: move |value| pending.set(Some(value)),
                })}
                if turned_off_by_app {
                    CardTile { class: "flex items-start gap-2.5", test_id: "graphics-acceleration-notice",
                        Icon {
                            icon: TRIANGLE_EXCLAMATION_POINT,
                            size: 16.0,
                            class: "text-warning mt-0.5 flex-shrink-0",
                        }
                        p { class: "text-sm text-fg-muted",
                            {t!("Kangentic turned this off after repeated failures.")}
                        }
                    }
                }
                {tile!(CardToggleRow, "animationsEnabled", {
                    checked: global_config.animations_enabled,
                    onchange: saves(update_global, "animationsEnabled"),
                })}
            }
            {tile!(SettingsCard, "agent.maxConcurrentSessionsEnabled", {
                icon: glyph(LIST_ORDERED),
                search_ids: ids(["agent.maxConcurrentSessions"]),
                checked: agent_queue_on,
                onchange: saves(update_global, "agent.maxConcurrentSessionsEnabled"),
                test_id: "settings-card-agent-queue",
                if agent_queue_on {
                    {tile!(CardRow, "agent.maxConcurrentSessions", {
                        inline: true,
                        NumberStepper {
                            value: whole(agent.max_concurrent_sessions),
                            onchange: saves(update_global, "agent.maxConcurrentSessions"),
                            min: 1,
                            aria_label: setting_props!("agent.maxConcurrentSessions").label,
                            test_id: "max-concurrent-sessions",
                        }
                    })}
                }
            })}
            SettingsCard {
                icon: glyph(CIRCLE_PAUSE),
                label: t!("Pausing agents"),
                description: t!("When Kangentic pauses agents that are waiting on you."),
                search_ids: ids(["agent.idleTimeoutEnabled", "agent.idleTimeoutMinutes"]),
                test_id: "settings-card-pausing-agents",
                {tile!(CardToggleRow, "agent.idleTimeoutEnabled", {
                    checked: agent.idle_timeout_enabled,
                    onchange: saves(update_global, "agent.idleTimeoutEnabled"),
                    attached: idle_minutes,
                })}
            }
            {tile!(SettingsCard, "closeIdleBrowsers", {
                icon: glyph(GLOBE),
                checked: global_config.close_idle_browsers,
                onchange: saves(update_global, "closeIdleBrowsers"),
                test_id: "settings-card-idle-browsers",
            })}
            SettingsCard {
                icon: glyph(LAPTOP),
                label: setting_props!("stayAwake").label,
                description: t!("Keeps your computer awake while any agent is running."),
                search_id: "stayAwake",
                checked: global_config.stay_awake,
                onchange: saves(update_global, "stayAwake"),
                test_id: "settings-card-stay-awake",
            }
            if let Some(enabled) = pending() {
                ConfirmDialog {
                    test_id: "graphics-restart-confirm",
                    icon: rsx! {
                        Icon { icon: ROTATE_CW, size: 16.0, class: "text-accent-fg" }
                    },
                    title: if enabled { t!("Restart with graphics acceleration?") } else { t!("Restart without graphics acceleration?") },
                    message: t!("Kangentic restarts to apply this. Running agents are suspended and resume after the restart."),
                    confirm_label: t!("Restart now"),
                    onconfirm: move |_| confirm(enabled),
                    oncancel: move |()| pending.set(None),
                }
            }
        }
    }
}
