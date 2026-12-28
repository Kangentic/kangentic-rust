//! Which conversations are close to each other (`neighbor-edges.ts`).

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Range;

use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};

/// A row that is close to another one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Neighbor {
    pub row: usize,
    pub similarity: f64,
}

/// What is closest to one row, the closest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeighborList {
    pub row: usize,
    pub neighbors: Vec<Neighbor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimilarityEdge {
    pub source: usize,
    pub target: usize,
    pub similarity: f64,
}

/// The `neighbor_count` closest rows of each row in `rows`. `matrix` holds one vector of length 1 after another.
#[must_use]
pub fn compute_cosine_neighbors(
    matrix: &[f32],
    row_count: usize,
    dimensions: usize,
    neighbor_count: usize,
    rows: Range<usize>,
) -> Vec<NeighborList> {
    if row_count == 0 || neighbor_count == 0 {
        return Vec::new();
    }
    let limit = neighbor_count.min(row_count - 1);
    let vector = |row: usize| &matrix[row * dimensions..(row + 1) * dimensions];
    (rows.start..rows.end.min(row_count))
        .map(|row| {
            let mut best: Vec<Neighbor> = Vec::with_capacity(limit + 1);
            for other in (0..row_count).filter(|other| *other != row) {
                let similarity = vector(row)
                    .iter()
                    .zip(vector(other))
                    .fold(0.0, |sum, (left, right)| {
                        sum + f64::from(*left) * f64::from(*right)
                    });
                if best.len() == limit
                    && best
                        .last()
                        .is_some_and(|worst| similarity <= worst.similarity)
                {
                    continue;
                }
                // Behind those that are as close, which came first.
                let slot = best.partition_point(|neighbor| neighbor.similarity >= similarity);
                best.insert(
                    slot,
                    Neighbor {
                        row: other,
                        similarity,
                    },
                );
                best.truncate(limit);
            }
            NeighborList {
                row,
                neighbors: best,
            }
        })
        .collect()
}

fn undirected_edges(lists: &[NeighborList]) -> Vec<SimilarityEdge> {
    let mut seen = HashSet::new();
    let mut edges = Vec::new();
    for list in lists {
        for neighbor in &list.neighbors {
            let source = list.row.min(neighbor.row);
            let target = list.row.max(neighbor.row);
            if seen.insert((source, target)) {
                edges.push(SimilarityEdge {
                    source,
                    target,
                    similarity: neighbor.similarity,
                });
            }
        }
    }
    edges
}

/// The strongest share of the pairs. From 1 up it is all of them, in the order of the lists.
#[must_use]
pub fn similarity_edges_by_quantile(
    lists: &[NeighborList],
    keep_fraction: f64,
) -> Vec<SimilarityEdge> {
    if keep_fraction <= 0.0 {
        return Vec::new();
    }
    let mut edges = undirected_edges(lists);
    if keep_fraction >= 1.0 || edges.is_empty() {
        return edges;
    }
    edges.sort_by(|left, right| strongest_first(left.similarity, right.similarity));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a share of a count is a count"
    )]
    let keep = js::round(edges.len() as f64 * keep_fraction).max(1.0) as usize;
    edges.truncate(keep);
    edges
}

/// For a sort with the highest number first. Equal ones stay in their order.
pub(super) fn strongest_first(left: f64, right: f64) -> Ordering {
    right.partial_cmp(&left).unwrap_or(Ordering::Equal)
}
