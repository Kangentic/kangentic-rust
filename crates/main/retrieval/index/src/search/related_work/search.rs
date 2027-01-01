//! The searches behind [`RelatedWork`], in one project or in several.

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use kangentic_config::outside::SyncWorkTimer;
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};

use super::RelatedWorkRecordTask;
use super::rank::{
    CodePassage, Ranked, RelatedWorkNode, RelatedWorkTask, RollUp, SemanticRelevance,
    code_floor_for, related_keyword_query, roll_up_related_work, select_code_passages,
    select_handed_tasks, strength_of,
};
use crate::search::corpora::{CONVERSATION_CORPUS, IndexCorpus};
use crate::search::query_text::{
    PASSAGES_SHOWN, collapse_spaces, passage_key, related_query_texts,
};
use crate::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use crate::store::timed_slices::time_sync_work;
use crate::store::write_budget::WorkClock;
use crate::store::{ChunkRank, RetrievalStore};
use crate::types::{ChunkPlacement, EmbedOptions, Embedder};

const SEMANTIC_POOL: usize = 1_000;
const LEXICAL_POOL: usize = 500;
const TASK_SEMANTIC_POOL: usize = 500;
/// How many pieces of each other corpus the search by words gives.
const SIDE_LEXICAL_POOLS: [(IndexCorpus, usize); 2] =
    [(IndexCorpus::Task, 200), (IndexCorpus::Commit, 200)];
/// Descriptions read closer to a question than conversations do, so their best is brought near the best
/// conversation, within these.
const SIDE_SCALE_MIN: f64 = 0.5;
const SIDE_SCALE_MAX: f64 = 1.5;
const PASSAGE_CHARS: usize = 220;
const CODE_POOL: usize = 60;

/// The question, and how it is searched for.
#[derive(Clone, Copy)]
pub struct RelatedQuestion<'a> {
    pub question: &'a str,
    /// Earlier questions of the same chat.
    pub anchor_questions: &'a [String],
    /// None searches by words alone.
    pub embedder: Option<&'a dyn Embedder>,
    pub embed_wait_ms: Option<u64>,
    /// The vectors of the question, when the caller has them already.
    pub query_vectors: Option<&'a [Vec<f32>]>,
    pub pinned_keys: &'a HashSet<String>,
    /// Also looks for source code.
    pub code: bool,
    /// The text to take the words from. The questions when it is not given. Only a search in one project uses
    /// it, because the original does not pass it on when it searches several.
    pub keyword_text: Option<&'a str>,
}

/// What a search needs from outside.
#[derive(Clone, Copy)]
pub struct RelatedWorkTools<'a> {
    /// Whether a question names something in the code (`namesCodeIdentifier`).
    pub names_code: &'a (dyn Fn(&str) -> bool + Send + Sync),
    pub clock: &'a dyn WorkClock,
    pub timer: &'a SyncWorkTimer,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedWork {
    /// Every task that matched, the best first.
    pub ranked: Vec<RelatedWorkTask>,
    /// Those an answer gets.
    pub handed: Vec<RelatedWorkTask>,
    /// The best piece of the first few, by its id.
    pub passages: IndexMap<i64, String>,
    pub code: Vec<CodePassage>,
    /// Whether the search went by meaning, too.
    pub semantic: bool,
    pub elapsed_ms: f64,
}

async fn vectors_of(question: &RelatedQuestion<'_>) -> Vec<Vec<f32>> {
    if let Some(vectors) = question.query_vectors {
        return vectors.to_vec();
    }
    let Some(embedder) = question.embedder else {
        return Vec::new();
    };
    let texts = related_query_texts(question.question, question.anchor_questions);
    if texts.is_empty() {
        return Vec::new();
    }
    let options = EmbedOptions {
        timeout_ms: question.embed_wait_ms,
        is_query: true,
    };
    // A model that fails or is too slow leaves the search by words.
    embedder
        .embed(texts, options)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// One search in one project's index. What fails gives nothing, and the rest goes on.
struct Search<'a, Database: IndexDatabase> {
    database: &'a Database,
    question: &'a RelatedQuestion<'a>,
    vectors: &'a [Vec<f32>],
    tools: RelatedWorkTools<'a>,
}

