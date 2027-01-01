use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::base_model_label;
use kangentic_shared_domain::js;
use kangentic_shared_types::{DesignAgentModelEffortUsage, DesignAgentUsage};
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{INFO, WALLPAPER};
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use kangentic_ui_utils_board::format::format_session::format_cost;
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::charts::number::text;
use super::use_stats_data::largest_first;

/// By rank, and every entry after the sixth has the last one.
const fn color_for(rank: usize) -> &'static str {
    match rank {
        0 => "bg-chart-1",
        1 => "bg-chart-2",
        2 => "bg-chart-3",
        3 => "bg-chart-4",
        4 => "bg-chart-5",
        _ => "bg-chart-6",
    }
}

fn entry_name(entry: &DesignAgentModelEffortUsage) -> String {
    let model = match &entry.model_id {
        None => t!("Unknown model"),
        Some(model_id) => base_model_label(entry.model_display_name.as_deref(), model_id),
    };
    let effort = match &entry.effort {
        None => t!("default", context: "agent effort level"),
        Some(effort) => js::capitalize(effort),
    };
    format!("{model} {effort}")
}

fn entry_tokens(entry: &DesignAgentModelEffortUsage) -> f64 {
    entry.input_tokens.get() + entry.output_tokens.get()
}

fn entry_value(entry: &DesignAgentModelEffortUsage, metric: UsageMetricMode) -> f64 {
    match metric {
        UsageMetricMode::Cost => entry.cost_usd.get(),
        UsageMetricMode::Tokens => entry_tokens(entry),
    }
}

fn tool_calls_text(tool_call_count: f64) -> String {
    t!(
        "{toolCallCount, plural, one {# tool call} other {# tool calls}}",
        toolCallCount = tool_call_count
    )
}

/// One model at one effort, as the lane and the legend draw it.
struct DrawnEntry {
    key: String,
    name: String,
    value: f64,
    value_text: String,
    title: String,
    color_class: &'static str,
}

fn drawn_entries(
    entries: &[DesignAgentModelEffortUsage],
    metric: UsageMetricMode,
) -> Vec<DrawnEntry> {
    let mut entries: Vec<_> = entries.iter().collect();
    entries.sort_by(|first, second| {
        largest_first(entry_value(first, metric), entry_value(second, metric))
    });
    let drawn = entries.into_iter().enumerate().map(|(rank, entry)| {
        let name = entry_name(entry);
        let value = entry_value(entry, metric);
        let part = |part: &Option<String>| part.clone().unwrap_or_default();
        DrawnEntry {
            key: [
                part(&entry.agent),
                part(&entry.model_id),
                part(&entry.effort),
            ]
            .join("\n"),
            title: t!(
                "{name}: {costText}, {toolCalls}, {tokens} tokens",
                name = &name,
                costText = format_cost(entry.cost_usd.get()),
                toolCalls = tool_calls_text(entry.tool_call_count.get()),
                tokens = format_token_count(entry_tokens(entry))
            ),
            value_text: match metric {
                UsageMetricMode::Cost => format_cost(value),
                UsageMetricMode::Tokens => format_token_count(value),
            },
            name,
            value,
            color_class: color_for(rank),
        }
    });
    drawn.collect()
}

