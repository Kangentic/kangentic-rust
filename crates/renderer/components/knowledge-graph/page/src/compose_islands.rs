//! The maps of several projects as one, an island for each: `compose-islands.ts`.
//!
//! Each project's map was laid out by itself. Here it is scaled by how many conversations it has and put in a cell
//! of a grid, and every index in it is moved on, so that the result reads like the map of one project. No link
//! goes from one island to another, because nothing was ever compared between projects.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{
    KnowledgeGraphCluster, KnowledgeGraphClustering, KnowledgeGraphEdge, KnowledgeGraphGranularity,
    KnowledgeGraphNode, KnowledgeGraphProjection, KnowledgeGraphProjectionNodeNeighborItem, Number,
};
use kangentic_ui_stores::Shared;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandSource {
    pub project_id: String,
    pub name: String,
    pub projection: Shared<KnowledgeGraphProjection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Island {
    pub project_id: String,
    pub name: String,
    /// The index of its first node.
    pub start: usize,
    /// One past the index of its last node.
    pub end: usize,
}

/// The project each region belongs to, by the region's id.
pub type RegionProjectNames = IndexMap<KnowledgeGraphGranularity, Vec<String>>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposedIslands {
    pub projection: Shared<KnowledgeGraphProjection>,
    pub islands: Shared<Vec<Island>>,
    /// The project each node came from, by the node's index.
    pub node_project_ids: Shared<Vec<String>>,
    pub region_project_names: Shared<RegionProjectNames>,
    /// How wide the map is. The map of one project is 1.
    pub extent: Number,
}

/// The part of a cell the largest island fills.
const ISLAND_FILL: f64 = 0.84;
/// The smallest an island gets beside the largest, so that a project with few conversations is still a place.
const MIN_ISLAND_SCALE: f64 = 0.32;

/// Where an island goes, around the middle of a map that is 1 wide.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub center_x: Number,
    pub center_y: Number,
    pub scale: Number,
}

impl Placement {
    fn place(value: Number, center: f64, scale: Number) -> Number {
        Number::new(center + (value.get() - 0.5) * scale.get())
    }

    fn x(&self, x: Number) -> Number {
        Self::place(x, self.center_x.get(), self.scale)
    }

    fn y(&self, y: Number) -> Number {
        Self::place(y, self.center_y.get(), self.scale)
    }

    fn z(&self, z: Number) -> Number {
        Self::place(z, 0.5, self.scale)
    }
}

/// A place for each island, by how many conversations it has, and how wide all of them are.
///
/// The grid is nearly square and filled by rows from the top. The largest island keeps its own size and the grid
/// grows around it. Were it to shrink, its nodes would come closer together and shine brighter.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "counts are far below 2^53")]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the root of a count"
)]
pub fn place_islands(sizes: &[usize]) -> (Vec<Placement>, Number) {
    if sizes.is_empty() {
        return (Vec::new(), Number::new(1.0));
    }
    let columns = (sizes.len() as f64).sqrt().ceil();
    let rows = (sizes.len() as f64 / columns).ceil();
    let cell = 1.0 / ISLAND_FILL;
    let left = 0.5 - (columns * cell) / 2.0;
    let top = 0.5 + (rows * cell) / 2.0;
    let largest = sizes.iter().copied().fold(1, usize::max) as f64;
    let placement = |(index, size): (usize, &usize)| {
        let column = (index % columns as usize) as f64;
        let row = (index / columns as usize) as f64;
        Placement {
            center_x: Number::new(left + (column + 0.5) * cell),
            // The first row is at the top, and up is more in this world.
            center_y: Number::new(top - (row + 0.5) * cell),
            scale: Number::new(
                ((*size).max(1) as f64 / largest)
                    .sqrt()
                    .max(MIN_ISLAND_SCALE),
            ),
        }
    };
    let placements = sizes.iter().enumerate().map(placement).collect();
    (placements, Number::new(columns.max(rows) * cell))
}

/// The regions of all islands so far at one granularity.
#[derive(Default)]
struct Regions {
    list: Vec<KnowledgeGraphCluster>,
    project_names: Vec<String>,
}

/// The division of one project's map at a granularity, or its first one.
fn own_clustering(
    projection: &KnowledgeGraphProjection,
    granularity: KnowledgeGraphGranularity,
) -> Option<&KnowledgeGraphClustering> {
    let clusterings = &projection.clusterings;
    let own = clusterings
        .iter()
        .find(|entry| entry.granularity == granularity);
    own.or_else(|| clusterings.first())
}

/// The region of a node in its own project's map.
fn own_region(
    projection: &KnowledgeGraphProjection,
    node: &KnowledgeGraphNode,
    granularity: KnowledgeGraphGranularity,
) -> Number {
    let at = |granularity| node.clusters.get(&granularity).copied();
    at(granularity)
        .or_else(|| at(own_clustering(projection, granularity)?.granularity))
        .unwrap_or(Number::ZERO)
}

