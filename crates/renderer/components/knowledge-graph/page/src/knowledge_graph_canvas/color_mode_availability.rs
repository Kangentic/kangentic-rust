//! Which color modes say something about this map: `color-mode-availability.ts`.

use kangentic_shared_types::{KnowledgeGraphNode, KnowledgeGraphNodeOutcome};
use serde::{Deserialize, Serialize};

/// What the color of a node stands for. The original has this type in `KnowledgeGraphCanvas.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KnowledgeGraphColorMode {
    /// The region it is in.
    Cluster,
    Recency,
    Outcome,
    /// How long the conversation is.
    Size,
    /// How long it took.
    Duration,
    Cost,
}

/// The part of all conversations the second most frequent outcome has to have. With fewer, its color is a few
/// specks nobody sees.
pub const MIN_MINORITY_OUTCOME_SHARE: f64 = 0.05;

#[expect(
    clippy::cast_precision_loss,
    reason = "a map has far fewer nodes than 2^53"
)]
fn shows_both_outcomes(nodes: &[KnowledgeGraphNode]) -> bool {
    let count = |outcome| {
        nodes
            .iter()
            .filter(|node| node.outcome == Some(outcome))
            .count()
    };
    let minority =
        count(KnowledgeGraphNodeOutcome::Done).min(count(KnowledgeGraphNodeOutcome::Active));
    !nodes.is_empty() && minority as f64 / nodes.len() as f64 >= MIN_MINORITY_OUTCOME_SHARE
}

/// The modes to offer. A mode that would paint every node the same is not one of them.
#[must_use]
pub fn available_color_modes(nodes: &[KnowledgeGraphNode]) -> Vec<KnowledgeGraphColorMode> {
    use KnowledgeGraphColorMode::{Cluster, Cost, Duration, Outcome, Recency, Size};
    let modes = [
        (Cluster, true),
        (Recency, true),
        (Outcome, shows_both_outcomes(nodes)),
        (Size, true),
        (
            Duration,
            nodes.iter().any(|node| node.duration_ms.is_some()),
        ),
        (Cost, nodes.iter().any(|node| node.cost_usd.is_some())),
    ];
    modes
        .into_iter()
        .filter_map(|(mode, is_there)| is_there.then_some(mode))
        .collect()
}
