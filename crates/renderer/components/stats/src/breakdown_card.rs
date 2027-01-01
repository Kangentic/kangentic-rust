use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use kangentic_ui_utils_board::format::format_session::format_cost;
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::chart_card::ChartCard;
use super::charts::kng_donut::KngDonut;
use super::charts::number::text;
use super::charts::stage::Format;
use super::use_stats_data::{DonutSlice, rank_slices_by_metric, visible_slices};

/// How to write a cost and a count of tokens, kept for the life of a component.
pub(crate) fn use_metric_formats() -> (Format, Format) {
    use_hook(|| (Format::new(format_cost), Format::new(format_token_count)))
}

fn row_tip(slice: &DonutSlice, by_cost: bool, cost_known: bool) -> String {
    let label = &slice.label;
    let tokens = format_token_count(slice.value);
    let cost = format_cost(slice.cost_usd);
    if by_cost {
        t!(
            "{sliceLabel}: {cost}, {tokenCount} tokens",
            sliceLabel = label,
            cost = cost,
            tokenCount = tokens
        )
    } else if cost_known {
        t!(
            "{sliceLabel}: {tokenCount} tokens, {cost}",
            sliceLabel = label,
            tokenCount = tokens,
            cost = cost
        )
    } else {
        t!(
            "{sliceLabel}: {tokenCount} tokens",
            sliceLabel = label,
            tokenCount = tokens
        )
    }
}

/// A ring and a list of the same shares. The slice under the pointer is lit in both.
#[component]
pub fn BreakdownCard(
    title: String,
    slices: Vec<DonutSlice>,
    /// Whether anything in the range has a cost.
    cost_known: bool,
    loading: bool,
    test_id: &'static str,
    metric: UsageMetricMode,
    #[props(default = true)] animate: bool,
) -> Element {
    let by_cost = metric == UsageMetricMode::Cost && cost_known;
    let (cost_format, token_format) = use_metric_formats();
    let format = if by_cost { cost_format } else { token_format };
    let mut hovered_slice_id = use_signal(|| None::<String>);

    let shown = visible_slices(&slices, by_cost);
    let ring: Vec<DonutSlice> = shown
        .iter()
        .map(|slice| DonutSlice {
            value: slice.shown(by_cost),
            ..slice.clone()
        })
        .collect();
    let list = rank_slices_by_metric(&shown, by_cost);
    let total: f64 = ring.iter().map(|slice| slice.value).sum();
    // The first of the largest, as in the original. `max_by` would give the last.
    let leader = ring
        .iter()
        .fold(None::<&DonutSlice>, |best, slice| match best {
            Some(best) if slice.value <= best.value => Some(best),
            _ => Some(slice),
        });
    let percent = |value: f64| js::round(value / total * 100.0);
    let center_value = match leader {
        Some(leader) if total > 0.0 => format!("{}%", text(percent(leader.value))),
        _ => "-".to_owned(),
    };
    let center_label = leader
        .map(|leader| leader.label.clone())
        .unwrap_or_default();
    let written: Vec<String> = list
        .iter()
        .map(|slice| format!("{} {}", slice.label, format.write(slice.shown(by_cost))))
        .collect();
    let aria_label = format!("{title}: {}", written.join(", "));

    let rows = list.iter().map(|slice| {
        let value = slice.shown(by_cost);
        let share = if total > 0.0 { text(percent(value)) } else { "0".to_owned() };
        let width = if total > 0.0 { (value / total * 100.0).max(2.0) } else { 0.0 };
        let (label, color_var, value) = (slice.label.clone(), slice.color_var.clone(), format.write(value));
        let id = slice.id.clone();
        let is_hovered = hovered_slice_id.read().as_ref() == Some(&id);
        rsx! {
            Tooltip {
                key: "{id}",
                label: row_tip(slice, by_cost, cost_known),
                draw: move |tip: Vec<Attribute>| {
                    let entered = id.clone();
                    rsx! {
                        li {
                            class: if is_hovered {
                                "flex items-center gap-2 text-xs rounded transition-colors bg-surface-hover/40"
                            } else {
                                "flex items-center gap-2 text-xs rounded transition-colors "
                            },
                            "data-testid": "{test_id}-row",
                            "data-slice-id": "{id}",
                            onmouseenter: move |_| hovered_slice_id.set(Some(entered.clone())),
                            onmouseleave: move |_| hovered_slice_id.set(None),
                            ..tip,
                            span {
                                aria_hidden: "true",
                                class: "inline-block w-2 h-2 rounded-full flex-shrink-0",
                                style: "background-color:var({color_var})",
                            }
                            span { class: "text-fg-secondary truncate w-28 flex-shrink-0", "{label}" }
                            div {
                                class: "flex-1 min-w-4 h-1 rounded-full bg-edge/40 overflow-hidden",
                                aria_hidden: "true",
                                div {
                                    class: "h-full rounded-full",
                                    style: "width:{width}%;background-color:var({color_var})",
                                }
                            }
                            span { class: "text-fg tabular-nums", "data-testid": "{test_id}-row-value", "{value}" }
                            span { class: "text-fg-muted tabular-nums w-8 text-right", "{share}%" }
                        }
                    }
                },
            }
        }
    });
    rsx! {
        ChartCard {
            title,
            loading,
            empty: !loading && list.is_empty(),
            body_class: "h-44",
            test_id,
            div { class: "h-full flex items-center gap-4",
                div { class: "h-full aspect-square flex-shrink-0",
                    KngDonut {
                        slices: ring,
                        center_value,
                        center_label,
                        value_formatter: format.clone(),
                        value_label: if by_cost { t!("cost") } else { t!("tokens") },
                        aria_label,
                        highlighted_slice_id: hovered_slice_id(),
                        on_slice_hover: move |id| hovered_slice_id.set(id),
                        animate,
                    }
                }
                ul {
                    class: "flex-1 min-w-0 overflow-y-auto overflow-x-hidden max-h-full space-y-1.5",
                    "data-testid": "{test_id}-list",
                    {rows}
                }
            }
        }
    }
}
