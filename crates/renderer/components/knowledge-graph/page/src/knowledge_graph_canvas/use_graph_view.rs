//! What the Knowledge Graph draws: the open project's map, or those of several projects: `use-graph-view.ts`.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{language_changes, t};
use kangentic_shared_content::retrieval::index_summary::sum_index;
use kangentic_shared_types::{
    KnowledgeGraphBuildProgress, KnowledgeGraphCoverageBucket, KnowledgeGraphCoverageBucketTone,
    KnowledgeGraphCoverageSummary, KnowledgeGraphProjectSummary, Number,
};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores::knowledge_graph::{GraphSnapshot, KnowledgeGraph, KnowledgeGraphState};
use kangentic_ui_stores::{ById, Shared};
use serde::Serialize;

use crate::knowledge_graph_canvas::compose_islands::{
    ComposedIslands, Island, IslandSource, RegionProjectNames, compose_islands,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphView {
    pub snapshot: Option<Shared<GraphSnapshot>>,
    /// Only with two maps or more.
    pub islands: Option<Shared<Vec<Island>>>,
    /// The project each node belongs to, by its index, once projects were chosen.
    pub node_project_ids: Option<Shared<Vec<String>>>,
    /// Only with two maps or more.
    pub region_project_names: Option<Shared<RegionProjectNames>>,
    /// The chosen projects with no map yet.
    pub pending_project_ids: Vec<String>,
    /// How wide the map is, 1 being the map of one project. The camera goes as far as this asks.
    pub world_extent: Number,
}

impl GraphView {
    fn of_one(snapshot: Option<Shared<GraphSnapshot>>, pending_project_ids: Vec<String>) -> Self {
        Self {
            snapshot,
            islands: None,
            node_project_ids: None,
            region_project_names: None,
            pending_project_ids,
            world_extent: Number::new(1.0),
        }
    }
}

fn add_buckets(
    first: KnowledgeGraphCoverageBucket,
    second: KnowledgeGraphCoverageBucket,
) -> KnowledgeGraphCoverageBucket {
    let badness = |bucket: KnowledgeGraphCoverageBucket| match bucket.tone {
        KnowledgeGraphCoverageBucketTone::Ok => 0,
        KnowledgeGraphCoverageBucketTone::Neutral => 1,
        KnowledgeGraphCoverageBucketTone::Problem => 2,
    };
    let worse = if badness(second) > badness(first) {
        second
    } else {
        first
    };
    KnowledgeGraphCoverageBucket {
        documents: first.documents + second.documents,
        chunks: first.chunks + second.chunks,
        tone: worse.tone,
    }
}

/// The coverage of several projects as one: the counts added, and a problem in one of them still a problem.
/// `None` with no project.
#[must_use]
pub fn sum_coverage<'lists>(
    summaries: impl IntoIterator<Item = &'lists KnowledgeGraphCoverageSummary>,
) -> Option<KnowledgeGraphCoverageSummary> {
    let add = |sum: KnowledgeGraphCoverageSummary, next: KnowledgeGraphCoverageSummary| {
        KnowledgeGraphCoverageSummary {
            indexed: add_buckets(sum.indexed, next.indexed),
            source_missing_but_searchable: add_buckets(
                sum.source_missing_but_searchable,
                next.source_missing_but_searchable,
            ),
            empty: add_buckets(sum.empty, next.empty),
            failed: add_buckets(sum.failed, next.failed),
            not_yet_indexed: add_buckets(sum.not_yet_indexed, next.not_yet_indexed),
            total_documents_with_chunks: sum.total_documents_with_chunks
                + next.total_documents_with_chunks,
            total_chunks: sum.total_chunks + next.total_chunks,
            total_embedded_chunks: sum.total_embedded_chunks + next.total_embedded_chunks,
            embedded_fraction: Number::ZERO,
            known_document_ids_matched: sum.known_document_ids_matched
                + next.known_document_ids_matched,
        }
    };
    let mut total = summaries.into_iter().cloned().reduce(add)?;
    total.embedded_fraction = if total.total_chunks > 0.0 {
        total.total_embedded_chunks / total.total_chunks
    } else {
        Number::ZERO
    };
    Some(total)
}

/// How far the first builds are while no map is there: the one that is the least far. `None` while one of them
/// has not said yet.
#[must_use]
pub fn least_build_progress(
    snapshots: &[Shared<GraphSnapshot>],
) -> Option<KnowledgeGraphBuildProgress> {
    let building = snapshots
        .iter()
        .filter(|entry| entry.building && entry.projection.is_none());
    let progress: Option<Vec<_>> = building.map(|entry| entry.build_progress).collect();
    progress?.into_iter().reduce(|least, next| {
        if next.percent < least.percent {
            next
        } else {
            least
        }
    })
}

/// The last map that was put together. The progress of a first build changes the chosen projects' snapshots a few
/// times a second but none of their maps, and all nodes must not be copied each time.
#[derive(Default)]
pub struct LastComposition(Option<(Vec<IslandSource>, ComposedIslands)>);

impl LastComposition {
    /// [`compose_islands`], or its last answer for the same maps in the same order under the same names.
    pub fn compose(&mut self, sources: Vec<IslandSource>) -> ComposedIslands {
        if let Some((known, composed)) = &self.0
            && *known == sources
        {
            return composed.clone();
        }
        let composed = compose_islands(&sources);
        self.0 = Some((sources, composed.clone()));
        composed
    }
}

