//! Where the names on the map go in a frame: the projects' first, then the regions', then the titles.
//!
//! The nearest to the camera wins, and what would cover a name that is there already does not show. So names never lie
//! on each other, and flying changes which ones show.

use std::collections::HashSet;

use kangentic_graph_view::camera::Camera;
use kangentic_graph_view::math::Vector3;
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphCluster, KnowledgeGraphNode, Number};

use super::styles::{Labelled, region_key};
use crate::knowledge_graph_canvas::compose_islands::Island;
use crate::knowledge_graph_canvas::knowledge_graph_scene::{ViewportInsets, WORLD_SIZE};

/// As many titles as show at once.
pub const NODE_LABEL_POOL: usize = 48;
const NODE_LABEL_MAX_CHARS: usize = 34;
// Widths are estimated from the text. To measure each name in each frame would lay the page out each time.
const NODE_LABEL_CHAR_WIDTH: f64 = 6.15;
const REGION_LABEL_CHAR_WIDTH: f64 = 6.7;
const REGION_LABEL_PADDING: f64 = 22.0;
const REGION_LABEL_HEIGHT: f64 = 30.0;
/// The middle of a region is where most of its nodes are, so its name stands above it.
const REGION_LABEL_LIFT: f64 = 30.0;
/// Above an island's highest node, in the world's units.
const ISLAND_LABEL_LIFT: f64 = 4.0;
const ISLAND_LABEL_CHAR_WIDTH: f64 = 7.2;
const ISLAND_LABEL_PADDING: f64 = 22.0;
const ISLAND_LABEL_HEIGHT: f64 = 26.0;
const NODE_LABEL_PADDING: f64 = 14.0;
const NODE_LABEL_HEIGHT: f64 = 19.0;
/// Between two names.
const NODE_LABEL_GAP: f64 = 5.0;
/// Below its node.
const NODE_LABEL_OFFSET_Y: f64 = 13.0;
/// Farther away a node is a speck.
const NODE_LABEL_MAX_DISTANCE: f64 = WORLD_SIZE * 2.3;

/// The panels, and room for a name at the edge of the map. The view is fitted to the nodes, and names reach over them.
#[must_use]
pub fn with_label_room(
    base: ViewportInsets,
    show_titles: bool,
    show_labels: bool,
) -> ViewportInsets {
    #[expect(clippy::cast_precision_loss, reason = "a count of letters")]
    let half_title = if show_titles {
        (NODE_LABEL_MAX_CHARS as f64 * NODE_LABEL_CHAR_WIDTH + NODE_LABEL_PADDING) / 2.0
    } else {
        0.0
    };
    let above = if show_labels {
        REGION_LABEL_LIFT + REGION_LABEL_HEIGHT
    } else {
        0.0
    };
    let below = if show_titles {
        NODE_LABEL_OFFSET_Y + NODE_LABEL_HEIGHT
    } else {
        0.0
    };
    ViewportInsets {
        left: base.left + half_title,
        right: base.right + half_title,
        top: base.top + above,
        bottom: base.bottom + below,
    }
}

/// Where each island's name stands: over its middle, above its highest node.
#[must_use]
pub fn island_anchors(islands: &[Island], positions: &[Vector3]) -> Vec<Vector3> {
    let anchor = |island: &Island| {
        let end = island.end.min(positions.len());
        let nodes = positions.get(island.start..end).unwrap_or_default();
        if nodes.is_empty() {
            return Vector3::ZERO;
        }
        #[expect(clippy::cast_precision_loss, reason = "a count of nodes")]
        let count = nodes.len() as f64;
        let sum = |of: fn(&Vector3) -> f64| nodes.iter().map(of).sum::<f64>();
        let highest = nodes
            .iter()
            .map(|node| node.y)
            .fold(f64::NEG_INFINITY, f64::max);
        Vector3::new(
            sum(|node| node.x) / count,
            highest + ISLAND_LABEL_LIFT,
            sum(|node| node.z) / count,
        )
    };
    islands.iter().map(anchor).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Bounds {
    fn around(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            left: x - width / 2.0 - NODE_LABEL_GAP,
            right: x + width / 2.0 + NODE_LABEL_GAP,
            top: y - height / 2.0 - NODE_LABEL_GAP,
            bottom: y + height / 2.0 + NODE_LABEL_GAP,
        }
    }

    fn touches(&self, other: &Self) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }

    fn has(&self, x: f64, y: f64) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    fn without_gap(&self) -> Self {
        Self {
            left: self.left + NODE_LABEL_GAP,
            right: self.right - NODE_LABEL_GAP,
            top: self.top + NODE_LABEL_GAP,
            bottom: self.bottom - NODE_LABEL_GAP,
        }
    }
}

