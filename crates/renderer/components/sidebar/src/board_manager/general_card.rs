//! The General card of a column: its name, description, icon and color.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_backlog::hex_color_picker::HexColorPicker;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_common::swimlane_icons::{SwimlaneIcon, use_icon_registry};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_RIGHT, PALETTE, SLIDERS_VERTICAL};

use crate::board_manager::column_mark::one_color;
use crate::board_manager::dialog_parts::{SettingField, role_name};
use crate::board_manager::form_layout::{SECTION_FULL_SPAN, SECTION_GRID_CLASS, SectionCard};
use crate::board_manager::manager_state::ManagerState;

const PRESET_COLORS: [&str; 10] = [
    "#6b7280", "#ef4444", "#f43f5e", "#f97316", "#f59e0b", "#10b981", "#06b6d4", "#3b82f6", "#8b5cf6",
    "#ec4899",
];

/// `/^#[0-9a-fA-F]{6}$/`
fn is_hex_color(text: &str) -> bool {
    let digits = text.strip_prefix('#');
    digits.is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
}

#[component]
pub fn GeneralCard(
    mut manager: Signal<ManagerState>,
    /// The column that shows.
    draft: Swimlane,
    name_field: ElementRef,
    /// Whether the picker of any color is open. It and the text of its field outlive a visit to another column.
    mut is_custom_open: Signal<bool>,
    mut hex_input: Signal<String>,
    onsave: EventHandler<()>,
    onpickicon: EventHandler<()>,
) -> Element {
    rsx! {
        SectionCard { id: "general", label: t!("General"), icon: SLIDERS_VERTICAL,
            div { class: SECTION_GRID_CLASS,
                SettingField { label: t!("Name"), class: SECTION_FULL_SPAN,
                    input {
                        onmounted: move |event| name_field.keep(&event),
                        r#type: "text",
                        value: draft.name.clone(),
                        placeholder: t!("Column name"),
                        oninput: move |event| manager.write().update_active(|column| column.name = event.value()),
                        onkeydown: move |event| {
                            if event.key() == Key::Enter {
                                onsave.call(());
                            }
                        },
                        "data-testid": "board-manager-name",
                        class: "w-full bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent",
                    }
                }
                Description { manager, description: draft.description.clone().unwrap_or_default() }
                div { class: "{SECTION_FULL_SPAN} flex flex-col @[720px]:flex-row @[720px]:items-start gap-3 @[720px]:gap-6",
                    div { class: "@[720px]:flex-1 min-w-0 order-3",
                        ColorField {
                            manager,
                            color: draft.color.clone(),
                            is_custom_open,
                            hex_input,
                        }
                    }
                    div { class: "hidden @[720px]:block w-px self-stretch bg-edge/50 order-2" }
                    div { class: "@[720px]:flex-1 min-w-0 order-1",
                        IconField { draft, onpickicon }
                    }
                }
            }
        }
    }
}

#[component]
fn Description(manager: Signal<ManagerState>, description: String) -> Element {
    let area = use_element_ref();
    rsx! {
        SettingField { label: t!("Description"), class: SECTION_FULL_SPAN,
            textarea {
                onmounted: move |event| area.keep_text_area(&event),
                value: description,
                placeholder: t!("What is this column for?"),
                oninput: move |event| {
                    manager.write().update_active(|column| column.description = Some(event.value()));
                },
                rows: "1",
                maxlength: "1000",
                "data-testid": "board-manager-description",
                class: "w-full bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent resize-none [field-sizing:content] max-h-[calc(2lh+0.75rem+2px)]",
            }
        }
    }
}

