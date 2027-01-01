//! The parts with no screen.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{
    KnowledgeGraphClustering, KnowledgeGraphCoverageSummary, KnowledgeGraphGranularity,
    KnowledgeGraphNode, KnowledgeGraphProjectSummary, KnowledgeGraphSnapshot,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::active_clustering::{
    DEFAULT_GRANULARITY, available_granularities, resolve_clustering,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::answer_focus::answer_focus_indices;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::color_mode_availability::available_color_modes;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::compose_islands::{
    IslandSource, compose_islands, place_islands,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::use_graph_view::{
    GraphViewParts, LastComposition, least_build_progress, sum_coverage,
};
use kangentic_ui_knowledge_graph::knowledge_graph_chat::open_knowledge_graph_conversation::{
    Conversation, close_knowledge_graph_conversations_for_other_project,
    open_knowledge_graph_conversation,
};
use kangentic_ui_knowledge_graph::open_knowledge_graph_settings::open_knowledge_graph_settings;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::knowledge_graph::GraphSnapshot;
use kangentic_ui_window_manager::store::window_store::WindowManagers;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::load;
use crate::quiet_app::QuietApp;

/// All arguments, for a function that takes any number of them.
fn arguments<T: DeserializeOwned>(case: &Case) -> Vec<T> {
    (0..)
        .take_while(|index| case.raw_argument(*index).is_some())
        .map(|index| case.argument(index))
        .collect()
}

fn held(snapshot: KnowledgeGraphSnapshot) -> Shared<GraphSnapshot> {
    Shared::new(GraphSnapshot {
        project_id: snapshot.project_id,
        projection: snapshot.projection.map(Shared::new),
        coverage: snapshot.coverage,
        index: snapshot.index,
        building: snapshot.building,
        build_progress: snapshot.build_progress,
        stale: snapshot.stale,
        semantic_available: snapshot.semantic_available,
        projection_key: snapshot.projection_key,
    })
}

#[test]
fn the_settings_open_at_the_graph() {
    VirtualDom::new(|| rsx! {}).in_scope(ScopeId::ROOT, || {
        let quiet = QuietApp::new(&json!({}), Rc::default());
        open_knowledge_graph_settings(&quiet.app.configs);
        let state = quiet.app.configs.get();
        load("open-settings")[0].assert_returns(&json!({
            "settingsOpen": state.settings_open,
            "lastSettingsTab": state.last_settings_tab,
        }));
    });
}

#[test]
fn offers_the_granularities_that_differ() {
    for case in load("available-granularities") {
        let clusterings: Vec<KnowledgeGraphClustering> = case.argument(0);
        case.assert_returns(&available_granularities(&clusterings));
    }
}

#[test]
fn finds_the_regions_of_a_granularity() {
    for case in load("resolve-clustering") {
        let clusterings: Vec<KnowledgeGraphClustering> = case.argument(0);
        let wanted: KnowledgeGraphGranularity = case.argument(1);
        let node = KnowledgeGraphNode {
            clusters: case.argument(2),
            ..load("available-color-modes")[0]
                .argument::<Vec<KnowledgeGraphNode>>(0)
                .remove(0)
        };
        let active = resolve_clustering(&clusterings, wanted);
        case.assert_returns(&json!({
            "defaultGranularity": DEFAULT_GRANULARITY,
            "granularity": active.granularity,
            "regions": active.regions,
            "region": active.region_of(&node),
        }));
    }
}

#[test]
fn frames_what_an_answer_is_about() {
    for case in load("answer-focus") {
        let rows: Vec<Vec<String>> = case.argument(0);
        let known: Vec<String> = case.argument(1);
        let scope: Option<IndexSet<usize>> = case.argument(2);
        let index_of = |doc_key: &str| known.iter().position(|known| known == doc_key);
        case.assert_returns(&answer_focus_indices(&rows, index_of, scope.as_ref()));
    }
}

#[test]
fn offers_the_color_modes_that_say_something() {
    for case in load("available-color-modes") {
        let nodes: Vec<KnowledgeGraphNode> = case.argument(0);
        case.assert_returns(&available_color_modes(&nodes));
    }
}

#[test]
fn places_the_islands() {
    for case in load("place-islands") {
        let sizes: Vec<usize> = case.argument(0);
        let (placements, extent) = place_islands(&sizes);
        case.assert_returns(&json!({ "placements": placements, "extent": extent }));
    }
}

#[test]
fn makes_one_map_of_several() {
    for case in load("compose-islands") {
        let sources: Vec<IslandSource> = case.argument(0);
        case.assert_returns(&compose_islands(&sources));
    }
}

#[test]
fn makes_the_same_map_only_once() {
    let sources: Vec<IslandSource> = load("compose-islands")[2].argument(0);
    let mut last = LastComposition::default();
    let first = last.compose(sources.clone());
    assert!(last.compose(sources.clone()).projection == first.projection);
    let renamed = sources.iter().cloned().map(|source| IslandSource {
        name: format!("{} again", source.name),
        ..source
    });
    let again = last.compose(renamed.collect());
    assert!(again.projection != first.projection);
    assert_eq!(again.projection.signature, first.projection.signature);
}

#[test]
fn adds_the_coverage_of_projects() {
    for case in load("sum-coverage") {
        let summaries: Vec<KnowledgeGraphCoverageSummary> = arguments(&case);
        case.assert_returns(&sum_coverage(&summaries));
    }
}

#[test]
fn shows_the_build_that_is_least_far() {
    for case in load("least-build-progress") {
        let snapshots: Vec<_> = arguments(&case).into_iter().map(held).collect();
        case.assert_returns(&least_build_progress(&snapshots));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    snapshot: Option<KnowledgeGraphSnapshot>,
    open_project_id: Option<String>,
    scope: Option<Shared<Vec<String>>>,
    scope_snapshots: indexmap::IndexMap<String, Option<KnowledgeGraphSnapshot>>,
    projects: Shared<Vec<KnowledgeGraphProjectSummary>>,
}

#[test]
fn shows_one_map_or_several() {
    for case in load("graph-view") {
        let given: View = case.argument(0);
        let scoped = given.scope_snapshots.into_iter();
        let parts = GraphViewParts {
            snapshot: given.snapshot.map(held),
            open_project_id: given.open_project_id,
            scope: given.scope,
            scope_snapshots: Shared::new(
                scoped
                    .map(|(id, snapshot)| (id, snapshot.map(held)))
                    .collect(),
            ),
            projects: given.projects,
        };
        case.assert_returns(&parts.view(&mut LastComposition::default()));
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", rename_all_fields = "camelCase")]
enum WindowStep {
    Open {
        session_id: String,
        project_id: Option<String>,
        #[serde(default)]
        turn_uuid: Option<String>,
        #[serde(default)]
        conversation_project_id: Option<String>,
    },
    Close {
        project_id: Option<String>,
    },
}

#[test]
fn opens_conversations_and_closes_those_of_another_project() {
    VirtualDom::new(|| rsx! {}).in_scope(ScopeId::ROOT, || {
        for case in load("conversation-windows") {
            let windows = WindowManagers::default().knowledge_graph;
            let steps: Vec<WindowStep> = case.argument(0);
            let shown = steps.into_iter().map(|step| {
                match step {
                    WindowStep::Open {
                        session_id,
                        project_id,
                        turn_uuid,
                        conversation_project_id,
                    } => {
                        let conversation = Conversation {
                            session_id,
                            project_id,
                            turn_uuid,
                            conversation_project_id,
                        };
                        open_knowledge_graph_conversation(&windows, conversation);
                    }
                    WindowStep::Close { project_id } => {
                        close_knowledge_graph_conversations_for_other_project(
                            &windows,
                            project_id.as_deref(),
                        );
                    }
                }
                let windows = windows.get();
                let row = windows.windows.values().map(|window| {
                    json!({
                        "kind": window.kind,
                        "anchor": window.anchor,
                        "sessionId": window.session_id,
                        "title": window.title,
                        "scrollToTurnUuid": window.scroll_to_turn_uuid,
                        "projectId": window.project_id,
                    })
                });
                row.collect::<Vec<_>>()
            });
            case.assert_returns(&shown.collect::<Vec<_>>());
        }
    });
}
