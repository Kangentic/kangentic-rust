//! How each node looks, and which of them give a label.

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use kangentic_graph_view::color::Linear;
use kangentic_graph_view::math::Vector3;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    KnowledgeGraphEdge, KnowledgeGraphGranularity, KnowledgeGraphNode, KnowledgeGraphNodeOutcome,
    Number,
};

use crate::knowledge_graph_canvas::active_clustering::region_at;
use crate::knowledge_graph_canvas::color_mode_availability::KnowledgeGraphColorMode;
use crate::knowledge_graph_canvas::knowledge_graph_scene::{
    SceneNodeStyle, WORLD_SIZE, cluster_hue,
};

/// The dimmest that a lit node gets.
const WEAKEST_LIT_ALPHA: f64 = 0.3;
const RINGED_SCALE: f64 = 1.35;
/// A lit node below this strength is a dot with no title, and says nothing about its region.
const LABEL_MIN_STRENGTH: f64 = 0.5;
/// What a search, a filter or a question leaves out is not drawn at all. Dimmed, all its links still cover the map.
const HIDDEN_ALPHA: f64 = 0.0;
/// A conversation with no links, beside one that has some.
const ISOLATED_ALPHA: f64 = 0.55;
const MIN_NODE_SCALE: f64 = 0.9;
/// How much larger the node with the most links is than one with none.
const DEGREE_SCALE_RANGE: f64 = 1.5;
const SELECTED_SCALE: f64 = 2.2;
const HOVERED_SCALE: f64 = 1.7;
/// With one node left, a region's name would stand on a node that has a title already.
const MIN_REGION_LABEL_NODES: usize = 2;

/// How many nodes are on the map. The others are not drawn at all.
#[must_use]
pub fn drawn_count(styles: &[SceneNodeStyle]) -> usize {
    styles.iter().filter(|style| style.alpha > 0.0).count()
}

/// What the pointer was on and what was selected when the nodes got their last look.
#[derive(Debug, Default)]
pub struct LastPointed(Cell<(Option<usize>, Option<usize>)>);

impl LastPointed {
    /// Whether the next look comes slowly. What the pointer does shows at once. What a filter, a question or a color
    /// changes comes slowly.
    pub fn eases(&self, hovered: Option<usize>, selected: Option<usize>) -> bool {
        self.0.replace((hovered, selected)) == (hovered, selected)
    }
}

/// Where each node stands among the others. Ranks and no values: a few very large ones would take most of the scale
/// and leave all others the same.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranks {
    /// 0 for the newest.
    recency: Vec<f32>,
    length: Vec<f32>,
    cost: Vec<f32>,
    duration: Vec<f32>,
    /// How many of the drawn links each node has.
    degrees: Vec<u32>,
    max_degree: u32,
}

/// The place of each entry in this order, from 0 to 1, and `alone` when there is only one.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a share of a count, which the original keeps in 32 bits too"
)]
fn ranks<Value>(
    values: &[Value],
    alone: f32,
    compare: impl Fn(&Value, &Value) -> Ordering,
) -> Vec<f32> {
    let mut ordered: Vec<usize> = (0..values.len()).collect();
    ordered.sort_by(|&first, &second| compare(&values[first], &values[second]));
    let mut ranks = vec![0.0; values.len()];
    for (position, &index) in ordered.iter().enumerate() {
        ranks[index] = if ordered.len() <= 1 {
            alone
        } else {
            (position as f64 / (ordered.len() - 1) as f64) as f32
        };
    }
    ranks
}

fn numbers(first: Number, second: Number) -> Ordering {
    first.partial_cmp(&second).unwrap_or(Ordering::Equal)
}

/// A node with no such number is not hidden and comes last.
fn metric(first: &Option<Number>, second: &Option<Number>) -> Ordering {
    match (first, second) {
        (Some(first), Some(second)) => numbers(*first, *second),
        (first, second) => first.is_none().cmp(&second.is_none()),
    }
}

