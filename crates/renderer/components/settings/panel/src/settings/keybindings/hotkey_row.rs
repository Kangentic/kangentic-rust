use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::keybindings::registry::KeybindingDefinition;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_common::fields::setting_text::SETTING_LABEL_CLASS;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOCK, ROTATE_CCW, TRIANGLE_EXCLAMATION_POINT};
use kangentic_ui_utils_text::look::tooltip::tip_label;

use super::key_capture_input::{KeyCaptureInput, REBIND_BUTTON_BOX_CLASS, SaveCombo};
use super::key_combo::KeyCombo;
use crate::settings::settings_card::{CardTile, InfoTip};

/// What a [`HotkeyRow`] says after the name.
#[derive(Clone, Copy)]
enum Note {
    Conflict,
    Taken,
    TerminalMayTake,
    Custom,
}

/// A shortcut in the Hotkeys tab.
#[component]
pub fn HotkeyRow(
    definition: &'static KeybindingDefinition,
    /// The combo it has now.
    #[props(into)]
    effective: String,
    is_custom: bool,
    conflict: bool,
    terminal_warn: bool,
    /// Whether another program has it.
    taken: bool,
    /// Gives what saves a new combo.
    oncommit: Callback<String, SaveCombo>,
    onreset: EventHandler<()>,
) -> Element {
    let label = definition.label.show();
    let id = definition.id;
    let note = if conflict {
        Some(Note::Conflict)
    } else if taken {
        Some(Note::Taken)
    } else if terminal_warn {
        Some(Note::TerminalMayTake)
    } else {
        is_custom.then_some(Note::Custom)
    };
    rsx! {
        CardTile { class: "flex items-center gap-3", test_id: "hotkey-row-{id}",
            div { class: "min-w-0 flex-1",
                div { class: "flex items-center gap-2 flex-wrap",
                    span { class: "flex min-w-0 max-w-full items-center gap-1.5",
                        span { class: "{SETTING_LABEL_CLASS} min-w-0 [overflow-wrap:anywhere]", {label.clone()} }
                        if let Some(description) = definition.description {
                            InfoTip { label, text: description.show() }
                        }
                    }
                    match note {
                        Some(Note::Conflict) => rsx! {
                            Pill {
                                size: PillSize::Sm,
                                class: "bg-red-500/15 text-red-400",
                                "data-testid": "hotkey-conflict-{id}",
                                Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 11.0 }
                                {" "}
                                Trans { {t!("Conflict", context: "hotkey state")} }
                            }
                        },
                        Some(Note::Taken) => rsx! {
                            Pill {
                                size: PillSize::Sm,
                                class: "bg-red-500/15 text-red-400",
                                "data-testid": "hotkey-taken-{id}",
                                Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 11.0 }
                                {" "}
                                Trans { {t!("In use by another app")} }
                            }
                        },
                        Some(Note::TerminalMayTake) => rsx! {
                            Pill { size: PillSize::Sm, class: "bg-yellow-500/15 text-yellow-400",
                                Trans { {t!("Terminal may intercept")} }
                            }
                        },
                        Some(Note::Custom) => rsx! {
                            Pill { size: PillSize::Sm, class: "bg-accent/15 text-accent",
                                Trans { {t!("Custom", context: "hotkey state")} }
                            }
                        },
                        None => rsx! {},
                    }
                }
            }
            if definition.rebindable {
                div { class: "flex items-center gap-2 flex-shrink-0",
                    KeyCaptureInput { combo: effective, oncommit }
                    Tooltip {
                        label: tip_label(!is_custom, Some(&t!("Already default")), Some(&t!("Reset to default"))),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                onclick: move |_| onreset.call(()),
                                disabled: !is_custom,
                                aria_label: t!("Reset to default"),
                                "data-testid": "hotkey-reset-{id}",
                                class: "w-7 h-7 flex items-center justify-center rounded text-fg-faint hover:text-fg-secondary hover:bg-surface-hover disabled:opacity-30 disabled:cursor-default transition-colors",
                                ..tip,
                                Icon { icon: ROTATE_CCW, size: 14.0 }
                            }
                        },
                    }
                }
            } else {
                Tooltip {
                    label: t!("This hotkey is fixed and cannot be rebound"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        div { class: "flex items-center gap-2 flex-shrink-0", ..tip,
                            KeyCombo { combo: effective.clone() }
                            // As wide as the button of the other rows.
                            span { class: "invisible {REBIND_BUTTON_BOX_CLASS}", aria_hidden: "true", {t!("Rebind")} }
                            span { class: "w-7 h-7 flex items-center justify-center",
                                Icon { icon: LOCK, size: 13.0, class: "text-fg-disabled" }
                            }
                        }
                    },
                }
            }
        }
    }
}
