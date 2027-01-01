//! The panels from the JSON of a recording or a walk, each with what the map around it would hold. `ontell` hears
//! what a panel says. The tests draw them too, and `../original/panels.tsx` has the same ones of the original.

use dioxus::prelude::*;
use kangentic_shared_types::{
    KnowledgeGraphCluster, KnowledgeGraphCoverageSummary, KnowledgeGraphGranularity,
    KnowledgeGraphIndexSummary, KnowledgeGraphNode, KnowledgeGraphNodeOutcome,
    KnowledgeGraphProjectSummary, KnowledgeGraphRelatedTask,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::color_mode_availability::KnowledgeGraphColorMode;
use kangentic_ui_knowledge_graph::knowledge_graph_chat::KnowledgeGraphChat;
use kangentic_ui_knowledge_graph::panel::knowledge_graph_controls::{
    DisplayProps, FacetAvailability, KnowledgeGraphControls, KnowledgeGraphFacets,
    KnowledgeGraphTimeWindow, RegionEntry,
};
use kangentic_ui_knowledge_graph::panel::knowledge_graph_node_detail::{
    KnowledgeGraphDetailBackTarget, KnowledgeGraphNodeDetail, Neighbor,
};
use kangentic_ui_knowledge_graph::panel::knowledge_graph_projects_picker::KnowledgeGraphProjectsPicker;
use kangentic_ui_stores::Shared;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::quiet_app::turn;

/// What it does not read is said, and draws nothing.
fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone())
        .inspect_err(|error| tracing::error!(%error, "a panel could not be read"))
        .ok()
}