impl Ranks {
    #[must_use]
    pub fn of(nodes: &[KnowledgeGraphNode], edges: &[KnowledgeGraphEdge]) -> Self {
        let mut degrees = vec![0_u32; nodes.len()];
        for end in edges.iter().flat_map(|edge| [edge.source, edge.target]) {
            let end = end.as_i64().and_then(|end| usize::try_from(end).ok());
            if let Some(degree) = end.and_then(|end| degrees.get_mut(end)) {
                *degree += 1;
            }
        }
        let every = |of: fn(&KnowledgeGraphNode) -> Option<Number>| {
            nodes.iter().map(of).collect::<Vec<_>>()
        };
        let last_active = every(|node| Some(node.last_activity_ms.unwrap_or(Number::ZERO)));
        Self {
            recency: ranks(&last_active, 0.0, |first, second| metric(second, first)),
            length: ranks(&every(|node| Some(node.chunk_count)), 1.0, metric),
            cost: ranks(&every(|node| node.cost_usd), 1.0, metric),
            duration: ranks(&every(|node| node.duration_ms), 1.0, metric),
            max_degree: degrees.iter().copied().fold(1, u32::max),
            degrees,
        }
    }
}

/// What decides how the nodes look.
pub struct Look<'map> {
    pub nodes: &'map [KnowledgeGraphNode],
    pub ranks: &'map Ranks,
    /// Whose regions tint the nodes.
    pub granularity: KnowledgeGraphGranularity,
    pub color_mode: KnowledgeGraphColorMode,
    /// The accent of the theme, for the selected node.
    pub accent: &'map str,
    /// What a filter, a search or a question left.
    pub highlighted: Option<&'map IndexSet<usize>>,
    /// How closely a lit node relates to the question, from 0 to 1. One that is not in it is drawn in full.
    pub strengths: Option<&'map HashMap<usize, f64>>,
    /// What the agent's own searches found.
    pub ringed: Option<&'map HashSet<usize>>,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
}

