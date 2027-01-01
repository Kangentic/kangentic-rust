//! What the reader chose on the map, and what of it still means something once another map or another question is there.

use std::collections::HashMap;

use kangentic_shared_types::{
    KnowledgeGraphClustering, KnowledgeGraphGranularity, KnowledgeGraphNode,
    KnowledgeGraphProjection,
};
use kangentic_ui_stores::Shared;

use crate::knowledge_graph_canvas::active_clustering::{
    DEFAULT_GRANULARITY, available_granularities,
};
use crate::knowledge_graph_canvas::color_mode_availability::{
    KnowledgeGraphColorMode, available_color_modes,
};
use crate::panel::knowledge_graph_controls::{
    FacetAvailability, KnowledgeGraphFacets, KnowledgeGraphTimeWindow, NARROWEST_WINDOW_DAYS,
    OUTCOME_ORDER,
};

pub const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// What a map offers, worked out once for each.
#[derive(Debug, Clone, PartialEq)]
pub struct MapOffers {
    /// Where each conversation is among the nodes.
    pub index_by_doc_key: HashMap<String, usize>,
    pub facets: FacetAvailability,
    /// Often one alone, and then there is nothing to choose.
    pub granularities: Vec<KnowledgeGraphGranularity>,
    pub color_modes: Vec<KnowledgeGraphColorMode>,
}

impl MapOffers {
    #[must_use]
    pub fn of(projection: Option<&KnowledgeGraphProjection>, now_ms: f64) -> Self {
        let nodes: &[KnowledgeGraphNode] = projection.map_or(&[], |projection| &projection.nodes);
        let clusterings: &[KnowledgeGraphClustering] =
            projection.map_or(&[], |projection| &projection.clusterings);
        let places = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.doc_key.clone(), index));
        Self {
            index_by_doc_key: places.collect(),
            facets: facet_availability(nodes, now_ms),
            granularities: available_granularities(clusterings),
            color_modes: available_color_modes(nodes),
        }
    }
}

/// Which filters can leave something out of this map. With every conversation inside the shortest window, each of the
/// windows shows the same, and so does a status that every node has.
#[must_use]
pub fn facet_availability(nodes: &[KnowledgeGraphNode], now_ms: f64) -> FacetAvailability {
    let cutoff = now_ms - f64::from(NARROWEST_WINDOW_DAYS) * DAY_MS;
    let count = |outcome| {
        nodes
            .iter()
            .filter(|node| node.outcome == Some(outcome))
            .count()
    };
    let present_outcomes: Vec<_> = OUTCOME_ORDER
        .into_iter()
        .filter(|outcome| count(*outcome) > 0)
        .collect();
    FacetAvailability {
        since: nodes
            .iter()
            .any(|node| node.last_activity_ms.is_some_and(|moment| moment < cutoff)),
        outcomes: present_outcomes
            .iter()
            .copied()
            .filter(|outcome| count(*outcome) != nodes.len())
            .collect(),
        present_outcomes,
    }
}

type Map = Option<Shared<KnowledgeGraphProjection>>;

/// What is chosen on the map. The numbers are places among its nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct MapChoices {
    pub selected: Option<usize>,
    /// The conversations the selected one was reached from, over links, the last one last. Another entry to the map
    /// starts it again, since a way back into another branch is worse than none.
    pub detail_trail: Vec<usize>,
    /// The map shows this conversation and what it links to alone.
    pub explore_from: Option<usize>,
    pub granularity: KnowledgeGraphGranularity,
    pub color_mode: KnowledgeGraphColorMode,
    pub facets: KnowledgeGraphFacets,
    seen_turn: Option<String>,
    seen_map: Map,
}

impl Default for MapChoices {
    fn default() -> Self {
        Self {
            selected: None,
            detail_trail: Vec::new(),
            explore_from: None,
            granularity: DEFAULT_GRANULARITY,
            color_mode: KnowledgeGraphColorMode::Cluster,
            facets: KnowledgeGraphFacets::default(),
            seen_turn: None,
            seen_map: None,
        }
    }
}

impl MapChoices {
    /// As the first map and the first question are found.
    #[must_use]
    pub fn new(turn: Option<&str>, map: &Map) -> Self {
        Self {
            seen_turn: turn.map(str::to_owned),
            seen_map: map.clone(),
            ..Self::default()
        }
    }

    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.detail_trail.clear();
    }

    /// Goes along a link, and remembers from where.
    pub fn follow_neighbor(&mut self, index: usize) {
        self.detail_trail.extend(self.selected);
        self.selected = Some(index);
    }

    /// To the conversation this one was reached from. At the start of the way it closes the detail, and a chat that is
    /// open is behind it.
    pub fn go_back(&mut self) {
        self.selected = self.detail_trail.pop();
    }

    /// Shows the selected conversation and what it links to alone.
    pub const fn explore(&mut self) {
        self.explore_from = self.selected;
    }

    /// Lets go of what means nothing with this question and this map. It runs before each drawing, so what is dead is
    /// never drawn.
    pub fn heal(&mut self, turn: Option<&str>, map: &Map, offers: &MapOffers) {
        // A new question takes the place of the neighborhood that was explored.
        let explored = self.explore_from;
        if self.seen_turn.as_deref() != turn {
            self.seen_turn = turn.map(str::to_owned);
            self.explore_from = None;
        }
        if self.seen_map != *map {
            // A bug of the original, kept: with another map in the same moment the neighborhood stays.
            self.explore_from = explored;
            self.find_again(offers);
            // Another signature has other regions, and none of them is the one that was switched off.
            let signature = |map: &Map| map.as_ref().map(|map| map.signature.clone());
            if signature(&self.seen_map) != signature(map) {
                self.facets.hidden_regions.clear();
            }
            self.seen_map.clone_from(map);
        }
        if self
            .facets
            .outcome
            .is_some_and(|outcome| !offers.facets.outcomes.contains(&outcome))
        {
            self.facets.outcome = None;
        }
        if !offers.facets.since {
            self.facets.since = KnowledgeGraphTimeWindow::Any;
        }
        if !offers.granularities.is_empty() && !offers.granularities.contains(&self.granularity) {
            self.granularity = DEFAULT_GRANULARITY;
        }
        if !offers.color_modes.contains(&self.color_mode) {
            self.color_mode = KnowledgeGraphColorMode::Cluster;
        }
    }

    /// Another map has its nodes in another order, so each conversation is looked for by its key. One that is not
    /// there any more is let go.
    fn find_again(&mut self, offers: &MapOffers) {
        let before = self.seen_map.clone();
        let found = |index: usize| {
            let node = before.as_ref()?.nodes.get(index)?;
            offers.index_by_doc_key.get(&node.doc_key).copied()
        };
        self.selected = self.selected.and_then(found);
        self.explore_from = self.explore_from.and_then(found);
        self.detail_trail = self
            .detail_trail
            .iter()
            .copied()
            .filter_map(found)
            .collect();
    }
}