#[derive(Clone, Deserialize)]
struct Region {
    id: usize,
    label: String,
    count: usize,
    group: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ControlsCase {
    color_mode: KnowledgeGraphColorMode,
    available_color_modes: Vec<KnowledgeGraphColorMode>,
    show_labels: bool,
    show_titles: bool,
    show_edges: bool,
    facet_availability: FacetAvailability,
    regions: Vec<Region>,
    granularity: KnowledgeGraphGranularity,
    available_granularities: Vec<KnowledgeGraphGranularity>,
    coverage: KnowledgeGraphCoverageSummary,
    index: KnowledgeGraphIndexSummary,
    semantic_available: bool,
    edge_count: usize,
    hidden: Vec<usize>,
    since: KnowledgeGraphTimeWindow,
    outcome: Value,
    has_picker: bool,
    has_settings: bool,
}

#[component]
pub fn ShownControls(given: Value, ontell: EventHandler<(&'static str, Value)>) -> Element {
    match read::<ControlsCase>(&given) {
        Some(case) => controls(case, ontell),
        None => rsx! {},
    }
}

/// Hooks: called at the same place each time, since a case that reads once reads always.
fn controls(case: ControlsCase, ontell: EventHandler<(&'static str, Value)>) -> Element {
    let mut color = use_signal(|| case.color_mode);
    let mut labels = use_signal(|| case.show_labels);
    let mut titles = use_signal(|| case.show_titles);
    let mut edges = use_signal(|| case.show_edges);
    let mut detail = use_signal(|| case.granularity);
    let mut facets = use_signal(|| KnowledgeGraphFacets {
        hidden_regions: case.hidden.iter().copied().collect(),
        since: case.since,
        outcome: serde_json::from_value::<KnowledgeGraphNodeOutcome>(case.outcome.clone()).ok(),
    });
    let regions = case.regions.into_iter().map(|region| RegionEntry {
        id: region.id,
        label: region.label,
        count: region.count,
        group: region.group,
    });
    rsx! {
        KnowledgeGraphControls {
            display: DisplayProps {
                color_mode: color(),
                oncolormodechange: EventHandler::new(move |mode| {
                    ontell.call(("color", json!(mode)));
                    color.set(mode);
                }),
                available_color_modes: case.available_color_modes,
                show_labels: labels(),
                onshowlabelschange: EventHandler::new(move |is_on| {
                    ontell.call(("labels", json!(is_on)));
                    labels.set(is_on);
                }),
                show_titles: titles(),
                onshowtitleschange: EventHandler::new(move |is_on| {
                    ontell.call(("titles", json!(is_on)));
                    titles.set(is_on);
                }),
                show_edges: edges(),
                onshowedgeschange: EventHandler::new(move |is_on| {
                    ontell.call(("edges", json!(is_on)));
                    edges.set(is_on);
                }),
            },
            facets: facets(),
            onfacetschange: move |next: KnowledgeGraphFacets| {
                let outcome = next.outcome.map_or(json!("any"), |outcome| json!(outcome));
                ontell.call(("facets", json!([next.hidden_regions, next.since, outcome])));
                facets.set(next);
            },
            facet_availability: case.facet_availability,
            regions: regions.collect::<Vec<_>>(),
            granularity: detail(),
            available_granularities: case.available_granularities,
            ongranularitychange: move |next| {
                ontell.call(("detail", json!(next)));
                detail.set(next);
            },
            coverage: case.coverage,
            index: case.index,
            semantic_available: case.semantic_available,
            edge_count: case.edge_count,
            projects_picker: case.has_picker.then(|| rsx! { p { "picker" } }),
            onopensettings: case
                .has_settings
                .then(|| EventHandler::new(move |()| ontell.call(("settings", Value::Null)))),
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Back {
    Conversation { title: String },
    PreviousConversation,
    Chat,
}

#[derive(Clone, Deserialize)]
struct Close {
    index: usize,
    node: KnowledgeGraphNode,
    similarity: f64,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailCase {
    node: KnowledgeGraphNode,
    cluster: Option<KnowledgeGraphCluster>,
    neighbors: Vec<Close>,
    back_target: Option<Back>,
    node_project_id: Option<String>,
}

/// `has` names what the map offers: `explore` and `back`.
#[component]
pub fn ShownDetail(
    given: Value,
    has: Vec<String>,
    ontell: EventHandler<(&'static str, Value)>,
) -> Element {
    let Some(case) = read::<DetailCase>(&given) else {
        return rsx! {};
    };
    let has = |name: &str| has.iter().any(|has| has == name);
    let neighbors = case.neighbors.into_iter().map(|close| Neighbor {
        index: close.index,
        node: close.node,
        similarity: close.similarity,
    });
    rsx! {
        KnowledgeGraphNodeDetail {
            node: case.node,
            region: case.cluster.map(|cluster| cluster.label),
            neighbors: neighbors.collect::<Vec<_>>(),
            onselectneighbor: move |index: usize| ontell.call(("neighbor", json!(index))),
            onexplorefrom: has("explore").then(|| EventHandler::new(move |()| ontell.call(("explore", Value::Null)))),
            onback: has("back").then(|| EventHandler::new(move |()| ontell.call(("back", Value::Null)))),
            back_target: case.back_target.map(|target| match target {
                Back::Conversation { title } => KnowledgeGraphDetailBackTarget::Conversation(title),
                Back::PreviousConversation => KnowledgeGraphDetailBackTarget::PreviousConversation,
                Back::Chat => KnowledgeGraphDetailBackTarget::Chat,
            }),
            node_project_id: case.node_project_id,
        }
    }
}

#[component]
pub fn ShownPicker(
    projects: Value,
    open_project_id: Value,
    selected_ids: Vec<String>,
    pending_ids: Vec<String>,
    ontell: EventHandler<(&'static str, Value)>,
) -> Element {
    let projects = use_hook(|| {
        Shared::new(read::<Vec<KnowledgeGraphProjectSummary>>(&projects).unwrap_or_default())
    });
    let mut selected = use_signal(|| selected_ids);
    rsx! {
        KnowledgeGraphProjectsPicker {
            projects,
            open_project_id: open_project_id.as_str().map(str::to_owned),
            selected_ids: selected(),
            pending_ids,
            onchange: move |ids: Vec<String>| {
                ontell.call(("projects", json!(ids)));
                selected.set(ids);
            },
        }
    }
}

/// `closed` names the tasks that cannot be opened, and `asks` is whether a question goes out.
#[component]
pub fn ShownChat(
    thread: Value,
    closed: Vec<String>,
    asks: bool,
    ontell: EventHandler<(&'static str, Value)>,
) -> Element {
    let mut draft = use_signal(String::new);
    let turns = thread.as_array().into_iter().flatten().filter_map(turn);
    rsx! {
        KnowledgeGraphChat {
            thread: turns.collect::<Vec<_>>(),
            agent_name: "Agent claude",
            onask: move |question: String| {
                ontell.call(("ask", json!(question)));
                asks
            },
            onretry: move |id: String| ontell.call(("retry", json!(id))),
            onend: move |()| ontell.call(("end", Value::Null)),
            onopentask: move |task: KnowledgeGraphRelatedTask| ontell.call(("open", json!(task.key))),
            can_open_task: move |task: &KnowledgeGraphRelatedTask| !closed.contains(&task.key),
            onfocusturn: move |id: String| ontell.call(("focus", json!(id))),
            home_project_id: "p1",
            draft: draft(),
            ondraftchange: move |text: String| {
                ontell.call(("draft", json!(text)));
                draft.set(text);
            },
        }
    }
}