impl<Database: IndexDatabase> Search<'_, Database> {
    async fn timed<T: Default>(
        &self,
        label: &'static str,
        read: impl FnOnce(&RetrievalStore<'_>) -> Result<T, IndexError> + Send,
    ) -> Result<T, IndexError> {
        tokio::task::yield_now().await;
        self.database.with(|connection| {
            let store = RetrievalStore::new(connection);
            time_sync_work(self.tools.timer, label, || read(&store))
        })
    }

    fn relevance_of(&self, distance: f64) -> f64 {
        let noise_floor = self.question.embedder.map_or(0.0, Embedder::noise_floor);
        let cosine = 1.0 - (distance * distance) / 2.0;
        if noise_floor > 0.0 && noise_floor < 1.0 {
            (cosine - noise_floor) / (1.0 - noise_floor)
        } else {
            cosine
        }
    }

    fn model_tag(&self) -> &str {
        self.question.embedder.map_or("", Embedder::model_tag)
    }

    /// How close each piece is to the nearest of the vectors.
    async fn semantic_pool(&self, corpora: &[IndexCorpus], limit: usize) -> IndexMap<i64, f64> {
        let mut relevance_by_chunk: IndexMap<i64, f64> = IndexMap::new();
        for vector in self.vectors {
            let hits = self
                .timed("related:semantic", |store| {
                    store.search_semantic(vector, limit, corpora, self.model_tag())
                })
                .await
                .unwrap_or_default();
            for hit in hits {
                let relevance = self.relevance_of(hit.distance);
                relevance_by_chunk
                    .entry(hit.chunk_id)
                    .and_modify(|known| {
                        if relevance > *known {
                            *known = relevance;
                        }
                    })
                    .or_insert(relevance);
            }
        }
        relevance_by_chunk
    }

    async fn semantic(&self) -> IndexMap<i64, f64> {
        let mut relevance_by_chunk = self.semantic_pool(CONVERSATION_CORPUS, SEMANTIC_POOL).await;
        let of_tasks = self
            .semantic_pool(&[IndexCorpus::Task], TASK_SEMANTIC_POOL)
            .await;
        let (conversation_best, task_best) = (best_of(&relevance_by_chunk), best_of(&of_tasks));
        let scale = if conversation_best > 0.0 && task_best > 0.0 {
            (conversation_best / task_best).clamp(SIDE_SCALE_MIN, SIDE_SCALE_MAX)
        } else {
            1.0
        };
        for (chunk_id, relevance) in of_tasks {
            relevance_by_chunk.insert(chunk_id, relevance * scale);
        }
        relevance_by_chunk
    }

    async fn code(&self) -> Vec<CodePassage> {
        let Some(vector) = self.vectors.first().filter(|_| self.question.code) else {
            return Vec::new();
        };
        let floor = code_floor_for(self.question.question, self.tools.names_code);
        let hits = self
            .timed("related:code", |store| {
                store.search_semantic(vector, CODE_POOL, &[IndexCorpus::Code], self.model_tag())
            })
            .await
            .unwrap_or_default();
        let hits: Vec<(i64, f64)> = hits
            .into_iter()
            .map(|hit| (hit.chunk_id, self.relevance_of(hit.distance)))
            .filter(|(_, relevance)| *relevance >= floor)
            .collect();
        let ids: Vec<i64> = hits.iter().map(|(chunk_id, _)| *chunk_id).collect();
        let chunks = self
            .database
            .with(|connection| RetrievalStore::new(connection).chunks(&ids))
            .unwrap_or_default();
        let chunks: HashMap<i64, _> = chunks.into_iter().map(|chunk| (chunk.id, chunk)).collect();
        let passages: Vec<CodePassage> = hits
            .into_iter()
            .filter_map(|(chunk_id, relevance)| {
                let chunk = chunks.get(&chunk_id)?;
                Some(CodePassage {
                    path: chunk.doc_id.clone(),
                    text: code_body(&chunk.doc_id, &chunk.text).to_owned(),
                    relevance,
                })
            })
            .collect();
        select_code_passages(&passages, floor, |passage| passage.path.clone())
    }

    async fn lexical(&self) -> Vec<ChunkRank> {
        let from_questions = || {
            let anchors = self.question.anchor_questions.join(" ");
            format!("{} {anchors}", self.question.question)
        };
        let text = self
            .question
            .keyword_text
            .map_or_else(from_questions, str::to_owned);
        let Some(query) = related_keyword_query(&text) else {
            return Vec::new();
        };
        let conversations = self
            .timed("related:lexical", |store| {
                store.search_lexical(&query, LEXICAL_POOL, CONVERSATION_CORPUS, None)
            })
            .await
            .unwrap_or_default();
        let others = self
            .timed("related:lexical-side", |store| {
                store.search_lexical_per_corpus(&query, &IndexMap::from(SIDE_LEXICAL_POOLS))
            })
            .await
            .unwrap_or_default();
        conversations
            .into_iter()
            .map(|hit| ChunkRank {
                chunk_id: hit.chunk_id,
                rank: hit.rank,
            })
            .chain(others.into_values().flatten())
            .collect()
    }

    /// The passages of the first tasks. None of them when the database does not answer.
    fn passages(&self, handed: &[RelatedWorkTask]) -> IndexMap<i64, String> {
        let ids: Vec<i64> = handed
            .iter()
            .take(PASSAGES_SHOWN)
            .filter_map(|task| task.best_chunk_id)
            .collect();
        let chunks = self
            .database
            .with(|connection| RetrievalStore::new(connection).chunks(&ids))
            .unwrap_or_default();
        chunks
            .into_iter()
            .map(|chunk| (chunk.id, passage_line(&chunk.text)))
            .collect()
    }
}