/// What the agents that draw the designs used, by model and effort.
#[component]
pub fn DesignAgentsCard(design_agents: DesignAgentUsage, metric: UsageMetricMode) -> Element {
    let totals = &design_agents.totals;
    let entries = drawn_entries(&design_agents.by_model_effort, metric);
    let band_sum: f64 = entries
        .iter()
        .map(|entry| entry.value)
        .filter(|value| *value > 0.0)
        .sum();
    let has_band = entries.iter().any(|entry| entry.value > 0.0);
    let total_tokens = format_token_count(totals.input_tokens.get() + totals.output_tokens.get());
    let total_cost = format_cost(totals.cost_usd.get());
    let (total_value, other_line) = match metric {
        UsageMetricMode::Cost => (
            total_cost,
            t!("{totalTokensText} tokens", totalTokensText = total_tokens),
        ),
        UsageMetricMode::Tokens => (total_tokens, total_cost),
    };
    let tool_call_line = t!(
        "{0, plural, one {# tool call} other {# tool calls}}",
        0 = totals.tool_call_count.get()
    );
    let bands = entries
        .iter()
        .filter(|entry| entry.value > 0.0)
        .map(|entry| {
            let (color, share) = (entry.color_class, text(entry.value / band_sum));
            rsx! {
                Tooltip {
                    key: "{entry.key}",
                    label: entry.title.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        div {
                            class: "min-w-[3px] basis-0 rounded-[2px] {color}",
                            flex_grow: "{share}",
                            ..tip,
                        }
                    },
                }
            }
        });
    let legend = entries.iter().map(|entry| {
        let swatch = if entry.value > 0.0 {
            entry.color_class
        } else {
            "border border-fg-faint"
        };
        let (name, value_text) = (entry.name.clone(), entry.value_text.clone());
        rsx! {
            Tooltip {
                key: "{entry.key}",
                label: entry.title.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "inline-flex items-center gap-1.5 text-xs whitespace-nowrap",
                        "data-testid": "design-agents-entry",
                        ..tip,
                        span {
                            class: "w-2.5 h-2.5 rounded-[2px] flex-shrink-0 {swatch}",
                            aria_hidden: "true",
                        }
                        span { class: "text-fg-muted", "{name}" }
                        span { class: "tabular-nums text-fg-secondary", "{value_text}" }
                    }
                },
            }
        }
    });
    rsx! {
        section {
            aria_label: t!("Designers"),
            class: "@container bg-surface-raised border border-edge rounded-lg px-4 py-3",
            "data-testid": "design-agents-card",
            div { class: "flex items-center gap-2 min-w-0",
                Icon { icon: WALLPAPER, size: 14.0, class: "text-fg-muted flex-shrink-0" }
                span { class: "text-[11px] uppercase tracking-wider text-fg-muted flex-shrink-0", {t!("Designers")} }
                Tooltip {
                    label: t!("The agents that draw each task's designs, already counted in the totals above"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            aria_label: t!("About Designers"),
                            class: "flex items-center text-fg-faint hover:text-fg-muted cursor-help",
                            "data-testid": "design-agents-card-about",
                            ..tip,
                            Icon { icon: INFO, size: 12.0 }
                        }
                    },
                }
            }
            div { class: "flex flex-col mt-2.5 @[640px]:flex-row",
                div {
                    class: "flex flex-wrap items-baseline gap-x-3 gap-y-0.5 min-w-0 pb-2.5 mb-3 border-b border-edge @[640px]:flex-col @[640px]:flex-nowrap @[640px]:items-start @[640px]:w-[168px] @[640px]:flex-shrink-0 @[640px]:pb-0 @[640px]:mb-0 @[640px]:pr-4 @[640px]:mr-4 @[640px]:border-b-0 @[640px]:border-r",
                    "data-testid": "design-agents-total",
                    span { class: "text-[11px] uppercase tracking-wider text-fg-muted", {t!("Total")} }
                    span {
                        class: "text-2xl font-semibold tabular-nums leading-8 text-fg",
                        "data-testid": "design-agents-total-value",
                        {total_value}
                    }
                    span { class: "text-[11px] text-fg-muted tabular-nums", {tool_call_line} }
                    span { class: "text-[11px] text-fg-faint tabular-nums", {other_line} }
                }
                div { class: "flex-1 min-w-0 flex flex-col justify-center gap-2.5",
                    div { class: "flex h-3.5 gap-0.5", "data-testid": "design-agents-lane",
                        if has_band {
                            {bands}
                        } else {
                            div { class: "flex-1 rounded-[2px] bg-surface-hover" }
                        }
                    }
                    div { class: "flex flex-wrap gap-x-5 gap-y-1.5", "data-testid": "design-agents-legend",
                        {legend}
                    }
                }
            }
        }
    }
}
