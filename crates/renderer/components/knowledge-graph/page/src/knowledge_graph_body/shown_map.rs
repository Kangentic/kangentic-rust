//! The map being shown and what lights it, and what the panel of a conversation says of the others.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{
    KnowledgeGraphNode, KnowledgeGraphProjection, KnowledgeGraphRelatedTask,
};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::knowledge_graph::{ChatTurn, ChatTurnStatus, GraphSnapshot};

use super::choices::{MapChoices, MapOffers};
use super::lit::{Asked, conversation_for, explore_indices, facet_indices, highlighted, whole};
use crate::knowledge_graph_canvas::active_clustering::resolve_clustering;
use crate::knowledge_graph_canvas::answer_focus::answer_focus_indices;
use crate::panel::knowledge_graph_node_detail::{KnowledgeGraphDetailBackTarget, Neighbor};

/// How many close conversations the panel names.
const DETAIL_NEIGHBOR_COUNT: usize = 6;

/// What the map is lit by, each part kept until what it is made of changes.
#[derive(Clone, PartialEq)]
pub struct Lights {
    /// What the filters leave.
    pub left: Option<Shared<IndexSet<usize>>>,
    pub explored: Option<Shared<IndexSet<usize>>>,
    pub strengths: Option<Shared<IndexMap<usize, f64>>>,
    pub ringed: Option<Shared<IndexSet<usize>>>,
    pub highlighted: Option<Shared<IndexSet<usize>>>,
    /// Where the camera goes: to the tasks an answer is about, and not to all around them.
    pub focus: Option<Shared<Vec<usize>>>,
    pub framing: Option<Shared<Vec<usize>>>,
}

/// The map being shown, with what it offers.
#[derive(Clone, PartialEq)]
pub struct ShownMap {
    pub snapshot: Option<Shared<GraphSnapshot>>,
    pub offers: Shared<MapOffers>,
    pub now_ms: f64,
}

impl ShownMap {
    #[must_use]
    pub fn nodes(&self) -> &[KnowledgeGraphNode] {
        let projection = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.projection.as_ref());
        projection.map_or(&[], |projection| &projection.nodes)
    }

    /// The conversation a task opens at.
    #[must_use]
    pub fn conversation_for(&self, task: &KnowledgeGraphRelatedTask) -> Option<String> {
        conversation_for(task, self.nodes(), &self.offers.index_by_doc_key)
    }

    /// Whether a row or a mark leads anywhere: to a conversation, or to the board in a window that has one.
    #[must_use]
    pub fn can_open(&self, task: &KnowledgeGraphRelatedTask, has_board: bool) -> bool {
        self.conversation_for(task).is_some() || (task.task_id.is_some() && has_board)
    }
}

#[must_use]
pub fn use_lights(map: &ShownMap, choices: &MapChoices, turn: Option<&Shared<ChatTurn>>) -> Lights {
    let filtered_by = (map.clone(), choices.facets.clone(), choices.granularity);
    let left = use_memo_with(filtered_by, |(map, facets, granularity)| {
        let projection = map.snapshot.as_ref()?.projection.as_ref()?;
        let clustering = resolve_clustering(&projection.clusterings, *granularity);
        facet_indices(&projection.nodes, facets, clustering, map.now_ms).map(Shared::new)
    });
    let framing = use_memo_with(left.clone(), |left| {
        let left = left.as_ref()?;
        Some(Shared::new(left.iter().copied().collect::<Vec<_>>()))
    });
    let explored = use_memo_with(
        (map.snapshot.clone(), choices.explore_from),
        |(snapshot, from)| {
            let projection = snapshot.as_ref()?.projection.as_ref()?;
            Some(Shared::new(explore_indices(projection, (*from)?)))
        },
    );
    // A piece of an answer makes another turn, and the same question of it.
    let asked = use_memo_with(turn.cloned(), |turn| {
        turn.as_ref().map(|turn| Asked::of(turn))
    });
    let (strengths, ringed) =
        use_memo_with((asked.clone(), map.offers.clone()), |(asked, offers)| {
            let places = &offers.index_by_doc_key;
            let asked = asked.as_ref();
            (
                asked
                    .and_then(|asked| asked.strengths(places))
                    .map(Shared::new),
                asked
                    .and_then(|asked| asked.ringed(places))
                    .map(Shared::new),
            )
        });
    let of = (
        explored.clone(),
        strengths.clone(),
        ringed.clone(),
        left.clone(),
    );
    let highlighted = use_memo_with(of, |(explored, strengths, ringed, left)| {
        highlighted(
            explored.as_deref(),
            strengths.as_deref(),
            ringed.as_deref(),
            left.as_deref(),
        )
        .map(Shared::new)
    });
    let of = (asked, explored.is_some(), map.offers.clone(), left.clone());
    let focus = use_memo_with(of, |(asked, is_exploring, offers, left)| {
        let asked = asked
            .as_ref()
            .filter(|asked| asked.status == ChatTurnStatus::Done && !is_exploring)?;
        answer_focus_indices(
            asked.rows.iter().map(|row| &row.doc_keys),
            |key| offers.index_by_doc_key.get(key).copied(),
            left.as_deref(),
        )
        .map(Shared::new)
    });
    // What is explored has nothing to do with the question.
    let is_exploring = explored.is_some();
    Lights {
        left,
        explored,
        strengths: strengths.filter(|_| !is_exploring),
        ringed: ringed.filter(|_| !is_exploring),
        highlighted,
        focus,
        framing,
    }
}

/// Where the way back leads: to the conversation this one was reached from, or to the chat it stands in front of.
#[must_use]
pub fn back_target(
    choices: &MapChoices,
    nodes: &[KnowledgeGraphNode],
    is_chat_open: bool,
) -> Option<KnowledgeGraphDetailBackTarget> {
    if let Some(before) = choices.detail_trail.last() {
        let title = nodes.get(*before).and_then(|node| node.title.clone());
        return Some(title.map_or(
            KnowledgeGraphDetailBackTarget::PreviousConversation,
            KnowledgeGraphDetailBackTarget::Conversation,
        ));
    }
    is_chat_open.then_some(KnowledgeGraphDetailBackTarget::Chat)
}

/// The closest conversations: the projection's own, and not the links that are drawn, of which many are left out.
#[must_use]
pub fn neighbors_of(projection: &KnowledgeGraphProjection, index: usize) -> Vec<Neighbor> {
    let entries = projection.node_neighbors.get(index).into_iter().flatten();
    entries
        .filter_map(|entry| {
            let index = whole(entry.index);
            Some(Neighbor {
                index,
                node: projection.nodes.get(index)?.clone(),
                similarity: entry.similarity.get(),
            })
        })
        .take(DETAIL_NEIGHBOR_COUNT)
        .collect()
}