/// The highest, and never less than 0.
fn best_of(relevance_by_chunk: &IndexMap<i64, f64>) -> f64 {
    relevance_by_chunk.values().copied().fold(0.0, f64::max)
}

/// The text without the path it starts with, and without the empty lines around it.
fn code_body<'a>(path: &str, text: &'a str) -> &'a str {
    let body = text
        .strip_prefix(path)
        .and_then(|rest| rest.strip_prefix('\n'))
        .unwrap_or(text);
    body.trim_start_matches('\n').trim_end_matches(js::is_space)
}

fn passage_line(text: &str) -> String {
    let collapsed = collapse_spaces(text);
    if js::length(&collapsed) > PASSAGE_CHARS {
        format!("{}...", js::cut(&collapsed, PASSAGE_CHARS))
    } else {
        collapsed
    }
}

/// `Date.now()`, which has no fraction.
fn whole_ms(clock: &dyn WorkClock) -> f64 {
    clock.now().floor()
}

/// The tasks of a project that are related to a question. `nodes` are its recorded conversations, and
/// `record_only_tasks` the tasks of its board. A project that cannot be opened gives nothing.
pub async fn search_related_work(
    question: &RelatedQuestion<'_>,
    project_id: &str,
    nodes: &[RelatedWorkNode],
    record_only_tasks: &[RelatedWorkRecordTask],
    databases: &impl ProjectDatabases,
    tools: RelatedWorkTools<'_>,
) -> RelatedWork {
    let started = whole_ms(tools.clock);
    let found = search_project(
        question,
        project_id,
        nodes,
        record_only_tasks,
        databases,
        tools,
    )
    .await;
    RelatedWork {
        elapsed_ms: whole_ms(tools.clock) - started,
        ..found
    }
}

async fn search_project(
    question: &RelatedQuestion<'_>,
    project_id: &str,
    nodes: &[RelatedWorkNode],
    record_only_tasks: &[RelatedWorkRecordTask],
    databases: &impl ProjectDatabases,
    tools: RelatedWorkTools<'_>,
) -> RelatedWork {
    let nodes_by_doc_key: IndexMap<String, RelatedWorkNode> = nodes
        .iter()
        .map(|node| (node.doc_key.clone(), node.clone()))
        .collect();
    let record_only_tasks: HashMap<String, RelatedWorkRecordTask> = record_only_tasks
        .iter()
        .map(|task| (task.task_id.clone(), task.clone()))
        .collect();
    if nodes_by_doc_key.is_empty() && record_only_tasks.is_empty() {
        return RelatedWork::default();
    }
    let database = databases.open(project_id);
    let Some(database) = database.filter(|database| database.with(|_| Ok(())).is_ok()) else {
        return RelatedWork::default();
    };
    let vectors = vectors_of(question).await;
    let search = Search {
        database: &database,
        question,
        vectors: &vectors,
        tools,
    };
    let relevance_by_chunk = search.semantic().await;
    let code = search.code().await;
    let lexical = search.lexical().await;
    let chunk_ids: IndexSet<i64> = relevance_by_chunk
        .keys()
        .copied()
        .chain(lexical.iter().map(|hit| hit.chunk_id))
        .collect();
    let chunk_ids: Vec<i64> = chunk_ids.into_iter().collect();
    let placements = search
        .timed("related:placements", |store| {
            store.chunk_placements(&chunk_ids)
        })
        .await;
    let Ok(placements) = placements else {
        return RelatedWork {
            code,
            ..RelatedWork::default()
        };
    };
    let placements: HashMap<i64, ChunkPlacement> = placements
        .into_iter()
        .map(|placement| (placement.id, placement))
        .collect();
    let semantic: Vec<SemanticRelevance> = relevance_by_chunk
        .into_iter()
        .map(|(chunk_id, relevance)| SemanticRelevance {
            chunk_id,
            relevance,
        })
        .collect();
    let ranked = roll_up_related_work(&RollUp {
        semantic: &semantic,
        lexical: &lexical,
        placements: &placements,
        nodes_by_doc_key: &nodes_by_doc_key,
        record_only_tasks: &record_only_tasks,
    });
    let handed = select_handed_tasks(&ranked, question.pinned_keys);
    RelatedWork {
        passages: search.passages(&handed),
        ranked,
        handed,
        code,
        semantic: !vectors.is_empty(),
        elapsed_ms: 0.0,
    }
}

