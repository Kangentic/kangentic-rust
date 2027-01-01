//! What the pointer is on: the cards beside it.

use dioxus::prelude::*;
use kangentic_i18n::{Locale, format_number, t};
use kangentic_shared_content::retrieval::task_fields::task_outcome_label;
use kangentic_shared_domain::agent::humanize_model_id;
use kangentic_shared_types::{
    KnowledgeGraphCluster, KnowledgeGraphGranularity, KnowledgeGraphNode,
    KnowledgeGraphNodeOutcome, KnowledgeGraphProjection, Number,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores::Shared;

use super::facts::{format_cost_with_tokens, format_duration};
use crate::knowledge_graph_canvas::active_clustering::region_at;
use crate::knowledge_graph_canvas::knowledge_graph_scene::cluster_hue;

/// Between the pointer and the card.
const HOVER_CARD_OFFSET: f64 = 16.0;
const HOVER_CARD_WIDTH: f64 = 260.0;
/// About the tallest it gets. It only decides on which side of the pointer the card goes.
const HOVER_CARD_MAX_HEIGHT: f64 = 190.0;

/// The pointer on the map, and the size of the map when it was there.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PointerPlace {
    pub x: f64,
    pub y: f64,
    pub container_width: f64,
    pub container_height: f64,
}

impl PointerPlace {
    /// The card goes to the other side of the pointer where it would not fit.
    fn card_style(&self) -> String {
        let Self {
            x,
            y,
            container_width,
            container_height,
        } = *self;
        let pixels = Number::new;
        let across = if x + HOVER_CARD_OFFSET + HOVER_CARD_WIDTH > container_width {
            format!(
                "right:{}px",
                pixels(container_width - x + HOVER_CARD_OFFSET)
            )
        } else {
            format!("left:{}px", pixels(x + HOVER_CARD_OFFSET))
        };
        let down = if y + HOVER_CARD_MAX_HEIGHT > container_height {
            format!(
                "bottom:{}px",
                pixels(container_height - y + HOVER_CARD_OFFSET)
            )
        } else {
            format!("top:{}px", pixels(y + HOVER_CARD_OFFSET))
        };
        format!("width:{HOVER_CARD_WIDTH}px;{across};{down}")
    }
}

fn region_color(id: Number) -> String {
    format!(
        "background-color:hsl({} 68% 70%)",
        Number::new(cluster_hue(id))
    )
}

#[component]
fn HoverFact(label: String, value: String) -> Element {
    rsx! {
        div { class: "flex items-baseline justify-between gap-3",
            dt { class: "flex-shrink-0 text-[11px] text-fg-faint", {label} }
            dd { class: "min-w-0 truncate text-[11px] text-fg-muted", {value} }
        }
    }
}

/// The conversations of a region together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RegionSummary {
    count: usize,
    done: usize,
    cost_usd: f64,
    tokens: f64,
    duration_ms: f64,
    /// The first and the last time one of them was active.
    active: Option<(f64, f64)>,
}

impl RegionSummary {
    fn of(
        nodes: &[KnowledgeGraphNode],
        granularity: KnowledgeGraphGranularity,
        region: Number,
    ) -> Self {
        let mut summary = Self::default();
        let number = |value: Option<Number>| value.map_or(0.0, Number::get);
        for node in nodes
            .iter()
            .filter(|node| region_at(node, granularity) == region)
        {
            summary.count += 1;
            summary.done += usize::from(node.outcome == Some(KnowledgeGraphNodeOutcome::Done));
            summary.cost_usd += number(node.cost_usd);
            summary.tokens += number(node.tokens);
            summary.duration_ms += number(node.duration_ms);
            let last = number(node.last_activity_ms);
            if last != 0.0 {
                let (earliest, latest) = summary.active.unwrap_or((last, last));
                summary.active = Some((earliest.min(last), latest.max(last)));
            }
        }
        summary
    }
}

