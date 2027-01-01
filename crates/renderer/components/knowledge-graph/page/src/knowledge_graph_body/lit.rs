//! What the map shows of its nodes: what the filters leave, and what a question lights.

use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{
    KnowledgeGraphNode, KnowledgeGraphProjection, KnowledgeGraphRelatedTask, Number,
};
use kangentic_ui_stores::knowledge_graph::{ChatSearch, ChatTurn, ChatTurnStatus};

use super::choices::DAY_MS;
use crate::knowledge_graph_canvas::active_clustering::ActiveClustering;
use crate::panel::knowledge_graph_controls::{KnowledgeGraphFacets, RegionEntry};

/// With fewer conversations than this in an answer, they get the white ring too.
const FEW_LIT: usize = 3;
/// How much weaker what is related is lit when an answer's own tasks are not on the map.
const RELATED_AFTER_ANSWER: f64 = 0.3;

/// A place in a list, or the number of a region. Both are whole and not negative.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "see above"
)]
#[must_use]
pub fn whole(number: Number) -> usize {
    number.get() as usize
}

/// The regions of the map, each with how many of the drawn nodes are in it. `project_names` has the project of each
/// when the map is of several.
#[must_use]
pub fn region_entries(
    clustering: ActiveClustering<'_>,
    nodes: &[KnowledgeGraphNode],
    project_names: Option<&Vec<String>>,
) -> Vec<RegionEntry> {
    if clustering.regions.is_empty() {
        return Vec::new();
    }
    let mut counts: HashMap<usize, usize> = HashMap::new();
    for node in nodes {
        *counts.entry(whole(clustering.region_of(node))).or_default() += 1;
    }
    let entry = |cluster: &kangentic_shared_types::KnowledgeGraphCluster| {
        let id = whole(cluster.id);
        RegionEntry {
            id,
            label: cluster.label.clone(),
            count: counts.get(&id).copied().unwrap_or_default(),
            group: project_names
                .and_then(|names| names.get(id))
                .filter(|name| !name.is_empty())
                .cloned(),
        }
    };
    clustering.regions.iter().map(entry).collect()
}

/// The nodes the filters leave. `None` when nothing is filtered.
#[must_use]
pub fn facet_indices(
    nodes: &[KnowledgeGraphNode],
    facets: &KnowledgeGraphFacets,
    clustering: ActiveClustering<'_>,
    now_ms: f64,
) -> Option<IndexSet<usize>> {
    if facets.is_empty() {
        return None;
    }
    let cutoff = facets
        .since
        .days()
        .map(|days| now_ms - f64::from(days) * DAY_MS);
    let is_left = |node: &KnowledgeGraphNode| {
        let is_hidden = facets
            .hidden_regions
            .contains(&whole(clustering.region_of(node)));
        let has_outcome = facets.outcome.is_none() || node.outcome == facets.outcome;
        // One with no time is in no window: "last 30 days" is not "or unknown".
        let is_recent = cutoff
            .is_none_or(|cutoff| node.last_activity_ms.is_some_and(|moment| moment >= cutoff));
        !is_hidden && has_outcome && is_recent
    };
    let left = nodes.iter().enumerate().filter(|(_, node)| is_left(node));
    Some(left.map(|(index, _)| index).collect())
}

/// The explored conversation and all it links to, the same ones its panel names.
#[must_use]
pub fn explore_indices(projection: &KnowledgeGraphProjection, from: usize) -> IndexSet<usize> {
    let neighbors = projection.node_neighbors.get(from);
    let neighbors = neighbors
        .into_iter()
        .flatten()
        .map(|entry| whole(entry.index));
    std::iter::once(from).chain(neighbors).collect()
}

/// What the map reads of a turn. A piece of an answer changes only its text, so nothing here is worked out again for
/// one.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub status: ChatTurnStatus,
    pub rows: Vec<KnowledgeGraphRelatedTask>,
    pub related: Option<Vec<KnowledgeGraphRelatedTask>>,
    pub searches: Vec<ChatSearch>,
}

impl Asked {
    #[must_use]
    pub fn of(turn: &ChatTurn) -> Self {
        Self {
            status: turn.status,
            rows: turn.rows.clone(),
            related: turn.related.clone(),
            searches: turn.searches.clone(),
        }
    }

    fn is_done(&self) -> bool {
        self.status == ChatTurnStatus::Done
    }