/// A name's place on the canvas, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedTitle {
    pub text: String,
    pub at: Placed,
}

/// What a frame shows. `None` is hidden.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Placement {
    /// One for each island.
    pub islands: Vec<Option<Placed>>,
    /// One for each region.
    pub regions: Vec<Option<Placed>>,
    /// At most [`NODE_LABEL_POOL`].
    pub titles: Vec<PlacedTitle>,
    /// The regions' names and, with ids below zero, the islands'.
    region_boxes: Vec<(Number, Bounds)>,
    title_boxes: Vec<(usize, Bounds)>,
}

impl Placement {
    /// The region whose name is at this place. The names take no pointer themselves, or no drag could start on one.
    ///
    /// The name of an island answers with a number that no region has, as in the original. So nothing under it is
    /// pointed at.
    #[must_use]
    pub fn region_at(&self, x: f64, y: f64) -> Option<Number> {
        let hit = self
            .region_boxes
            .iter()
            .find(|(_, bounds)| bounds.has(x, y));
        hit.map(|(id, _)| *id)
    }

    /// The node whose title is at this place.
    #[must_use]
    pub fn title_at(&self, x: f64, y: f64) -> Option<usize> {
        let hit = self.title_boxes.iter().find(|(_, bounds)| bounds.has(x, y));
        hit.map(|(index, _)| *index)
    }
}

/// What there is to name.
pub struct Names<'map> {
    pub islands: &'map [Island],
    pub island_anchors: &'map [Vector3],
    pub regions: &'map [KnowledgeGraphCluster],
    pub nodes: &'map [KnowledgeGraphNode],
    pub positions: &'map [Vector3],
    pub labelled: &'map Labelled,
    pub show_labels: bool,
    pub show_titles: bool,
}

struct Eye {
    camera: Camera,
    forward: Vector3,
    width: f64,
    height: f64,
}

struct Seen {
    depth: f64,
    x: f64,
    y: f64,
}

impl Eye {
    /// `None` for what is behind the camera, which would show on the other side of the picture.
    fn see(&self, place: Vector3) -> Option<Seen> {
        let to_place = place - self.camera.position;
        if to_place.dot(self.forward) <= 0.0 {
            return None;
        }
        let projected = self.camera.project(place);
        Some(Seen {
            depth: to_place.length(),
            x: (projected.x * 0.5 + 0.5) * self.width,
            y: (-projected.y * 0.5 + 0.5) * self.height,
        })
    }
}

#[expect(clippy::cast_precision_loss, reason = "a count of letters")]
fn text_width(text: &str, char_width: f64, padding: f64) -> f64 {
    js::length(text) as f64 * char_width + padding
}

