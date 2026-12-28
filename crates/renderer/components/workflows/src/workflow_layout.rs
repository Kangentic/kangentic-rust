//! Where the cards of a workflow stand on the canvas, and how the lines run between them.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use indexmap::IndexMap;
use kangentic_shared_types::{Number, WorkflowViewLink};
use serde::{Deserialize, Serialize};

pub const CARD_WIDTH: f64 = 256.0;
pub const COLUMN_GAP: f64 = 96.0;
pub const ROW_GAP: f64 = 20.0;
/// The height a line takes that passes a column.
pub const LANE_GAP: f64 = 12.0;
/// How far a passing line stays from a card.
pub const LANE_CLEARANCE: f64 = 12.0;
/// The middle of a port, from the top of its card.
pub const PORT_OFFSET_Y: f64 = 49.0;

const SHORTEST_HANDLE: f64 = 24.0;
const SWEEPS: usize = 4;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutTask {
    pub key: String,
    pub height: f64,
    /// Where a person put the card. Both, or it is placed by itself.
    pub canvas_x: Option<f64>,
    pub canvas_y: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaidOutEdge {
    pub id: String,
    pub blocker_key: String,
    pub blocked_key: String,
    /// The bends between the two ports.
    pub waypoints: Vec<Point>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowLayout {
    pub positions: IndexMap<String, Point>,
    pub automatic_positions: IndexMap<String, Point>,
    pub edges: Vec<LaidOutEdge>,
    /// The column of each task.
    pub layers: IndexMap<String, usize>,
}

#[must_use]
pub fn edge_id(blocker_key: &str, blocked_key: &str) -> String {
    format!("{blocker_key}->{blocked_key}")
}

fn layer_of<'a>(
    key: &'a str,
    blockers_of: &HashMap<&'a str, Vec<&'a str>>,
    layers: &mut IndexMap<String, usize>,
    visiting: &mut HashSet<&'a str>,
) -> usize {
    if let Some(known) = layers.get(key) {
        return *known;
    }
    if !visiting.insert(key) {
        return 0;
    }
    let mut layer = 0;
    for blocker in blockers_of.get(key).into_iter().flatten() {
        layer = layer.max(layer_of(blocker, blockers_of, layers, visiting) + 1);
    }
    visiting.remove(key);
    layers.insert(key.to_owned(), layer);
    layer
}

/// The column of each task: one to the right of the furthest task it waits for. A task that waits for nothing
/// stands just before the first one that waits for it.
#[must_use]
pub fn compute_layers(keys: &[String], links: &[WorkflowViewLink]) -> IndexMap<String, usize> {
    let known: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let mut blockers_of: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut dependents_of: HashMap<&str, Vec<&str>> = HashMap::new();
    for link in links {
        let (blocker, blocked) = (link.blocker_key.as_str(), link.blocked_key.as_str());
        if known.contains(blocker) && known.contains(blocked) {
            blockers_of.entry(blocked).or_default().push(blocker);
            dependents_of.entry(blocker).or_default().push(blocked);
        }
    }
    let mut layers = IndexMap::new();
    let mut visiting = HashSet::new();
    for key in keys {
        layer_of(key, &blockers_of, &mut layers, &mut visiting);
    }
    for key in keys {
        if blockers_of.contains_key(key.as_str()) {
            continue;
        }
        let dependents = dependents_of.get(key.as_str()).into_iter().flatten();
        let first = dependents
            .map(|dependent| layers.get(*dependent).copied().unwrap_or(0))
            .min();
        if let Some(first) = first {
            layers.insert(key.clone(), first.saturating_sub(1));
        }
    }
    layers
}

fn reaches_indirectly<'a>(from: &'a str, to: &str, next: &HashMap<&'a str, Vec<&'a str>>) -> bool {
    let after = |key: &str| next.get(key).into_iter().flatten().copied();
    let mut stack: Vec<&str> = after(from).filter(|middle| *middle != to).collect();
    let mut seen = HashSet::new();
    while let Some(current) = stack.pop() {
        if current == to {
            return true;
        }
        if seen.insert(current) {
            stack.extend(after(current));
        }
    }
    false
}

