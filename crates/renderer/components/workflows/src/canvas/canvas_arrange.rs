//! What Auto layout moves, so that the cards can slide and their lines hide meanwhile.

use std::collections::{HashMap, HashSet};

use crate::canvas::workflow_layout::{LaidOutEdge, Point};

/// Where everything stood when Auto layout was pressed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArrangeStart {
    places: HashMap<String, Point>,
    edge_shapes: HashMap<String, Vec<Point>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArrangeChange {
    pub moved_keys: HashSet<String>,
    pub hidden_edge_ids: HashSet<String>,
}

#[must_use]
pub fn arrange_start<'a>(
    places: impl IntoIterator<Item = (&'a str, Point)>,
    edges: &[LaidOutEdge],
) -> ArrangeStart {
    let places = places
        .into_iter()
        .map(|(key, place)| (key.to_owned(), place));
    let edge_shapes = edges
        .iter()
        .map(|edge| (edge.id.clone(), edge.waypoints.clone()));
    ArrangeStart {
        places: places.collect(),
        edge_shapes: edge_shapes.collect(),
    }
}

/// `None` while no card has moved.
#[must_use]
pub fn arrange_change<'a>(
    start: &ArrangeStart,
    places: impl IntoIterator<Item = (&'a str, Point)>,
    edges: &[LaidOutEdge],
) -> Option<ArrangeChange> {
    let has_moved =
        |(key, place): &(&str, Point)| start.places.get(*key).is_some_and(|before| before != place);
    let moved = places.into_iter().filter(has_moved);
    let moved_keys: HashSet<String> = moved.map(|(key, _)| key.to_owned()).collect();
    if moved_keys.is_empty() {
        return None;
    }
    let hides = |edge: &&LaidOutEdge| {
        moved_keys.contains(&edge.blocker_key)
            || moved_keys.contains(&edge.blocked_key)
            || start.edge_shapes.get(&edge.id) != Some(&edge.waypoints)
    };
    let hidden_edge_ids = edges
        .iter()
        .filter(hides)
        .map(|edge| edge.id.clone())
        .collect();
    Some(ArrangeChange {
        moved_keys,
        hidden_edge_ids,
    })
}