    /// How strongly each node is lit, in the order the tasks name them. While the agent reads that is all it was
    /// given, and once it has answered the tasks the answer is about and nothing else.
    #[must_use]
    pub fn strengths(
        &self,
        index_by_doc_key: &HashMap<String, usize>,
    ) -> Option<IndexMap<usize, f64>> {
        if self.related.is_none() && self.rows.is_empty() {
            return None;
        }
        // An answer that names no task lights nothing. What it was given is only the closest there was.
        if self.is_done() && self.rows.is_empty() {
            return None;
        }
        let mut strengths = IndexMap::new();
        let related = self.related.as_deref().unwrap_or_default();
        if self.is_done() {
            light(&mut strengths, &self.rows, index_by_doc_key, |_| 1.0);
            if strengths.is_empty() {
                // None of its tasks is on the map. What is related still says where on it the answer came from.
                light(&mut strengths, related, index_by_doc_key, |strength| {
                    strength * RELATED_AFTER_ANSWER
                });
            }
        } else {
            light(&mut strengths, related, index_by_doc_key, |strength| {
                strength
            });
            light(&mut strengths, &self.rows, index_by_doc_key, |_| 1.0);
        }
        (!strengths.is_empty()).then_some(strengths)
    }

    /// The nodes with the white ring: what the agent's own searches found while it reads, and an answer's own when they
    /// are few.
    #[must_use]
    pub fn ringed(&self, index_by_doc_key: &HashMap<String, usize>) -> Option<IndexSet<usize>> {
        let places = |keys: &[String]| -> Vec<usize> {
            keys.iter()
                .filter_map(|key| index_by_doc_key.get(key).copied())
                .collect()
        };
        let mut ringed = IndexSet::new();
        if !self.is_done() || self.rows.is_empty() {
            ringed.extend(
                self.searches
                    .iter()
                    .flat_map(|search| places(&search.doc_keys)),
            );
        }
        let answered: Vec<usize> = self
            .rows
            .iter()
            .flat_map(|row| places(&row.doc_keys))
            .collect();
        if answered.len() < FEW_LIT {
            ringed.extend(answered);
        }
        (!ringed.is_empty()).then_some(ringed)
    }
}

/// Lights the nodes of `tasks`. The strongest counts for a node that several of them have.
fn light(
    strengths: &mut IndexMap<usize, f64>,
    tasks: &[KnowledgeGraphRelatedTask],
    index_by_doc_key: &HashMap<String, usize>,
    strength: impl Fn(f64) -> f64,
) {
    for task in tasks {
        for index in task
            .doc_keys
            .iter()
            .filter_map(|key| index_by_doc_key.get(key))
        {
            let lit = strengths.entry(*index).or_insert(0.0_f64);
            *lit = lit.max(strength(task.strength.get()));
        }
    }
}

/// All that is lit. What is explored counts before a question, being the last thing asked for, and nothing outside the
/// filters is ever lit. `None` lights everything.
#[must_use]
pub fn highlighted(
    explored: Option<&IndexSet<usize>>,
    strengths: Option<&IndexMap<usize, f64>>,
    ringed: Option<&IndexSet<usize>>,
    left: Option<&IndexSet<usize>>,
) -> Option<IndexSet<usize>> {
    let asked = explored.cloned().or_else(|| {
        let mut asked: IndexSet<usize> = strengths?.keys().copied().collect();
        asked.extend(ringed.into_iter().flatten().copied());
        Some(asked)
    });
    match (asked, left) {
        (asked, None) => asked,
        (None, Some(left)) => Some(left.clone()),
        (Some(asked), Some(left)) => Some(
            asked
                .into_iter()
                .filter(|index| left.contains(index))
                .collect(),
        ),
    }
}

/// The conversation a task opens at: the one with the passage that fits best, or its newest.
#[must_use]
pub fn conversation_for(
    task: &KnowledgeGraphRelatedTask,
    nodes: &[KnowledgeGraphNode],
    index_by_doc_key: &HashMap<String, usize>,
) -> Option<String> {
    let is_some_text = |text: &&String| !text.is_empty();
    let best = task.passage.as_ref().map(|passage| &passage.session_id);
    if let Some(best) = best.filter(is_some_text) {
        return Some(best.clone());
    }
    let mut newest: Option<(&String, f64)> = None;
    for index in task
        .doc_keys
        .iter()
        .filter_map(|key| index_by_doc_key.get(key))
    {
        let Some(node) = nodes.get(*index) else {
            continue;
        };
        let Some(session_id) = node.session_id.as_ref().filter(is_some_text) else {
            continue;
        };
        let moment = node.last_activity_ms.map_or(0.0, Number::get);
        if newest.is_none_or(|(_, known)| moment > known) {
            newest = Some((session_id, moment));
        }
    }
    newest.map(|(session_id, _)| session_id.clone())
}
