use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;

use crate::Tooltip;
use crate::fields::setting_text::SettingText;
use crate::page;

/// The fill of a card one can press, and of one that cannot be pressed.
pub struct ToggleCardSurface {
    pub enabled: &'static str,
    pub disabled: &'static str,
}

pub const TOGGLE_CARD_SURFACE: ToggleCardSurface = ToggleCardSurface {
    enabled: "bg-surface-control border-edge-input hover:bg-[color-mix(in_oklab,var(--color-surface-control),var(--color-fg)_5%)]",
    disabled: "bg-surface-control border-edge-input",
};

/// The switch alone. What it stands on says what it is.
#[component]
pub fn ToggleIndicator(checked: bool, #[props(default)] class: String) -> Element {
    let track = if checked {
        "bg-accent"
    } else {
        "bg-edge-input"
    };
    let thumb = if checked {
        "translate-x-[18px]"
    } else {
        "translate-x-[3px]"
    };
    rsx! {
        span {
            "aria-hidden": "true",
            class: "relative inline-flex h-5 w-9 items-center rounded-full transition-colors flex-shrink-0 {track} {class}",
            span { class: "inline-block h-3.5 w-3.5 rounded-full bg-white transition-transform {thumb}" }
        }
    }
}

/// A setting that is on or off, with a switch. All of the card is the button.
#[component]
pub fn ToggleCard(
    #[props(into)] label: String,
    #[props(into)] description: String,
    checked: bool,
    onchange: EventHandler<bool>,
    icon: Option<Element>,
    aria_label: Option<String>,
    #[props(default)] disabled: bool,
    /// More about it, in the tooltip of an icon after the label.
    info: Option<String>,
    test_id: Option<String>,
) -> Element {
    let look = if disabled {
        format!(
            "{} opacity-50 cursor-not-allowed",
            TOGGLE_CARD_SURFACE.disabled
        )
    } else {
        format!("cursor-pointer {}", TOGGLE_CARD_SURFACE.enabled)
    };
    let label_trailing = info.clone().filter(|info| !info.is_empty()).map(|info| {
        rsx! {
            Tooltip {
                label: info,
                describe: false,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        "aria-hidden": "true",
                        onclick: move |event: MouseEvent| page::stop(&event),
                        class: "flex-shrink-0 text-fg-faint hover:text-fg-tertiary cursor-help",
                        "data-testid": "toggle-card-info",
                        ..tip,
                        Icon { icon: INFO, size: 13.0 }
                    }
                },
            }
        }
    });
    let name = aria_label.unwrap_or_else(|| label.clone());
    rsx! {
        button {
            r#type: "button",
            role: "switch",
            "data-testid": test_id,
            "aria-checked": "{checked}",
            "aria-disabled": if disabled { "true" },
            disabled,
            "aria-label": name,
            "aria-description": info,
            onclick: move |_| {
                if !disabled {
                    onchange.call(!checked);
                }
            },
            class: "flex items-start justify-between gap-3 w-full text-left border rounded-md px-3.5 py-2.5 transition-colors focus:outline-none focus-visible:border-accent {look}",
            if let Some(icon) = icon {
                span { class: "flex-shrink-0 mt-0.5 text-fg-muted", {icon} }
            }
            SettingText { class: "flex-1", label, description, label_trailing }
            ToggleIndicator { checked, class: "mt-0.5" }
        }
    }
}