impl Names<'_> {
    /// Places all of them for a camera and a canvas of this size.
    #[must_use]
    pub fn place(&self, camera: &Camera, width: f64, height: f64) -> Placement {
        let mut camera = camera.clone();
        let eye = Eye {
            forward: camera.direction(),
            camera,
            width,
            height,
        };
        let mut placement = Placement::default();
        self.place_islands(&eye, &mut placement);
        self.place_regions(&eye, &mut placement);
        if self.show_titles {
            self.place_titles(&eye, &mut placement);
        }
        placement
    }

    /// They always show. The regions' names go around them.
    fn place_islands(&self, eye: &Eye, placement: &mut Placement) {
        for (slot, (island, anchor)) in self.islands.iter().zip(self.island_anchors).enumerate() {
            let seen = eye.see(*anchor);
            if let Some(Seen { x, y, .. }) = seen {
                let half_width =
                    text_width(&island.name, ISLAND_LABEL_CHAR_WIDTH, ISLAND_LABEL_PADDING) / 2.0;
                let bounds = Bounds {
                    left: x - half_width - NODE_LABEL_GAP,
                    right: x + half_width + NODE_LABEL_GAP,
                    top: y - ISLAND_LABEL_HEIGHT - NODE_LABEL_GAP,
                    bottom: y + NODE_LABEL_GAP,
                };
                placement
                    .region_boxes
                    .push((-Number::from(slot + 1), bounds));
            }
            placement
                .islands
                .push(seen.map(|Seen { x, y, .. }| Placed { x, y, opacity: 1.0 }));
        }
    }

    fn place_regions(&self, eye: &Eye, placement: &mut Placement) {
        placement.regions = vec![None; self.regions.len()];
        if !self.show_labels {
            return;
        }
        let mut candidates: Vec<(usize, Seen)> = self
            .regions
            .iter()
            .enumerate()
            .filter_map(|(at, region)| {
                let middle = self.labelled.regions.get(&region_key(region.id))?;
                let seen = eye.see(*middle)?;
                Some((
                    at,
                    Seen {
                        y: seen.y - REGION_LABEL_LIFT,
                        ..seen
                    },
                ))
            })
            .collect();
        candidates.sort_by(|(_, first), (_, second)| first.depth.total_cmp(&second.depth));
        for (at, Seen { depth, x, y }) in candidates {
            let region = &self.regions[at];
            let width = text_width(&region.label, REGION_LABEL_CHAR_WIDTH, REGION_LABEL_PADDING);
            let bounds = Bounds::around(x, y, width, REGION_LABEL_HEIGHT);
            let mut placed = placement.region_boxes.iter();
            if placed.any(|(_, placed)| bounds.touches(placed)) {
                continue;
            }
            placement.regions[at] = Some(Placed {
                x,
                y,
                // It fades less than a title. Without the regions' names one is lost on the map.
                opacity: (1.6 - depth / (WORLD_SIZE * 1.6)).clamp(0.5, 1.0),
            });
            placement.region_boxes.push((region.id, bounds));
        }
    }

    fn place_titles(&self, eye: &Eye, placement: &mut Placement) {
        let has_filter = !self.labelled.nodes.is_empty() || self.labelled.has_highlight;
        let mut candidates: Vec<(&str, usize, Seen)> = Vec::new();
        for (index, (position, node)) in self.positions.iter().zip(self.nodes).enumerate() {
            if has_filter && !self.labelled.nodes.contains(&index) {
                continue;
            }
            let Some(title) = node.title.as_deref().filter(|title| !title.is_empty()) else {
                continue;
            };
            let Some(mut seen) = eye.see(*position) else {
                continue;
            };
            seen.y += NODE_LABEL_OFFSET_Y;
            let is_inside =
                seen.x >= 0.0 && seen.x <= eye.width && seen.y >= 0.0 && seen.y <= eye.height;
            if seen.depth <= NODE_LABEL_MAX_DISTANCE && is_inside {
                candidates.push((title, index, seen));
            }
        }
        candidates.sort_by(|(_, _, first), (_, _, second)| first.depth.total_cmp(&second.depth));

        let mut shown: HashSet<String> = HashSet::new();
        for (title, index, Seen { depth, x, y }) in candidates {
            if placement.titles.len() >= NODE_LABEL_POOL {
                break;
            }
            let text = if js::length(title) > NODE_LABEL_MAX_CHARS {
                let kept = js::first_units(title, NODE_LABEL_MAX_CHARS - 1);
                // The original keeps the first half of an emoji that the cut goes through, and the page shows that as
                // this character.
                let half = if js::length(kept) < NODE_LABEL_MAX_CHARS - 1 {
                    "\u{fffd}"
                } else {
                    ""
                };
                format!("{kept}{half}\u{2026}")
            } else {
                title.to_owned()
            };
            // Several conversations can be of one task, and they have its name. The nearest one shows it.
            if shown.contains(&text) {
                continue;
            }
            let width = text_width(&text, NODE_LABEL_CHAR_WIDTH, NODE_LABEL_PADDING);
            let bounds = Bounds::around(x, y, width, NODE_LABEL_HEIGHT);
            let is_taken = placement
                .region_boxes
                .iter()
                .map(|(_, placed)| placed)
                .chain(placement.title_boxes.iter().map(|(_, placed)| placed))
                .any(|placed| bounds.touches(placed));
            if is_taken {
                continue;
            }
            // The pointer has to be on the title itself, and not in the gap around it.
            placement.title_boxes.push((index, bounds.without_gap()));
            shown.insert(text.clone());
            placement.titles.push(PlacedTitle {
                text,
                at: Placed {
                    x,
                    y,
                    opacity: (1.3 - depth / NODE_LABEL_MAX_DISTANCE).clamp(0.28, 0.82),
                },
            });
        }
    }
}