/// A related task, and the project it is from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRelatedWorkTask {
    #[serde(flatten)]
    pub task: RelatedWorkTask,
    pub project_id: String,
}

impl Ranked for ProjectRelatedWorkTask {
    fn key(&self) -> &str {
        &self.task.key
    }

    fn score(&self) -> f64 {
        self.task.score
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCodePassage {
    #[serde(flatten)]
    pub passage: CodePassage,
    pub project_id: String,
}

impl Borrow<CodePassage> for ProjectCodePassage {
    fn borrow(&self) -> &CodePassage {
        &self.passage
    }
}

/// [`RelatedWork`] of several projects. A passage goes by its [`passage_key`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRelatedWork {
    pub ranked: Vec<ProjectRelatedWorkTask>,
    pub handed: Vec<ProjectRelatedWorkTask>,
    pub passages: IndexMap<String, String>,
    pub code: Vec<ProjectCodePassage>,
    pub semantic: bool,
    pub elapsed_ms: f64,
}

#[must_use]
pub fn to_project_related_work(work: RelatedWork, project_id: &str) -> ProjectRelatedWork {
    let stamp = |task| ProjectRelatedWorkTask {
        task,
        project_id: project_id.to_owned(),
    };
    ProjectRelatedWork {
        ranked: work.ranked.into_iter().map(stamp).collect(),
        handed: work.handed.into_iter().map(stamp).collect(),
        passages: work
            .passages
            .into_iter()
            .map(|(chunk_id, text)| (passage_key(project_id, chunk_id), text))
            .collect(),
        code: work
            .code
            .into_iter()
            .map(|passage| ProjectCodePassage {
                passage,
                project_id: project_id.to_owned(),
            })
            .collect(),
        semantic: work.semantic,
        elapsed_ms: work.elapsed_ms,
    }
}

/// A project to search in, and what it has.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectNodes {
    pub project_id: String,
    pub nodes: Vec<RelatedWorkNode>,
    pub record_only_tasks: Vec<RelatedWorkRecordTask>,
}

/// The related tasks of several projects in one order.
pub async fn search_related_work_across(
    question: &RelatedQuestion<'_>,
    projects: &[ProjectNodes],
    databases: &impl ProjectDatabases,
    tools: RelatedWorkTools<'_>,
) -> ProjectRelatedWork {
    static NOTHING_PINNED: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
    let started = whole_ms(tools.clock);
    let vectors = vectors_of(question).await;
    let in_project = RelatedQuestion {
        query_vectors: Some(&vectors),
        pinned_keys: &NOTHING_PINNED,
        keyword_text: None,
        ..*question
    };
    let mut ranked = Vec::new();
    let mut passages = IndexMap::new();
    let mut code = Vec::new();
    for project in projects {
        let work = search_related_work(
            &in_project,
            &project.project_id,
            &project.nodes,
            &project.record_only_tasks,
            databases,
            tools,
        )
        .await;
        let work = to_project_related_work(work, &project.project_id);
        ranked.extend(work.ranked);
        passages.extend(work.passages);
        code.extend(work.code);
    }
    ranked.sort_by(|left, right| right.score().total_cmp(&left.score()));
    let top = ranked.first().map_or(0.0, Ranked::score);
    for found in &mut ranked {
        found.task.strength = strength_of(found.task.score, top);
    }
    let floor = code_floor_for(question.question, tools.names_code);
    ProjectRelatedWork {
        handed: select_handed_tasks(&ranked, question.pinned_keys),
        ranked,
        passages,
        code: select_code_passages(&code, floor, |found| {
            format!("{}:{}", found.project_id, found.passage.path)
        }),
        semantic: !vectors.is_empty(),
        elapsed_ms: whole_ms(tools.clock) - started,
    }
}