impl Look<'_> {
    /// An empty highlight is none.
    fn lit(&self) -> Option<&IndexSet<usize>> {
        self.highlighted
            .filter(|highlighted| !highlighted.is_empty())
    }

    fn strength_of(&self, index: usize) -> Option<f64> {
        self.strengths?.get(&index).copied()
    }

    /// The color as CSS. A lit node keeps the one of its mode, so an answer's tasks show which topics they are from.
    fn color_of(&self, index: usize, node: &KnowledgeGraphNode) -> String {
        if self.selected == Some(index) {
            return self.accent.to_owned();
        }
        let rank_of = |ranks: &[f32]| ranks.get(index).copied().map_or(0.0, f64::from);
        let rank = match self.color_mode {
            KnowledgeGraphColorMode::Cluster => {
                let hue = cluster_hue(region_at(node, self.granularity));
                return format!("hsl({} 62% 62%)", Number::new(hue));
            }
            KnowledgeGraphColorMode::Recency => {
                // Warm and bright is recent.
                let rank = rank_of(&self.ranks.recency);
                return format!(
                    "hsl({} {}% {}%)",
                    Number::new(28.0 + rank * 180.0),
                    js::round(70.0 - rank * 45.0),
                    js::round(68.0 - rank * 30.0)
                );
            }
            KnowledgeGraphColorMode::Outcome => {
                return match node.outcome {
                    Some(KnowledgeGraphNodeOutcome::Done) => "hsl(150 58% 55%)",
                    Some(KnowledgeGraphNodeOutcome::Active) => "hsl(38 75% 58%)",
                    None => "hsl(0 0% 55%)",
                }
                .to_owned();
            }
            KnowledgeGraphColorMode::Cost => rank_of(&self.ranks.cost),
            KnowledgeGraphColorMode::Duration => rank_of(&self.ranks.duration),
            KnowledgeGraphColorMode::Size => rank_of(&self.ranks.length),
        };
        // From indigo to a warm yellow, and brighter all the way, for whoever cannot tell two hues apart.
        format!(
            "hsl({} {}% {}%)",
            js::round(265.0 - rank * 215.0),
            js::round(55.0 + rank * 25.0),
            js::round(38.0 + rank * 30.0)
        )
    }

    /// The style of every node. `linear` reads a CSS color.
    #[must_use]
    pub fn styles(&self, linear: impl Fn(&str) -> Linear) -> Vec<SceneNodeStyle> {
        let lit = self.lit();
        let style = |(index, node): (usize, &KnowledgeGraphNode)| {
            let is_selected = self.selected == Some(index);
            let is_hovered = self.hovered == Some(index);
            let is_lit = lit.is_some_and(|lit| lit.contains(&index));
            let degree = self.ranks.degrees.get(index).copied().unwrap_or_default();

            // The size says how connected it is. Its length has a color mode, and only nudges it here.
            let connectedness = (1.0 + f64::from(degree)).log10()
                / (1.0 + f64::from(self.ranks.max_degree)).log10();
            let length_nudge = (1.0 + node.chunk_count.get()).log10() / 12.0;
            let mut scale = MIN_NODE_SCALE + connectedness * DEGREE_SCALE_RANGE + length_nudge;
            if is_selected {
                scale *= SELECTED_SCALE;
            } else if is_hovered {
                scale *= HOVERED_SCALE;
            }

            let strength = self.strength_of(index).filter(|_| is_lit);
            let alpha = match strength {
                _ if lit.is_some() && !is_lit && !is_selected => HIDDEN_ALPHA,
                Some(strength) if !is_selected && !is_hovered => {
                    WEAKEST_LIT_ALPHA + (1.0 - WEAKEST_LIT_ALPHA) * strength.clamp(0.0, 1.0)
                }
                _ if degree == 0 && !is_lit && !is_selected && !is_hovered => ISOLATED_ALPHA,
                _ => 1.0,
            };
            let is_ringed = is_lit && self.ringed.is_some_and(|ringed| ringed.contains(&index));
            SceneNodeStyle {
                color: linear(&self.color_of(index, node)),
                scale: if is_ringed {
                    scale * RINGED_SCALE
                } else {
                    scale
                },
                alpha,
                ring: if is_ringed { 1.0 } else { 0.0 },
            }
        };
        self.nodes.iter().enumerate().map(style).collect()
    }

    /// What gets a label, from the same alphas that the scene gets.
    #[must_use]
    pub fn labelled(&self, styles: &[SceneNodeStyle]) -> Labelled {
        let lit = self.lit();
        let is_selected = |index: usize| self.selected == Some(index);
        let drawn: Vec<usize> = styles
            .iter()
            .enumerate()
            .filter(|(_, style)| style.alpha > 0.0)
            .map(|(index, _)| index)
            .filter(|&index| lit.is_none_or(|lit| lit.contains(&index)) || is_selected(index))
            .collect();
        // What only weakly relates is a dot. When there is nothing stronger, all of them count again.
        let prominent: Vec<usize> = drawn
            .iter()
            .copied()
            .filter(|&index| {
                is_selected(index) || self.strength_of(index).unwrap_or(1.0) >= LABEL_MIN_STRENGTH
            })
            .collect();
        let labelled = if prominent.is_empty() {
            drawn
        } else {
            prominent
        };

        let mut sums: IndexMap<RegionKey, (Vector3, usize)> = IndexMap::new();
        for node in labelled.iter().filter_map(|&index| self.nodes.get(index)) {
            let place = Vector3::new(node.x.get(), node.y.get(), node.z.get());
            let sum = sums
                .entry(region_key(region_at(node, self.granularity)))
                .or_insert((Vector3::ZERO, 0));
            sum.0 = sum.0 + place;
            sum.1 += 1;
        }
        let regions = sums
            .into_iter()
            .filter(|(_, (_, count))| *count >= MIN_REGION_LABEL_NODES)
            .map(|(region, (sum, count))| {
                #[expect(clippy::cast_precision_loss, reason = "a count of nodes")]
                let middle = |sum: f64| (sum / count as f64 - 0.5) * WORLD_SIZE;
                (
                    region,
                    Vector3::new(middle(sum.x), middle(sum.y), middle(sum.z)),
                )
            })
            .collect();
        Labelled {
            nodes: labelled.into_iter().collect(),
            has_highlight: lit.is_some(),
            regions,
        }
    }
}

/// A region's id, to look it up by.
pub type RegionKey = u64;

#[must_use]
pub const fn region_key(id: Number) -> RegionKey {
    id.get().to_bits()
}

/// What may have a label on the map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labelled {
    /// The nodes whose titles may show.
    pub nodes: HashSet<usize>,
    /// With a highlight, no node at all means that no title shows. Without one it means that nothing was styled yet.
    pub has_highlight: bool,
    /// The regions to name, each in the middle of what is still drawn of it.
    pub regions: HashMap<RegionKey, Vector3>,
}
