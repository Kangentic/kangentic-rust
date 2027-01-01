//! From the pieces that matched to tasks in an order, and which of them an answer gets.

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use super::RelatedWorkRecordTask;
use crate::search::memory_search::SEMANTIC_RELEVANCE_CUTOFF;
use crate::search::query_text::{UNTITLED_CONVERSATION, content_words};
use crate::store::ChunkRank;
use crate::types::ChunkPlacement;

/// What each doubling of the pieces that matched adds to a task's score.
const CORROBORATION_WEIGHT: f64 = 0.03;
/// What the best match by words adds, less for each place further down.
const LEXICAL_WEIGHT: f64 = 0.08;
const LEXICAL_RANK_SPAN: f64 = 200.0;
/// The part of the best score a task needs to be handed on.
const RELATED_FLOOR: f64 = 0.6;
pub const MIN_HANDED: usize = 12;
pub const MAX_HANDED: usize = 80;
pub const CODE_FLOOR: f64 = 0.45;
/// For a question that names something in the code.
pub const CODE_IDENTIFIER_FLOOR: f64 = 0.35;
pub const CODE_PASSAGES: usize = 6;
const CODE_PASSAGES_PER_FILE: usize = 2;
pub const KEYWORD_TERMS: usize = 32;

/// A full-text query for any of the words that name the subject. None when there is none.
#[must_use]
pub fn related_keyword_query(text: &str) -> Option<String> {
    let terms: Vec<String> = content_words(text)
        .into_iter()
        .take(KEYWORD_TERMS)
        .map(|word| format!("\"{}\"", word.replace('"', "")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

/// A recorded conversation, and the task it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedWorkNode {
    /// `conversation::` and the document's id.
    pub doc_key: String,
    pub task_id: Option<String>,
    pub display_id: Option<Number>,
    pub title: Option<String>,
}

/// A task, or a conversation of no task, that is related to a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedWorkTask {
    pub key: String,
    pub task_id: Option<String>,
    pub display_id: Option<Number>,
    pub title: String,
    pub score: f64,
    /// How close its best piece is to the question.
    pub relevance: f64,
    /// Its score as a part of the best one.
    pub strength: f64,
    pub matches: usize,
    pub first_ms: Option<Number>,
    pub last_ms: Option<Number>,
    pub doc_keys: Vec<String>,
    pub best_chunk_id: Option<i64>,
    /// Where its best conversation opens.
    pub session_id: Option<String>,
    pub turn_uuid: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticRelevance {
    pub chunk_id: i64,
    pub relevance: f64,
}

/// What [`roll_up_related_work`] starts from.
pub struct RollUp<'a> {
    pub semantic: &'a [SemanticRelevance],
    pub lexical: &'a [ChunkRank],
    pub placements: &'a HashMap<i64, ChunkPlacement>,
    pub nodes_by_doc_key: &'a IndexMap<String, RelatedWorkNode>,
    pub record_only_tasks: &'a HashMap<String, RelatedWorkRecordTask>,
}

#[must_use]
pub fn related_task_key(node: &RelatedWorkNode) -> String {
    node.task_id
        .clone()
        .unwrap_or_else(|| format!("conversation:{}", node.doc_key))
}

/// What was found of one task so far.
struct Found {
    node: RelatedWorkNode,
    best: f64,
    best_chunk: Option<i64>,
    best_conversation: f64,
    best_conversation_chunk: Option<i64>,
    chunks: HashSet<i64>,
    lexical_rank: Option<usize>,
    first_ms: Option<Number>,
    last_ms: Option<Number>,
}

impl Found {
    fn new(node: RelatedWorkNode) -> Self {
        Self {
            node,
            best: 0.0,
            best_chunk: None,
            best_conversation: 0.0,
            best_conversation_chunk: None,
            chunks: HashSet::new(),
            lexical_rank: None,
            first_ms: None,
            last_ms: None,
        }
    }

    fn score(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a rank and a count are small")]
        let (rank, count) = (
            self.lexical_rank.map(|rank| rank as f64),
            self.chunks.len() as f64,
        );
        let by_words = rank.map_or(0.0, |rank| {
            LEXICAL_WEIGHT * (1.0 - (rank - 1.0) / LEXICAL_RANK_SPAN).max(0.0)
        });
        self.best + CORROBORATION_WEIGHT * libm::log2(1.0 + count) + by_words
    }
}

struct Tally<'a> {
    input: &'a RollUp<'a>,
    /// The first conversation of each task.
    node_by_task: HashMap<String, &'a RelatedWorkNode>,
    by_task: IndexMap<String, Found>,
}

