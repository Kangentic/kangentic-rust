//! The sound of an event, as a menu: `NotificationSoundPicker.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::notifications::PickSound;
use kangentic_i18n::t;
use kangentic_shared_domain::notifications::BUILT_IN_SOUNDS;
use kangentic_shared_types::{
    CustomSoundPick, NotificationConfig, NotificationEventKey, NotificationSound, OrUnknown,
};
use kangentic_ui_backlog::asking::{ask, go_on, use_life};
use kangentic_ui_common::overlay_popover::OverlayPopover;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_common::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::tooltip::Tooltip;
use kangentic_ui_hooks::ipc_error::rejection_message;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, PLAY};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_stats_accounts::app::use_stats_accounts_app;
use kangentic_ui_stats_accounts::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_stores_board::screen::use_effect_on;
use serde_json::json;

use crate::app::use_settings_tabs_app;
use crate::tile::change;
use crate::toast::watch_save;

const OPTION_CLASS: &str = "flex h-[30px] min-w-0 flex-1 cursor-pointer select-none items-center rounded px-2.5 text-left text-[13px] text-fg-secondary hover:bg-surface-hover";

/// The name of a sound the app or the system has. A file of the user's own has the name of the file.
fn sound_name(sound: NotificationSound) -> String {
    match sound {
        NotificationSound::Chime => t!("Chime", context: "notification sound"),
        NotificationSound::Rise => t!("Rise", context: "notification sound"),
        NotificationSound::Fall => t!("Fall", context: "notification sound"),
        NotificationSound::Tick => t!("Tick", context: "notification sound"),
        NotificationSound::System => t!("System", context: "notification sound"),
        NotificationSound::Off | NotificationSound::Custom => t!("Off", context: "notification sound"),
    }
}

/// Gives the keyboard to the next or the last button of the menu, and round at its ends.
fn move_focus(menu: &ElementRef, step: isize) {
    let Some(menu) = menu.get() else {
        return;
    };
    let options = page::all_in(&menu, "button");
    let focused = page::focused();
    let current = options
        .iter()
        .position(|option| Some(&**option) == focused.as_deref());
    // With none of them focused the original counts from the place before the first.
    let current = current.map_or(-1, usize::cast_signed);
    let next = (current + step).rem_euclid(options.len().cast_signed().max(1));
    if let Some(option) = options.get(next.unsigned_abs()) {
        page::focus(option);
    }
}