/// The links without those that a longer way already says.
#[must_use]
pub fn transitive_reduction(keys: &[String], links: &[WorkflowViewLink]) -> Vec<WorkflowViewLink> {
    let known: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let is_valid = |link: &&WorkflowViewLink| {
        known.contains(link.blocker_key.as_str())
            && known.contains(link.blocked_key.as_str())
            && link.blocker_key != link.blocked_key
    };
    let valid: Vec<&WorkflowViewLink> = links.iter().filter(is_valid).collect();
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
    for link in &valid {
        next.entry(&link.blocker_key)
            .or_default()
            .push(&link.blocked_key);
    }
    let mut seen_pairs = HashSet::new();
    let drawn = valid.into_iter().filter(|link| {
        seen_pairs.insert((&link.blocker_key, &link.blocked_key))
            && !reaches_indirectly(&link.blocker_key, &link.blocked_key, &next)
    });
    drawn.cloned().collect()
}

/// A card in its column, or a line that passes the column.
struct LayerItem {
    id: String,
    is_line: bool,
    height: f64,
}

type Column = Vec<LayerItem>;
type Neighbours = HashMap<String, Vec<String>>;

fn gap_before(previous: Option<&LayerItem>, item: &LayerItem) -> f64 {
    match previous {
        None => 0.0,
        Some(previous) if previous.is_line && item.is_line => 0.0,
        Some(previous) if previous.is_line || item.is_line => LANE_CLEARANCE - LANE_GAP / 2.0,
        Some(_) => ROW_GAP,
    }
}

fn before(column: &[LayerItem], index: usize) -> Option<&LayerItem> {
    index.checked_sub(1).and_then(|before| column.get(before))
}

fn stack_height(column: &Column) -> f64 {
    let heights = column.iter().enumerate().map(|(index, item)| {
        gap_before(before(column, index), item) + if item.is_line { LANE_GAP } else { item.height }
    });
    heights.sum()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a column holds a few hundred items"
)]
const fn as_number(index: usize) -> f64 {
    index as f64
}

fn reindex(column: &Column, index_in: &mut HashMap<String, usize>) {
    for (index, item) in column.iter().enumerate() {
        index_in.insert(item.id.clone(), index);
    }
}

/// Puts each item at the average place of what it is linked with in the column beside it.
fn sort_by(column: &mut Column, neighbours: &Neighbours, index_in: &mut HashMap<String, usize>) {
    let index_of = |id: &str| as_number(index_in.get(id).copied().unwrap_or(0));
    let mut weighed: Vec<(f64, LayerItem)> = std::mem::take(column)
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let around = neighbours.get(&item.id).map_or(&[][..], Vec::as_slice);
            let weight = if around.is_empty() {
                as_number(index)
            } else {
                around.iter().map(|id| index_of(id)).sum::<f64>() / as_number(around.len())
            };
            (weight, item)
        })
        .collect();
    // Two with the same weight stay in their order, because the sort is stable.
    weighed.sort_by(|(left, _), (right, _)| left.partial_cmp(right).unwrap_or(Ordering::Equal));
    column.extend(weighed.into_iter().map(|(_, item)| item));
    reindex(column, index_in);
}

/// The way of one drawn link through the columns between its two cards.
struct Way {
    id: String,
    link: WorkflowViewLink,
    /// The items it passes, each with its column.
    lines: Vec<(usize, String)>,
}

fn column_x(layer: usize) -> f64 {
    as_number(layer) * (CARD_WIDTH + COLUMN_GAP)
}