impl Tally<'_> {
    fn node_of(&self, placement: &ChunkPlacement) -> Option<RelatedWorkNode> {
        if placement.corpus == "conversation" {
            let key = format!("conversation::{}", placement.doc_id);
            return self.input.nodes_by_doc_key.get(&key).cloned();
        }
        let task_id = placement.task_id.as_ref().filter(|id| !id.is_empty())?;
        if let Some(node) = self.node_by_task.get(task_id) {
            return Some((*node).clone());
        }
        let task = self.input.record_only_tasks.get(task_id)?;
        Some(RelatedWorkNode {
            doc_key: format!("task::{task_id}"),
            task_id: Some(task.task_id.clone()),
            display_id: task.display_id,
            title: Some(task.title.clone()),
        })
    }

    /// Counts the piece for its task. The flag says that it is of a conversation.
    fn count(&mut self, chunk_id: i64) -> Option<(&mut Found, bool)> {
        let placement = self.input.placements.get(&chunk_id)?;
        let node = self.node_of(placement)?;
        let found = self
            .by_task
            .entry(related_task_key(&node))
            .or_insert_with(|| Found::new(node));
        found.chunks.insert(chunk_id);
        if let Some(at) = placement.ts_start {
            if found.first_ms.is_none_or(|first| at < first) {
                found.first_ms = Some(at);
            }
            if found.last_ms.is_none_or(|last| at > last) {
                found.last_ms = Some(at);
            }
        }
        Some((found, placement.corpus == "conversation"))
    }
}

/// The tasks of the pieces that matched, the best first.
#[must_use]
pub fn roll_up_related_work(input: &RollUp<'_>) -> Vec<RelatedWorkTask> {
    let mut doc_keys: HashMap<String, Vec<String>> = HashMap::new();
    let mut node_by_task = HashMap::new();
    for node in input.nodes_by_doc_key.values() {
        let key = related_task_key(node);
        doc_keys
            .entry(key.clone())
            .or_default()
            .push(node.doc_key.clone());
        node_by_task.entry(key).or_insert(node);
    }
    let mut tally = Tally {
        input,
        node_by_task,
        by_task: IndexMap::new(),
    };
    for hit in input.semantic {
        if hit.relevance < SEMANTIC_RELEVANCE_CUTOFF {
            continue;
        }
        let Some((found, is_conversation)) = tally.count(hit.chunk_id) else {
            continue;
        };
        if hit.relevance > found.best {
            found.best = hit.relevance;
            found.best_chunk = Some(hit.chunk_id);
        }
        if is_conversation && hit.relevance > found.best_conversation {
            found.best_conversation = hit.relevance;
            found.best_conversation_chunk = Some(hit.chunk_id);
        }
    }
    for hit in input.lexical {
        let Some((found, is_conversation)) = tally.count(hit.chunk_id) else {
            continue;
        };
        if found.lexical_rank.is_none_or(|rank| hit.rank < rank) {
            found.lexical_rank = Some(hit.rank);
            found.best_chunk.get_or_insert(hit.chunk_id);
        }
        if is_conversation {
            found.best_conversation_chunk.get_or_insert(hit.chunk_id);
        }
    }
    let mut scored: Vec<(f64, String, Found)> = tally
        .by_task
        .into_iter()
        .map(|(key, found)| (found.score(), key, found))
        .collect();
    scored.sort_by(|left, right| right.0.total_cmp(&left.0));
    let top = scored.first().map_or(0.0, |(score, ..)| *score);
    scored
        .into_iter()
        .map(|(score, key, found)| {
            let opens_at = found
                .best_conversation_chunk
                .and_then(|id| input.placements.get(&id));
            RelatedWorkTask {
                task_id: found.node.task_id,
                display_id: found.node.display_id,
                title: found
                    .node
                    .title
                    .unwrap_or_else(|| UNTITLED_CONVERSATION.to_owned()),
                score,
                relevance: found.best,
                strength: strength_of(score, top),
                matches: found.chunks.len(),
                first_ms: found.first_ms,
                last_ms: found.last_ms,
                doc_keys: doc_keys.get(&key).cloned().unwrap_or_default(),
                best_chunk_id: found.best_chunk,
                session_id: opens_at.and_then(|placement| placement.session_id.clone()),
                turn_uuid: opens_at.and_then(|placement| placement.turn_uuid_start.clone()),
                key,
            }
        })
        .collect()
}

