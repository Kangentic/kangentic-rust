use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::automations::manifest::{AutomationStatus, automation_manifest};
use kangentic_shared_types::AutomationType;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN};

use crate::automation::automation_icons::AutomationIcon;

fn is_legacy(automation_type: AutomationType) -> bool {
    automation_manifest(automation_type).status == AutomationStatus::Legacy
}

/// What the list has: each type once that can be chosen, and before them the current one when it cannot.
fn listed_types(value: AutomationType, options: &[AutomationType]) -> Vec<AutomationType> {
    let mut listed: Vec<AutomationType> = Vec::new();
    for option in options {
        if !is_legacy(*option) && !listed.contains(option) {
            listed.push(*option);
        }
    }
    if !listed.contains(&value) {
        listed.insert(0, value);
    }
    listed
}

/// The type of an automation, as a dropdown that shows the icon of each.
#[component]
pub fn AutomationTypePicker(
    value: AutomationType,
    options: Vec<AutomationType>,
    onchange: EventHandler<AutomationType>,
    #[props(into)] test_id: String,
    #[props(into)] aria_label: String,
) -> Element {
    let mut open = use_signal(|| false);
    let trigger = use_element_ref();
    let menu = use_element_ref();
    let position = PopoverOptions {
        prefer_right: PreferRight::No,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&trigger, &menu, open(), position);
    page::use_outside_press(open(), [&menu, &trigger], move || open.set(false));
    let selected = automation_manifest(value);
    rsx! {
        div { class: "relative",
            button {
                onmounted: move |event| trigger.keep(&event),
                r#type: "button",
                "data-testid": test_id.clone(),
                "aria-label": aria_label.clone(),
                "aria-haspopup": "listbox",
                "aria-expanded": "{open}",
                "data-value": value.as_str(),
                onclick: move |_| open.toggle(),
                onkeydown: move |event| match event.key() {
                    Key::Escape if open() => {
                        // Before the dialog hears it.
                        event.prevent_default();
                        page::stop(&event);
                        open.set(false);
                    }
                    Key::ArrowDown if !open() => open.set(true),
                    _ => {}
                },
                class: "flex w-full cursor-pointer items-center gap-2 rounded border border-edge-input bg-surface-control px-3 py-1.5 text-left text-sm text-fg-tertiary focus:border-accent focus:outline-none",
                AutomationIcon {
                    name: selected.icon,
                    size: 14.0,
                    class: "shrink-0 text-fg-muted",
                }
                span { class: "min-w-0 flex-1 truncate", {selected.label.show()} }
                Icon {
                    icon: CHEVRON_DOWN,
                    size: 14.0,
                    class: "shrink-0 text-fg-muted",
                }
            }
            // As in the original it goes at once and does not fade.
            if open() {
                OverlayPopover {
                    open: true,
                    popover: menu,
                    portal: true,
                    transform_origin: placement.center_origin(),
                    class: "fixed z-[2147483646] max-h-72 overflow-y-auto rounded-lg border border-edge bg-surface-raised py-1 shadow-xl",
                    "data-testid": "{test_id}-menu",
                    div { role: "listbox", "aria-label": aria_label.clone(),
                        for option in listed_types(value, &options) {
                            AutomationTypeOption {
                                key: "{option.as_str()}",
                                automation_type: option,
                                is_selected: option == value,
                                test_id: "{test_id}-option",
                                onpick: move |()| {
                                    onchange.call(option);
                                    open.set(false);
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AutomationTypeOption(
    automation_type: AutomationType,
    is_selected: bool,
    test_id: String,
    onpick: EventHandler<()>,
) -> Element {
    let entry = automation_manifest(automation_type);
    let is_legacy = is_legacy(automation_type);
    let look = if is_legacy {
        "cursor-not-allowed opacity-55"
    } else {
        "cursor-pointer hover:bg-surface-hover"
    };
    rsx! {
        Tooltip {
            label: if is_legacy { t!("This type is retired and cannot be chosen.") } else { String::new() },
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    role: "option",
                    "aria-selected": "{is_selected}",
                    disabled: is_legacy,
                    "data-testid": test_id.clone(),
                    "data-type": automation_type.as_str(),
                    onclick: move |_| {
                        if !is_legacy {
                            onpick.call(());
                        }
                    },
                    class: "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm {look}",
                    ..tip,
                    AutomationIcon {
                        name: entry.icon,
                        size: 14.0,
                        class: "shrink-0 text-fg-muted",
                    }
                    span { class: "min-w-0 flex-1 truncate text-fg", {entry.label.show()} }
                    if is_selected {
                        Icon { icon: CHECK, size: 14.0, class: "shrink-0 text-accent" }
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_is_listed_once_and_a_retired_one_only_while_it_is_the_value() {
        use AutomationType::{Notify, SpawnAgent, Webhook};
        let options = [Webhook, Notify, Webhook, SpawnAgent];
        assert_eq!(listed_types(Notify, &options), [Webhook, Notify]);
        assert_eq!(
            listed_types(SpawnAgent, &options),
            [SpawnAgent, Webhook, Notify]
        );
    }
}