#[component]
fn ColorField(
    mut manager: Signal<ManagerState>,
    color: String,
    mut is_custom_open: Signal<bool>,
    mut hex_input: Signal<String>,
) -> Element {
    let lower = color.to_lowercase();
    let is_custom = !PRESET_COLORS.contains(&lower.as_str());
    let custom_look = if is_custom {
        "border-white/60 scale-110"
    } else if is_custom_open() {
        "border-white/60 bg-surface-control"
    } else {
        "border-edge-input hover:border-fg-muted bg-surface"
    };
    let custom_style = is_custom.then(|| format!("background-color:{}", one_color(&color)));
    let palette_class = if is_custom { "text-white" } else { "text-fg-muted" };
    rsx! {
        SettingField { label: t!("Color"),
            div { class: "flex gap-2 flex-wrap items-center",
                for preset in PRESET_COLORS {
                    button {
                        key: "{preset}",
                        r#type: "button",
                        onclick: move |_| {
                            manager.write().update_active(|column| column.color = preset.to_owned());
                            is_custom_open.set(false);
                        },
                        "aria-label": if lower == preset {
                            t!("Color {presetColor} (selected)", presetColor = preset)
                        } else {
                            t!("Color {presetColor}", presetColor = preset)
                        },
                        class: if lower == preset {
                            "w-6 h-6 rounded-full border-2 transition-all duration-200 border-white/60 scale-110"
                        } else {
                            "w-6 h-6 rounded-full border-2 transition-all duration-200 border-transparent hover:border-fg-faint"
                        },
                        style: "background-color:{preset}",
                    }
                }
                Tooltip {
                    label: t!("Custom color"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| is_custom_open.toggle(),
                            class: "w-7 h-7 rounded-full border-2 flex items-center justify-center transition-all duration-200 {custom_look}",
                            style: custom_style.clone(),
                            "aria-label": t!("Custom color"),
                            ..tip,
                            Icon { icon: PALETTE, size: 12.0, class: palette_class }
                        }
                    },
                }
            }
            if is_custom_open() {
                div { class: "mt-3 space-y-2",
                    HexColorPicker {
                        color: color.clone(),
                        onchange: move |next: String| {
                            manager.write().update_active(|column| column.color.clone_from(&next));
                            hex_input.set(next);
                        },
                        class: "!w-full",
                    }
                    input {
                        r#type: "text",
                        value: hex_input(),
                        oninput: move |event| {
                            let next = event.value();
                            if is_hex_color(&next) {
                                manager.write().update_active(|column| column.color = next.to_lowercase());
                            }
                            hex_input.set(next);
                        },
                        onblur: move |_| {
                            let is_valid = is_hex_color(&hex_input.peek());
                            if !is_valid {
                                hex_input.set(color.clone());
                            }
                        },
                        "aria-label": t!("Hex color value"),
                        class: "w-full bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg-tertiary font-mono focus:outline-none focus:border-accent",
                        placeholder: "#000000",
                        maxlength: "7",
                    }
                }
            }
        }
    }
}

#[component]
fn IconField(draft: Swimlane, onpickicon: EventHandler<()>) -> Element {
    let registry = use_icon_registry();
    let chosen = draft.icon.clone().filter(|icon| !icon.is_empty());
    let label = match &chosen {
        Some(name) => t!("Choose icon: {chosenIconName}", chosenIconName = name),
        None => t!("Choose icon"),
    };
    // A role this version does not know shows as it is stored.
    let role = draft.role.as_ref().map(|role| match role.known() {
        Some(_) => role_name(role),
        None => role.as_str().to_owned(),
    });
    let role = role.filter(|role| !role.is_empty());
    let text = chosen.unwrap_or_else(|| match role {
        Some(role) => t!("Default ({iconRoleName})", iconRoleName = role),
        None => t!("None"),
    });
    let warm = use_callback(move |()| registry.warm_catalog());
    rsx! {
        SettingField { label: t!("Icon"),
            button {
                r#type: "button",
                onclick: move |_| onpickicon.call(()),
                onpointerenter: move |_| warm.call(()),
                onfocus: move |_| warm.call(()),
                "data-testid": "board-manager-icon",
                "aria-label": label,
                class: "w-full flex items-center gap-2.5 bg-surface-control border border-edge-input hover:border-fg-faint rounded px-3 py-1.5 transition-colors group",
                div { class: "flex-shrink-0",
                    SwimlaneIcon { swimlane: draft, size: 14.0, dot_class: "w-2.5 h-2.5 rounded-full" }
                }
                span { class: "text-xs text-fg-tertiary flex-1 text-left truncate", {text} }
                Icon {
                    icon: CHEVRON_RIGHT,
                    size: 14.0,
                    class: "text-fg-faint group-hover:text-fg-muted flex-shrink-0",
                }
            }
        }
    }
}
