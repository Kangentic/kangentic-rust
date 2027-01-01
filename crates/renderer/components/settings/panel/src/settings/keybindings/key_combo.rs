use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_utils_board::input::keybindings::{format_combo, format_combo_segments};

/// A shortcut, with a key cap for each part.
#[component]
pub fn KeyCombo(#[props(into)] combo: String) -> Element {
    let is_mac = use_outside().is_mac();
    if combo.is_empty() {
        let not_set = t!("Not set", context: "hotkey");
        return rsx! {
            span {
                class: "text-xs text-fg-faint",
                "data-testid": "key-combo",
                "data-unbound": "true",
                aria_label: not_set.clone(),
                {not_set.clone()}
            }
        };
    }
    rsx! {
        span {
            class: "inline-flex items-center gap-1",
            "data-testid": "key-combo",
            aria_label: format_combo(&combo, is_mac),
            for (index , segment) in format_combo_segments(&combo, is_mac).into_iter().enumerate() {
                kbd {
                    key: "{index}",
                    class: "px-1.5 py-0.5 rounded text-[11px] font-medium border min-w-[20px] text-center bg-surface-raised border-edge-input text-fg-secondary",
                    {segment}
                }
            }
        }
    }
}
