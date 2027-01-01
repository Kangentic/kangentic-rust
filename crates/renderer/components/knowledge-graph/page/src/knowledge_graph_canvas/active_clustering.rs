//! Which of the map's divisions into regions is on screen: `active-clustering.ts`.
//!
//! A projection brings every granularity, so another one is a lookup and no new build.

use std::collections::HashSet;

use kangentic_shared_types::{
    KnowledgeGraphCluster, KnowledgeGraphClustering, KnowledgeGraphGranularity, KnowledgeGraphNode,
    Number,
};

pub const DEFAULT_GRANULARITY: KnowledgeGraphGranularity = KnowledgeGraphGranularity::Balanced;

/// One division of the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveClustering<'map> {
    pub granularity: KnowledgeGraphGranularity,
    pub regions: &'map [KnowledgeGraphCluster],
}

impl ActiveClustering<'_> {
    /// The id of the region this node is in.
    #[must_use]
    pub fn region_of(&self, node: &KnowledgeGraphNode) -> Number {
        region_at(node, self.granularity)
    }
}

/// The id of the region a node is in at a granularity.
#[must_use]
pub fn region_at(node: &KnowledgeGraphNode, granularity: KnowledgeGraphGranularity) -> Number {
    node.clusters
        .get(&granularity)
        .copied()
        .unwrap_or(Number::ZERO)
}

fn of(
    clusterings: &[KnowledgeGraphClustering],
    granularity: KnowledgeGraphGranularity,
) -> Option<&KnowledgeGraphClustering> {
    clusterings
        .iter()
        .find(|entry| entry.granularity == granularity)
}

/// The granularities to offer. A small project has the same regions at two of them or at all three, and a choice
/// that paints the same map is none. Two with as many regions are the same one, and the default stays of any two.
/// With fewer than two left there is nothing to choose, and the list is empty.
#[must_use]
pub fn available_granularities(
    clusterings: &[KnowledgeGraphClustering],
) -> Vec<KnowledgeGraphGranularity> {
    let mut seen: HashSet<usize> = of(clusterings, DEFAULT_GRANULARITY)
        .map(|entry| entry.regions.len())
        .into_iter()
        .collect();
    let available: Vec<_> = clusterings
        .iter()
        .filter(|entry| {
            entry.granularity == DEFAULT_GRANULARITY || seen.insert(entry.regions.len())
        })
        .map(|entry| entry.granularity)
        .collect();
    if available.len() > 1 {
        available
    } else {
        Vec::new()
    }
}

/// The wanted division. A projection from before that granularity was there gives its default one, or its first.
#[must_use]
pub fn resolve_clustering(
    clusterings: &[KnowledgeGraphClustering],
    granularity: KnowledgeGraphGranularity,
) -> ActiveClustering<'_> {
    of(clusterings, granularity)
        .or_else(|| of(clusterings, DEFAULT_GRANULARITY))
        .or_else(|| clusterings.first())
        .map_or(
            ActiveClustering {
                granularity,
                regions: &[],
            },
            |entry| ActiveClustering {
                granularity: entry.granularity,
                regions: &entry.regions,
            },
        )
}
