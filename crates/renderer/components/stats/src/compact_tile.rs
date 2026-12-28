use dioxus::prelude::*;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;

use super::charts::number::text;
use kangentic_ui_settings_panel::app::use_stats_accounts_app;

/// `+12%` or `-3%`, in whole percent.
pub(crate) fn signed_percent(delta: f64) -> String {
    let sign = if delta >= 0.0 { "+" } else { "" };
    format!("{sign}{}%", text(js::round(delta * 100.0)))
}

#[component]
fn CompactDelta(#[props(!optional)] delta: Option<f64>, baseline: String) -> Element {
    let Some(delta) = delta.filter(|_| !baseline.is_empty()) else {
        return rsx! {};
    };
    rsx! {
        Tooltip {
            label: baseline,
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: "text-[11px] text-fg-muted tabular-nums flex-shrink-0", ..tip, {signed_percent(delta)} }
            },
        }
    }
}

/// A small tile with one value.
#[component]
pub fn CompactTile(
    label: String,
    icon: Element,
    /// The value as text. A change of it makes the tile pulse, also with a `value_node`.
    value: String,
    /// Stands in for the text.
    value_node: Option<Element>,
    sub: Option<String>,
    tip: Option<String>,
    /// How much it changed since the period before.
    delta: Option<f64>,
    /// Which period that was. Without it no change shows.
    #[props(default)]
    delta_baseline: String,
    /// What the value belongs to. Another one shows its value with no pulse.
    reset_key: String,
    test_id: String,
    #[props(default)] loading: bool,
) -> Element {
    let pulse = use_stats_accounts_app()
        .open
        .use_value_pulse(&value, &reset_key);
    let sub = sub.filter(|sub| !sub.is_empty());
    rsx! {
        Tooltip {
            label: tip.filter(|_| !loading).unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| {
                let pulse = pulse.clone();
                rsx! {
                    div {
                        class: "bg-surface-raised border border-edge rounded-lg px-3 py-2.5 min-w-0 flex items-center gap-2.5",
                        aria_busy: loading.then_some("true"),
                        "data-testid": "{test_id}",
                        ..tip,
                        span { class: "flex-shrink-0 text-fg-muted", aria_hidden: "true", {icon.clone()} }
                        div { class: "flex-1 min-w-0",
                            div { class: "text-[11px] uppercase tracking-wider [&:not(:lang(en))]:tracking-normal text-fg-muted truncate",
                                "{label}"
                            }
                            div { class: "flex items-baseline justify-between gap-1.5 mt-0.5 min-w-0",
                                span {
                                    class: "text-sm font-semibold text-fg tabular-nums truncate",
                                    "data-testid": "{test_id}-value",
                                    onmounted: move |event| pulse.keep(&event),
                                    if loading {
                                        span {
                                            class: "inline-block h-3.5 w-10 rounded bg-surface-hover animate-pulse align-middle",
                                            aria_hidden: "true",
                                        }
                                    } else if let Some(node) = &value_node {
                                        {node.clone()}
                                    } else {
                                        "{value}"
                                    }
                                }
                                if !loading {
                                    CompactDelta { delta, baseline: delta_baseline.clone() }
                                }
                            }
                            // Holds the place of the line below, so the tile keeps its height.
                            if loading {
                                div { class: "text-[11px] h-[1.5em]", aria_hidden: "true" }
                            } else if let Some(sub) = &sub {
                                div { class: "text-[11px] text-fg-muted tabular-nums truncate", "{sub}" }
                            }
                        }
                    }
                }
            },
        }
    }
}