/// A region of the map: how much is in it, how much of it is done, how long it took and when.
#[component]
pub fn RegionHoverCard(
    /// `None` where the pointer is on the name of an island.
    cluster: Option<KnowledgeGraphCluster>,
    projection: Shared<KnowledgeGraphProjection>,
    granularity: KnowledgeGraphGranularity,
    pointer: PointerPlace,
) -> Element {
    // The card follows the pointer, and its region stays.
    let region = cluster.as_ref().map(|cluster| cluster.id);
    let summary = use_memo_with(
        (projection, granularity, region),
        |(projection, granularity, region)| {
            region.map(|region| RegionSummary::of(&projection.nodes, *granularity, region))
        },
    );
    let Some((cluster, summary)) = cluster.zip(summary.filter(|summary| summary.count > 0)) else {
        return rsx! {};
    };
    let time = LocalTime::now();
    // A bug of the original, kept: with only times before 1970 there is no range, since its latest starts at 0.
    let active = summary.active.filter(|(_, latest)| *latest > 0.0);
    let active = active.map(|(earliest, latest)| {
        t!(
            "{earliestDate} to {latestDate}",
            earliestDate = time.format_numeric_date(earliest),
            latestDate = time.format_numeric_date(latest)
        )
    });
    #[expect(clippy::cast_precision_loss, reason = "a count of conversations")]
    let count = format_number(Locale::En, summary.count as f64);
    let cost = (summary.cost_usd > 0.0)
        .then(|| {
            format_cost_with_tokens(Some(summary.cost_usd.into()), Some(summary.tokens.into()))
        })
        .flatten();
    rsx! {
        div {
            class: "pointer-events-none absolute z-10 rounded-md border border-edge bg-surface-raised/90 px-3 py-2 shadow-lg backdrop-blur",
            "data-testid": "knowledge-graph-region-card",
            style: pointer.card_style(),
            div { class: "flex items-center gap-1.5",
                span {
                    class: "h-2 w-2 flex-shrink-0 rounded-full",
                    style: region_color(cluster.id),
                    "aria-hidden": "true",
                }
                span { class: "min-w-0 truncate text-xs font-semibold text-fg", {cluster.label} }
            }
            div { class: "mt-0.5 text-[11px] text-fg-faint", {t!("Region of the map")} }
            dl { class: "mt-2 border-t border-edge pt-1.5 space-y-0.5",
                HoverFact { label: t!("Conversations"), value: count }
                HoverFact {
                    label: task_outcome_label(KnowledgeGraphNodeOutcome::Done).show(),
                    value: t!("{doneCount} of {totalCount}", doneCount = summary.done, totalCount = summary.count),
                }
                if summary.duration_ms > 0.0 {
                    HoverFact { label: t!("Time spent"), value: format_duration(summary.duration_ms.into()) }
                }
                if let Some(cost) = cost {
                    HoverFact { label: t!("Cost"), value: cost }
                }
                if let Some(active) = active {
                    HoverFact { label: t!("Active", context: "Date range"), value: active }
                }
            }
        }
    }
}

/// A conversation. What was never recorded of it has no line.
#[component]
pub fn HoverCard(
    node: KnowledgeGraphNode,
    cluster: Option<KnowledgeGraphCluster>,
    pointer: PointerPlace,
) -> Element {
    let outcome = node.outcome.map(|outcome| {
        let dot = match outcome {
            KnowledgeGraphNodeOutcome::Done => "h-1.5 w-1.5 flex-shrink-0 rounded-full bg-active",
            KnowledgeGraphNodeOutcome::Active => {
                "h-1.5 w-1.5 flex-shrink-0 rounded-full bg-amber-400"
            }
        };
        (dot, task_outcome_label(outcome).show())
    });
    let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
    let recorded = |number: Option<Number>| number.filter(|number| *number != 0.0);
    let agent = filled(node.agent).map(|agent| match filled(node.model) {
        Some(model) => t!(
            "{agentName}, {modelName}",
            agentName = agent,
            modelName = humanize_model_id(&model).unwrap_or(model)
        ),
        None => agent,
    });
    let last_active = recorded(node.last_activity_ms)
        .map(|last| LocalTime::now().format_numeric_date(last.get()));
    rsx! {
        div {
            class: "pointer-events-none absolute z-10 rounded-md border border-edge bg-surface-raised/90 px-3 py-2 shadow-lg backdrop-blur",
            "data-testid": "knowledge-graph-hover-card",
            style: pointer.card_style(),
            div { class: "text-xs font-semibold leading-snug text-fg line-clamp-2",
                {node.title.unwrap_or_else(|| t!("Untitled conversation"))}
            }
            div { class: "mt-1.5 space-y-1",
                if let Some((dot, label)) = outcome {
                    div { class: "flex items-center gap-1.5 text-[11px]",
                        span { class: dot, "aria-hidden": "true" }
                        span { class: "text-fg-muted", {label} }
                    }
                }
                if let Some(cluster) = cluster {
                    div { class: "flex items-center gap-1.5 text-[11px]",
                        span {
                            class: "h-1.5 w-1.5 flex-shrink-0 rounded-full",
                            style: region_color(cluster.id),
                            "aria-hidden": "true",
                        }
                        span { class: "truncate text-fg-muted", {cluster.label} }
                    }
                }
            }
            dl { class: "mt-2 border-t border-edge pt-1.5 space-y-0.5",
                if let Some(agent) = agent {
                    HoverFact { label: t!("Agent"), value: agent }
                }
                if let Some(duration) = recorded(node.duration_ms) {
                    HoverFact { label: t!("Ran for"), value: format_duration(duration) }
                }
                if let Some(spend) = format_cost_with_tokens(node.cost_usd, node.tokens) {
                    HoverFact { label: t!("Cost"), value: spend }
                }
                if let Some(last_active) = last_active {
                    HoverFact { label: t!("Last active"), value: last_active }
                }
            }
        }
    }
}