/// Places every card, and bends the lines that pass a column around its cards.
#[must_use]
pub fn layout_workflow(tasks: &[LayoutTask], links: &[WorkflowViewLink]) -> WorkflowLayout {
    let keys: Vec<String> = tasks.iter().map(|task| task.key.clone()).collect();
    let layers = compute_layers(&keys, links);
    let layer_at = |key: &str| layers.get(key).copied().unwrap_or(0);
    let column_count = keys.iter().map(|key| layer_at(key) + 1).max().unwrap_or(0);
    let mut columns: Vec<Column> = (0..column_count).map(|_| Vec::new()).collect();
    for task in tasks {
        if let Some(column) = columns.get_mut(layer_at(&task.key)) {
            column.push(LayerItem {
                id: task.key.clone(),
                is_line: false,
                height: task.height,
            });
        }
    }

    let mut ways = Vec::new();
    for link in transitive_reduction(&keys, links) {
        let id = edge_id(&link.blocker_key, &link.blocked_key);
        let passed = layer_at(&link.blocker_key) + 1..layer_at(&link.blocked_key);
        let lines: Vec<(usize, String)> = passed
            .map(|layer| (layer, format!("dummy:{id}:{layer}")))
            .collect();
        for (layer, line) in &lines {
            if let Some(column) = columns.get_mut(*layer) {
                column.push(LayerItem {
                    id: line.clone(),
                    is_line: true,
                    height: 0.0,
                });
            }
        }
        ways.push(Way { id, link, lines });
    }

    let mut upper = Neighbours::new();
    let mut lower = Neighbours::new();
    for way in &ways {
        let mut left = &way.link.blocker_key;
        let passed = way.lines.iter().map(|(_, line)| line);
        for right in passed.chain([&way.link.blocked_key]) {
            lower.entry(left.clone()).or_default().push(right.clone());
            upper.entry(right.clone()).or_default().push(left.clone());
            left = right;
        }
    }
    let mut index_in = HashMap::new();
    for column in &columns {
        reindex(column, &mut index_in);
    }
    for _ in 0..SWEEPS {
        for column in columns.iter_mut().skip(1) {
            sort_by(column, &upper, &mut index_in);
        }
        for column in columns.iter_mut().rev().skip(1) {
            sort_by(column, &lower, &mut index_in);
        }
    }

    let tallest = columns.iter().map(stack_height).fold(0.0, f64::max);
    let mut automatic_positions = IndexMap::new();
    let mut lane_y: HashMap<&str, f64> = HashMap::new();
    for (layer, column) in columns.iter().enumerate() {
        let x = column_x(layer);
        let mut y = (tallest - stack_height(column)) / 2.0;
        for (index, item) in column.iter().enumerate() {
            y += gap_before(before(column, index), item);
            if item.is_line {
                lane_y.insert(&item.id, y + LANE_GAP / 2.0);
                y += LANE_GAP;
            } else {
                automatic_positions.insert(item.id.clone(), Point { x, y });
                y += item.height;
            }
        }
    }

    let mut placed_by_hand = HashSet::new();
    let mut positions = IndexMap::new();
    for task in tasks {
        let place = if let (Some(x), Some(y)) = (task.canvas_x, task.canvas_y) {
            placed_by_hand.insert(task.key.as_str());
            Point { x, y }
        } else {
            automatic_positions
                .get(&task.key)
                .copied()
                .unwrap_or_default()
        };
        positions.insert(task.key.clone(), place);
    }
    let edges = ways.iter().map(|way| {
        let is_straight = placed_by_hand.contains(way.link.blocker_key.as_str())
            || placed_by_hand.contains(way.link.blocked_key.as_str());
        let bends = way
            .lines
            .iter()
            .filter(|_| !is_straight)
            .flat_map(|(layer, line)| {
                let x = column_x(*layer);
                let y = lane_y.get(line.as_str()).copied().unwrap_or(0.0);
                [
                    Point { x, y },
                    Point {
                        x: x + CARD_WIDTH,
                        y,
                    },
                ]
            });
        LaidOutEdge {
            id: way.id.clone(),
            blocker_key: way.link.blocker_key.clone(),
            blocked_key: way.link.blocked_key.clone(),
            waypoints: bends.collect(),
        }
    });
    let edges = edges.collect();
    WorkflowLayout {
        positions,
        automatic_positions,
        edges,
        layers,
    }
}

/// `Math.sign`, which is 0 for 0.
fn sign(value: f64) -> f64 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// A line through the points, level at each of them. It ends `end_inset` early, which is the room for the arrowhead.
#[must_use]
pub fn smooth_path(points: &[Point], end_inset: f64) -> String {
    let text = Number::new;
    let Some(first) = points.first() else {
        return String::new();
    };
    let mut path = format!("M {},{}", text(first.x), text(first.y));
    for (index, pair) in points.windows(2).enumerate() {
        let &[from, mut to] = pair else {
            continue;
        };
        #[expect(
            clippy::float_cmp,
            reason = "the original compares them so, and a level hop has the same number"
        )]
        let is_level = from.y == to.y;
        if index + 2 == points.len() && end_inset > 0.0 {
            let arrival = if is_level { sign(to.x - from.x) } else { 1.0 };
            to.x -= arrival * end_inset;
        }
        // Writing to a text never fails.
        let _ = if is_level {
            write!(path, " L {},{}", text(to.x), text(to.y))
        } else {
            let handle = SHORTEST_HANDLE.max((to.x - from.x).abs() / 2.0);
            write!(
                path,
                " C {},{} {},{} {},{}",
                text(from.x + handle),
                text(from.y),
                text(to.x - handle),
                text(to.y),
                text(to.x),
                text(to.y),
            )
        };
    }
    path
}