#[component]
pub fn NotificationSoundPicker(
    event_key: NotificationEventKey,
    event_name: String,
    config: NotificationConfig,
    disabled: bool,
    onrefused: Callback<Option<String>>,
) -> Element {
    let core = use_core();
    let app = use_stats_accounts_app();
    let tabs = use_settings_tabs_app();
    let update_global = use_scoped_update(SettingScope::Global);
    let life = use_life();
    let mut open = use_signal(|| false);
    let (trigger, menu) = (use_element_ref(), use_element_ref());
    let placement = use_popover_position(&trigger, &menu, open(), PopoverOptions::FIXED);
    let event = event_key.as_str();
    let sound = config.sounds.get(&OrUnknown::Known(event_key)).cloned();
    let custom_name = config.custom_sounds.get(&OrUnknown::Known(event_key)).cloned();
    let is_sound = |other: NotificationSound| sound == Some(other.into());
    let is_custom = is_sound(NotificationSound::Custom);
    let value_name = match &sound {
        Some(OrUnknown::Known(NotificationSound::Custom)) => custom_name
            .clone()
            .unwrap_or_else(|| sound_name(NotificationSound::Off)),
        Some(OrUnknown::Known(sound)) => sound_name(*sound),
        // The original has no name for one it does not know.
        _ => String::new(),
    };

    use_outside_press(open(), [&menu, &trigger], move || open.set(false));
    use_escape(open(), {
        let trigger = trigger.clone();
        move |event| {
            event.stop_propagation();
            open.set(false);
            if let Some(trigger) = trigger.get() {
                page::focus(&trigger);
            }
        }
    });
    use_effect_on(open(), {
        let menu = menu.clone();
        move |is_open| {
            let Some(menu) = menu.get().filter(|_| *is_open) else {
                return;
            };
            let first = |selector| page::all_in(&menu, selector).into_iter().next();
            if let Some(option) = first("[data-sound-selected=\"true\"]").or_else(|| first("button")) {
                page::focus(&option);
            }
        }
    });

    let preview = use_callback({
        let tabs = tabs.clone();
        move |sound: NotificationSound| (tabs.preview_event_sound)(event_key, sound)
    });
    let choose = use_callback(move |next: NotificationSound| {
        onrefused.call(None);
        open.set(false);
        update_global.save(change(&format!("notifications.sounds.{event}"), next));
        if !matches!(next, NotificationSound::Off | NotificationSound::System) {
            preview.call(next);
        }
    });
    let choose_file = use_callback(move |()| {
        open.set(false);
        onrefused.call(None);
        let (core, app, tabs, life) = (core.clone(), app.clone(), tabs.clone(), life.clone());
        drop(go_on(async move {
            let answer = ask(&core, PickSound { event_key }).await;
            let refuse = |reason: &str| {
                if !life.is_over() {
                    onrefused.call(Some(reason.to_owned()));
                }
            };
            match answer {
                Ok(CustomSoundPick::Picked { file_name }) => {
                    let patch = change(
                        "notifications",
                        json!({ "sounds": { event: NotificationSound::Custom }, "customSounds": { event: file_name } }),
                    );
                    // The panel that saves for its tabs may have closed while the dialog was open.
                    if life.is_over() {
                        watch_save(&app, app.configs.update_config(patch));
                    } else {
                        update_global.save(patch);
                    }
                    (tabs.preview_event_sound)(event_key, NotificationSound::Custom);
                }
                Ok(CustomSoundPick::Refused { reason }) => refuse(&reason),
                Ok(CustomSoundPick::Cancelled) => {}
                Err(error) => refuse(rejection_message(&error)),
            }
        }));
    });
    let option_row = |value: NotificationSound, is_playable: bool| {
        let name = sound_name(value);
        let is_chosen = is_sound(value);
        rsx! {
            div {
                key: "{value.as_str()}",
                class: if is_chosen { "flex items-center gap-1 rounded pr-1.5 bg-surface-hover" } else { "flex items-center gap-1 rounded pr-1.5 " },
                button {
                    r#type: "button",
                    role: "menuitemradio",
                    aria_checked: "{is_chosen}",
                    "data-sound-selected": "{is_chosen}",
                    "data-testid": "notify-sound-option-{value.as_str()}",
                    class: OPTION_CLASS,
                    onclick: move |_| choose.call(value),
                    {name.clone()}
                }
                if is_playable {
                    button {
                        r#type: "button",
                        aria_label: t!("Play {name}", name = &name),
                        "data-testid": "notify-sound-play-{value.as_str()}",
                        class: "flex h-[22px] w-[22px] flex-shrink-0 cursor-pointer items-center justify-center rounded text-fg-muted hover:text-fg-secondary",
                        onclick: move |_| preview.call(value),
                        Icon { icon: PLAY, size: 12.0 }
                    }
                }
            }
        }
    };
    let built_in = BUILT_IN_SOUNDS.into_iter().map(|sound| option_row(sound, true));
    let label = if disabled {
        t!("Turn on Toast or Desktop to hear a sound")
    } else if is_custom {
        custom_name.unwrap_or_default()
    } else {
        String::new()
    };
    let edge = if open() {
        "border-accent"
    } else {
        "border-edge-input"
    };
    let tone = if is_sound(NotificationSound::Off) {
        "text-fg-muted"
    } else {
        "text-fg-secondary"
    };
    let custom_ground = if is_custom { "bg-surface-hover" } else { "" };
    let button_name = t!(
        "{eventName} sound: {valueName}",
        eventName = &event_name,
        valueName = &value_name
    );
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| {
                let trigger = trigger.clone();
                rsx! {
                    span { class: "inline-flex", ..tip,
                        button {
                            onmounted: move |event| trigger.keep(&event),
                            r#type: "button",
                            disabled,
                            aria_label: button_name.clone(),
                            aria_haspopup: "menu",
                            aria_expanded: "{open()}",
                            "data-testid": "notify-sound-{event}",
                            onclick: move |_| open.toggle(),
                            class: "flex h-7 w-32 cursor-pointer select-none items-center justify-between gap-1 rounded border bg-surface-control pl-2 pr-1.5 text-xs disabled:cursor-default disabled:opacity-50 {edge} {tone}",
                            span { class: "min-w-0 truncate", {value_name.clone()} }
                            Icon { icon: CHEVRON_DOWN, size: 12.0, class: "flex-shrink-0" }
                        }
                    }
                }
            },
        }
        OverlayPopover {
            open: open(),
            popover: menu.clone(),
            portal: true,
            transform_origin: placement.center_origin(),
            role: "menu",
            class: "fixed z-[2147483646] max-h-[min(320px,var(--popover-available-height,320px))] w-[230px] overflow-y-auto rounded-md border border-edge-input bg-surface-raised p-1 shadow-xl",
            "data-testid": "notify-sound-menu-{event}",
            div {
                onkeydown: move |event| {
                    let step = match event.key() {
                        Key::ArrowDown => 1,
                        Key::ArrowUp => -1,
                        _ => return,
                    };
                    event.prevent_default();
                    move_focus(&menu, step);
                },
                {option_row(NotificationSound::Off, false)}
                div { class: "my-1 border-t border-edge" }
                {built_in}
                div { class: "my-1 border-t border-edge" }
                {option_row(NotificationSound::System, false)}
                button {
                    r#type: "button",
                    role: "menuitemradio",
                    aria_checked: "{is_custom}",
                    "data-sound-selected": "{is_custom}",
                    "data-testid": "notify-sound-option-custom",
                    class: "{OPTION_CLASS} w-full {custom_ground}",
                    onclick: move |_| choose_file.call(()),
                    {t!("Custom file...")}
                }
            }
        }
    }
}