/// What a [`GraphView`] is made of: parts of the store.
#[derive(Clone, PartialEq)]
pub struct GraphViewParts {
    pub snapshot: Option<Shared<GraphSnapshot>>,
    pub open_project_id: Option<String>,
    pub scope: Option<Shared<Vec<String>>>,
    pub scope_snapshots: ById<Option<Shared<GraphSnapshot>>>,
    pub projects: Shared<Vec<KnowledgeGraphProjectSummary>>,
}

impl GraphViewParts {
    #[must_use]
    pub fn of(state: &KnowledgeGraphState) -> Self {
        Self {
            snapshot: state.snapshot.clone(),
            open_project_id: state.project_id.clone(),
            scope: state.scope_project_ids.clone(),
            scope_snapshots: state.scope_snapshots.clone(),
            projects: state.projects.clone(),
        }
    }

    fn name_of(&self, project_id: &str) -> String {
        let project = self
            .projects
            .iter()
            .find(|project| project.id == project_id);
        // One that is not in the list any more has a name all the same.
        project.map_or_else(|| t!("Project"), |project| project.name.clone())
    }

    fn scoped(&self, project_id: &str) -> Option<&Shared<GraphSnapshot>> {
        self.scope_snapshots.get(project_id)?.as_ref()
    }

    /// The maps that are there: the open project's first, then the larger ones.
    fn ready(&self, loaded: &[(&String, &Shared<GraphSnapshot>)]) -> Vec<IslandSource> {
        let source = |(project_id, snapshot): &(&String, &Shared<GraphSnapshot>)| {
            Some(IslandSource {
                project_id: (*project_id).clone(),
                name: self.name_of(project_id),
                projection: snapshot.projection.clone()?,
            })
        };
        let mut ready: Vec<_> = loaded.iter().filter_map(source).collect();
        ready.sort_by_key(|source| {
            let is_open = self.open_project_id.as_ref() == Some(&source.project_id);
            (!is_open, Reverse(source.projection.nodes.len()))
        });
        ready
    }

    #[must_use]
    pub fn view(&self, last: &mut LastComposition) -> GraphView {
        let Some(scope) = &self.scope else {
            return GraphView::of_one(self.snapshot.clone(), Vec::new());
        };
        let loaded: Vec<_> = scope
            .iter()
            .filter_map(|project_id| Some((project_id, self.scoped(project_id)?)))
            .collect();
        let has_no_map = |project_id: &&String| {
            self.scoped(project_id)
                .is_none_or(|snapshot| snapshot.projection.is_none())
        };
        let pending: Vec<_> = scope.iter().filter(has_no_map).cloned().collect();
        let snapshots: Vec<_> = loaded
            .iter()
            .map(|(_, snapshot)| (*snapshot).clone())
            .collect();
        let Some((coverage, (first_project_id, _))) =
            sum_coverage(snapshots.iter().map(|entry| &entry.coverage)).zip(loaded.first())
        else {
            // Nothing is read yet. That is a map being built and not "no project", so that the picker stays.
            let snapshot = self.snapshot.as_ref().map(|snapshot| {
                snapshot.with(|snapshot| {
                    snapshot.projection = None;
                    snapshot.building = true;
                })
            });
            return GraphView::of_one(snapshot, pending);
        };
        let mut ready = self.ready(&loaded);
        let index: Vec<_> = snapshots.iter().map(|entry| entry.index.clone()).collect();
        let snapshot_with = |projection| {
            Some(Shared::new(GraphSnapshot {
                project_id: self
                    .open_project_id
                    .clone()
                    .unwrap_or_else(|| (*first_project_id).clone()),
                // A project that is still building beside a finished map is named by itself.
                building: Option::is_none(&projection)
                    && snapshots.iter().any(|entry| entry.building),
                build_progress: if projection.is_none() {
                    least_build_progress(&snapshots)
                } else {
                    None
                },
                projection,
                coverage: coverage.clone(),
                index: sum_index(&index),
                stale: snapshots.iter().any(|entry| entry.stale),
                semantic_available: snapshots.iter().all(|entry| entry.semantic_available),
                projection_key: None,
            }))
        };
        if ready.len() > 1 {
            let composed = last.compose(ready);
            return GraphView {
                snapshot: snapshot_with(Some(composed.projection)),
                islands: Some(composed.islands),
                node_project_ids: Some(composed.node_project_ids),
                region_project_names: Some(composed.region_project_names),
                pending_project_ids: pending,
                world_extent: composed.extent,
            };
        }
        let Some(only) = ready.pop() else {
            return GraphView::of_one(snapshot_with(None), pending);
        };
        let project_ids = vec![only.project_id; only.projection.nodes.len()];
        GraphView {
            node_project_ids: Some(Shared::new(project_ids)),
            ..GraphView::of_one(snapshot_with(Some(only.projection)), pending)
        }
    }
}

static LAST_COMPOSITION: GlobalSignal<Rc<RefCell<LastComposition>>> = Signal::global(Rc::default);

/// The [`GraphView`] of what the store holds. It is made again when a part of it changes, and the islands only
/// when one of their maps does.
#[must_use]
pub fn use_graph_view(graph: &KnowledgeGraph) -> GraphView {
    let parts = use_store(graph.store(), GraphViewParts::of);
    // `Project` is in the language it was made in.
    use_memo_with((parts, language_changes()), |(parts, _)| {
        let last = LAST_COMPOSITION.peek().clone();
        parts.view(&mut last.borrow_mut())
    })
}