#[must_use]
pub fn compose_islands(sources: &[IslandSource]) -> ComposedIslands {
    let sizes: Vec<_> = sources
        .iter()
        .map(|source| source.projection.nodes.len())
        .collect();
    let (placements, extent) = place_islands(&sizes);
    let mut nodes: Vec<KnowledgeGraphNode> = Vec::with_capacity(sizes.iter().sum());
    let mut edges: Vec<KnowledgeGraphEdge> = Vec::new();
    let mut node_neighbors = Vec::with_capacity(nodes.capacity());
    let mut node_project_ids = Vec::with_capacity(nodes.capacity());
    let mut islands = Vec::with_capacity(sources.len());
    let granularities: IndexSet<_> = sources
        .iter()
        .flat_map(|source| &source.projection.clusterings)
        .map(|entry| entry.granularity)
        .collect();
    let mut regions: IndexMap<KnowledgeGraphGranularity, Regions> = granularities
        .into_iter()
        .map(|granularity| (granularity, Regions::default()))
        .collect();

    for (source, placement) in sources.iter().zip(placements) {
        let projection = &*source.projection;
        let start = nodes.len();
        let moved = |index: Number| index + Number::from(start);
        nodes.extend(projection.nodes.iter().map(|node| {
            let region = |(granularity, regions): (&KnowledgeGraphGranularity, &Regions)| {
                let own = own_region(projection, node, *granularity);
                (*granularity, own + Number::from(regions.list.len()))
            };
            KnowledgeGraphNode {
                x: placement.x(node.x),
                y: placement.y(node.y),
                z: placement.z(node.z),
                clusters: regions.iter().map(region).collect(),
                ..node.clone()
            }
        }));
        node_project_ids.resize(nodes.len(), source.project_id.clone());
        edges.extend(projection.edges.iter().map(|edge| KnowledgeGraphEdge {
            source: moved(edge.source),
            target: moved(edge.target),
            similarity: edge.similarity,
        }));
        node_neighbors.extend(projection.node_neighbors.iter().map(|list| {
            let neighbor = |entry: &KnowledgeGraphProjectionNodeNeighborItem| {
                KnowledgeGraphProjectionNodeNeighborItem {
                    index: moved(entry.index),
                    similarity: entry.similarity,
                }
            };
            list.iter().map(neighbor).collect::<Vec<_>>()
        }));
        // A projection may bring fewer lists of neighbors than nodes.
        while node_neighbors.len() < nodes.len() {
            node_neighbors.push(Vec::new());
        }
        for (granularity, regions) in &mut regions {
            let Some(own) = own_clustering(projection, *granularity) else {
                continue;
            };
            let first = Number::from(regions.list.len());
            regions
                .list
                .extend(own.regions.iter().map(|region| KnowledgeGraphCluster {
                    id: region.id + first,
                    x: placement.x(region.x),
                    y: placement.y(region.y),
                    z: placement.z(region.z),
                    ..region.clone()
                }));
            regions
                .project_names
                .resize(regions.list.len(), source.name.clone());
        }
        islands.push(Island {
            project_id: source.project_id.clone(),
            name: source.name.clone(),
            start,
            end: nodes.len(),
        });
    }

    let signatures: Vec<_> = sources
        .iter()
        .map(|source| format!("{}={}", source.project_id, source.projection.signature))
        .collect();
    let first = sources.first().map(|source| &source.projection);
    let built_at = sources
        .iter()
        .map(|source| source.projection.built_at.as_str());
    let region_project_names = regions
        .iter_mut()
        .map(|(granularity, regions)| (*granularity, std::mem::take(&mut regions.project_names)))
        .collect::<RegionProjectNames>();
    ComposedIslands {
        projection: Shared::new(KnowledgeGraphProjection {
            nodes,
            clusterings: regions
                .into_iter()
                .map(|(granularity, regions)| KnowledgeGraphClustering {
                    granularity,
                    regions: regions.list,
                })
                .collect(),
            edges,
            node_neighbors,
            // Another one only when the map of a project is another one, so that the scene is not built again.
            signature: format!("islands:{}", signatures.join("|")),
            model_tag: first
                .map(|first| first.model_tag.clone())
                .unwrap_or_default(),
            dimensions: first.map_or(Number::ZERO, |first| first.dimensions),
            storage_bytes: sources
                .iter()
                .map(|source| source.projection.storage_bytes)
                .sum(),
            built_at: built_at.max().unwrap_or_default().to_owned(),
        }),
        islands: Shared::new(islands),
        node_project_ids: Shared::new(node_project_ids),
        region_project_names: Shared::new(region_project_names),
        extent,
    }
}