pub(super) fn strength_of(score: f64, top: f64) -> f64 {
    if top > 0.0 { score / top } else { 0.0 }
}

/// Something with a key and a score that stands in a list, the best first.
pub trait Ranked: Clone {
    fn key(&self) -> &str;
    fn score(&self) -> f64;
}

impl Ranked for RelatedWorkTask {
    fn key(&self) -> &str {
        &self.key
    }

    fn score(&self) -> f64 {
        self.score
    }
}

/// The tasks an answer gets: those near enough to the best, at least [`MIN_HANDED`] and at most
/// [`MAX_HANDED`], and then those the user picked.
#[must_use]
pub fn select_handed_tasks<Task: Ranked>(
    ranked: &[Task],
    pinned_keys: &HashSet<String>,
) -> Vec<Task> {
    let top = ranked.first().map_or(0.0, Ranked::score);
    let near = ranked
        .iter()
        .filter(|task| task.score() >= RELATED_FLOOR * top)
        .count();
    let count = near.clamp(MIN_HANDED, MAX_HANDED).min(ranked.len());
    let (handed, rest) = ranked.split_at(count);
    let present: HashSet<&str> = handed.iter().map(Ranked::key).collect();
    let pinned = rest
        .iter()
        .filter(|task| pinned_keys.contains(task.key()) && !present.contains(task.key()));
    handed.iter().chain(pinned).cloned().collect()
}

/// A part of a source file that is close to the question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodePassage {
    pub path: String,
    pub text: String,
    pub relevance: f64,
}

/// How close code has to be. `names_code` says whether a question names something in the code
/// (`namesCodeIdentifier`).
#[must_use]
pub fn code_floor_for(question: &str, names_code: impl Fn(&str) -> bool) -> f64 {
    if names_code(question) {
        CODE_IDENTIFIER_FLOOR
    } else {
        CODE_FLOOR
    }
}

/// The closest passages, the closest first, and no more than two of a file. `file_key` tells the files apart.
#[must_use]
pub fn select_code_passages<Passage: Clone + Borrow<CodePassage>>(
    candidates: &[Passage],
    floor: f64,
    file_key: impl Fn(&Passage) -> String,
) -> Vec<Passage> {
    let relevance = |passage: &Passage| Borrow::<CodePassage>::borrow(passage).relevance;
    let mut ordered: Vec<&Passage> = candidates.iter().collect();
    ordered.sort_by(|left, right| relevance(right).total_cmp(&relevance(left)));
    let mut per_file: HashMap<String, usize> = HashMap::new();
    let mut chosen = Vec::new();
    for passage in ordered {
        if relevance(passage) < floor || chosen.len() == CODE_PASSAGES {
            break;
        }
        let taken = per_file.entry(file_key(passage)).or_default();
        if *taken == CODE_PASSAGES_PER_FILE {
            continue;
        }
        *taken += 1;
        chosen.push(passage.clone());
    }
    chosen
}
