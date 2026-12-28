use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_DOLLAR_SIGN, HASH, IconData};
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;

const METRIC_TOGGLE_OPTIONS: [(UsageMetricMode, Message, IconData); 2] = [
    (UsageMetricMode::Cost, msg!("Cost"), CIRCLE_DOLLAR_SIGN),
    (UsageMetricMode::Tokens, msg!("Tokens"), HASH),
];

/// Whether the charts show costs or tokens.
#[component]
pub fn StatsMetricToggle(
    metric: UsageMetricMode,
    onchange: EventHandler<UsageMetricMode>,
) -> Element {
    let options = METRIC_TOGGLE_OPTIONS.into_iter().map(|(value, label, icon)| {
        let is_chosen = metric == value;
        rsx! {
            button {
                key: "{value:?}",
                r#type: "button",
                onclick: move |_| onchange.call(value),
                class: if is_chosen {
                    "flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-semibold cursor-pointer transition-colors bg-accent/20 text-fg shadow-sm"
                } else {
                    "flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-semibold cursor-pointer transition-colors text-fg-muted hover:text-fg hover:bg-surface-hover/40"
                },
                aria_pressed: if is_chosen { "true" } else { "false" },
                Icon { icon, size: 14.0, class: if is_chosen { "text-accent" } else { "" } }
                {label.show()}
            }
        }
    });
    rsx! {
        div {
            class: "flex items-center gap-0.5 rounded-full border border-edge bg-surface/60 p-0.5",
            role: "group",
            aria_label: t!("Chart metric"),
            "data-testid": "stats-metric-group",
            {options}
        }
    }
}

/// Holds the place of the toggle until it is known whether there are costs.
#[component]
pub fn StatsMetricTogglePlaceholder() -> Element {
    let options = METRIC_TOGGLE_OPTIONS.into_iter().map(|(value, label, icon)| {
        rsx! {
            span { key: "{value:?}", class: "flex items-center gap-1.5 px-3 py-1 text-xs font-semibold",
                Icon { icon, size: 14.0 }
                {label.show()}
            }
        }
    });
    rsx! {
        div { class: "relative", aria_busy: "true", "data-testid": "stats-metric-loading",
            div {
                class: "invisible flex items-center gap-0.5 border border-transparent p-0.5",
                aria_hidden: "true",
                {options}
            }
            div { class: "absolute inset-0 rounded-full bg-surface-hover animate-pulse" }
        }
    }
}
