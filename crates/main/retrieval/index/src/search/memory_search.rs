//! Search in the recorded conversations, by words and by meaning (`memory-search.ts`).

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::search::corpora::CONVERSATION_CORPUS;
use crate::search::fusion::{MatchKind, reciprocal_rank_fusion};
use crate::search::query_text::{collapse_spaces, escape_fts_match_query, words};
use crate::store::RetrievalStore;
use crate::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use crate::store::timed_slices::time_sync_work;
use crate::types::{EmbedOptions, Embedder, LexicalHit, SemanticHit, StoredChunk};

/// How many pieces each of the two searches gives.
const PER_LIST_LIMIT: usize = 32;
const DEFAULT_K: usize = 20;
/// The search by meaning cannot be limited to a task, so more is taken and the rest left out.
const TASK_SCOPED_SEMANTIC_OVERFETCH: usize = 300;
const SNIPPET_LENGTH: usize = 160;
const UNKNOWN_TASK: &str = "(unknown task)";
/// How much closer than unrelated text a piece has to be, on a scale where 1 is the same text.
pub const SEMANTIC_RELEVANCE_CUTOFF: f64 = 0.15;

/// A project to search, and its name for the hits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef {
    pub id: String,
    pub name: String,
}

/// The best piece of one session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSearchHit {
    pub chunk_id: i64,
    pub project_id: String,
    pub project_name: String,
    pub session_id: String,
    pub task_id: Option<String>,
    pub task_title: String,
    pub agent_name: String,
    pub role: String,
    pub turn_uuid: Option<String>,
    pub turn_ts: Option<Number>,
    pub snippet: String,
    /// In UTF-16 units of the snippet.
    pub match_start: usize,
    pub match_end: usize,
    pub score: f64,
    pub match_kind: MatchKind,
    /// How many pieces of the session matched.
    pub match_count: usize,
}

/// What to search for.
pub struct ConversationSearch<'a> {
    pub query: &'a str,
    pub projects: &'a [ProjectRef],
    /// The most hits. 20 when it is not given.
    pub limit: Option<usize>,
    pub embed_wait_ms: Option<u64>,
    /// None searches by words alone.
    pub embedder: Option<&'a dyn Embedder>,
    /// Only the conversations of this task.
    pub task_id: Option<&'a str>,
}

/// The name an agent goes by, from the kind of its session. None for one nobody knows.
pub type AgentNames<'a> = &'a (dyn Fn(&str) -> Option<String> + Send + Sync);

/// Where the first word of the query is in the snippet, in UTF-16 units. The two are 0 when it is not there.
#[must_use]
pub fn mark_range(snippet: &str, query: &str) -> (usize, usize) {
    let token = words(query)
        .map(|word| word.replace('"', ""))
        .find(|word| !word.is_empty());
    let Some(token) = token.map(|token| token.to_lowercase()) else {
        return (0, 0);
    };
    // The place is one in the lowercase text, as in the original. A few letters are longer there.
    let lowercase = snippet.to_lowercase();
    let Some(found) = lowercase.find(&token) else {
        return (0, 0);
    };
    let start = js::length(&lowercase[..found]);
    (start, start + js::length(&token))
}

fn head_snippet(text: &str) -> String {
    let collapsed = collapse_spaces(text);
    if js::length(&collapsed) > SNIPPET_LENGTH {
        format!("{}\u{2026}", js::cut(&collapsed, SNIPPET_LENGTH))
    } else {
        collapsed
    }
}

/// The vector of a question and what is needed to compare with it.
struct QueryMeaning<'a> {
    vector: Vec<f32>,
    model_tag: &'a str,
    noise_floor: f64,
}

/// The sessions with the best pieces, the best first. A project that cannot be opened is left out.
///
/// # Errors
/// When a database that did open does not answer.
pub async fn search_conversation_memory(
    search: &ConversationSearch<'_>,
    databases: &impl ProjectDatabases,
    agent_names: AgentNames<'_>,
    timer: &SyncWorkTimer,
) -> Result<Vec<TranscriptSearchHit>, IndexError> {
    let query = js::trim(search.query);
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let meaning = meaning_of(query, search).await;
    let mut hits = Vec::new();
    for (index, project) in search.projects.iter().enumerate() {
        if index > 0 {
            tokio::task::yield_now().await;
        }
        let Some(database) = databases.open(&project.id) else {
            continue;
        };
        let found = database.with(|connection| {
            let project_search = ProjectSearch {
                connection,
                store: RetrievalStore::new(connection),
                project,
                query,
                task_id: search.task_id.filter(|id| !id.is_empty()),
                meaning: meaning.as_ref(),
                agent_names,
                timer,
            };
            project_search.hits()
        });
        match found {
            Ok(found) => hits.extend(found),
            Err(IndexError::Closed(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let mut best = best_of_each_session(hits);
    best.truncate(search.limit.unwrap_or(DEFAULT_K));
    Ok(best)
}

async fn meaning_of<'a>(query: &str, search: &ConversationSearch<'a>) -> Option<QueryMeaning<'a>> {
    let embedder = search.embedder?;
    let options = EmbedOptions {
        timeout_ms: search.embed_wait_ms,
        is_query: true,
    };
    // A model that fails or is too slow leaves the search by words.
    let vectors = embedder
        .embed(vec![query.to_owned()], options)
        .await
        .ok()??;
    Some(QueryMeaning {
        vector: vectors.into_iter().next()?,
        model_tag: embedder.model_tag(),
        noise_floor: embedder.noise_floor(),
    })
}

fn best_of_each_session(mut hits: Vec<TranscriptSearchHit>) -> Vec<TranscriptSearchHit> {
    hits.sort_by(|left, right| right.score.total_cmp(&left.score));
    let mut by_session: IndexMap<String, TranscriptSearchHit> = IndexMap::new();
    for hit in hits {
        by_session
            .entry(hit.session_id.clone())
            .and_modify(|best| best.match_count += 1)
            .or_insert(hit);
    }
    by_session.into_values().collect()
}

/// One project's part of a search.
struct ProjectSearch<'a> {
    connection: &'a Connection,
    store: RetrievalStore<'a>,
    project: &'a ProjectRef,
    query: &'a str,
    task_id: Option<&'a str>,
    meaning: Option<&'a QueryMeaning<'a>>,
    agent_names: AgentNames<'a>,
    timer: &'a SyncWorkTimer,
}

impl ProjectSearch<'_> {
    fn hits(&self) -> Result<Vec<TranscriptSearchHit>, IndexError> {
        let of_task = self
            .task_id
            .map(|id| self.store.chunk_ids_for_task(id))
            .transpose()?;
        if of_task.as_ref().is_some_and(HashSet::is_empty) {
            return Ok(Vec::new());
        }
        let lexical = escape_fts_match_query(self.query).map_or_else(Vec::new, |match_query| {
            time_sync_work(self.timer, "search:lexical", || {
                // The user may have typed what is no query.
                self.store
                    .search_lexical(
                        &match_query,
                        PER_LIST_LIMIT,
                        CONVERSATION_CORPUS,
                        self.task_id,
                    )
                    .unwrap_or_default()
            })
        });
        let semantic = self.semantic(of_task.as_ref());
        if lexical.is_empty() && semantic.is_empty() {
            return Ok(Vec::new());
        }
        self.described(&lexical, &semantic)
    }

    fn semantic(&self, of_task: Option<&HashSet<i64>>) -> Vec<SemanticHit> {
        let Some(meaning) = self.meaning else {
            return Vec::new();
        };
        let limit = of_task.map_or(PER_LIST_LIMIT, |_| TASK_SCOPED_SEMANTIC_OVERFETCH);
        let hits = time_sync_work(self.timer, "search:semantic", || {
            relevant_semantic(&self.store, meaning, limit)
        });
        match of_task {
            Some(of_task) => ranked_again(
                hits.into_iter()
                    .filter(|hit| of_task.contains(&hit.chunk_id)),
            ),
            None => hits,
        }
    }

    fn described(
        &self,
        lexical: &[LexicalHit],
        semantic: &[SemanticHit],
    ) -> Result<Vec<TranscriptSearchHit>, IndexError> {
        let fused = reciprocal_rank_fusion(lexical, semantic);
        let ids: Vec<i64> = fused.iter().map(|hit| hit.chunk_id).collect();
        let chunks: IndexMap<i64, StoredChunk> = self
            .store
            .chunks(&ids)?
            .into_iter()
            .map(|chunk| (chunk.id, chunk))
            .collect();
        let snippets: HashMap<i64, &str> = lexical
            .iter()
            .map(|hit| (hit.chunk_id, hit.snippet.as_str()))
            .collect();
        let titles = self.texts_of(
            "SELECT title FROM tasks WHERE id = ?",
            chunks.values().filter_map(|chunk| chunk.task_id.as_deref()),
        )?;
        let session_types = self.texts_of(
            "SELECT session_type FROM sessions WHERE id = ?",
            chunks
                .values()
                .filter_map(|chunk| chunk.session_id.as_deref()),
        )?;
        let mut hits = Vec::new();
        for hit in &fused {
            let Some(chunk) = chunks.get(&hit.chunk_id) else {
                continue;
            };
            let Some(session_id) = chunk.session_id.as_deref().filter(|id| !id.is_empty()) else {
                continue;
            };
            let (snippet, (match_start, match_end)) = match snippets.get(&hit.chunk_id) {
                Some(snippet) => ((*snippet).to_owned(), mark_range(snippet, self.query)),
                None => (head_snippet(&chunk.text), (0, 0)),
            };
            let title = chunk.task_id.as_deref().and_then(|id| titles.get(id));
            let session_type = session_types.get(session_id).map_or("", String::as_str);
            hits.push(TranscriptSearchHit {
                chunk_id: chunk.id,
                project_id: self.project.id.clone(),
                project_name: self.project.name.clone(),
                session_id: session_id.to_owned(),
                task_id: chunk.task_id.clone(),
                task_title: title.cloned().unwrap_or_else(|| UNKNOWN_TASK.to_owned()),
                agent_name: (self.agent_names)(session_type)
                    .unwrap_or_else(|| session_type.to_owned()),
                role: chunk.role.clone(),
                turn_uuid: chunk.turn_uuid_start.clone(),
                turn_ts: chunk.ts_start,
                snippet,
                match_start,
                match_end,
                score: hit.score,
                match_kind: hit.match_kind,
                match_count: 1,
            });
        }
        Ok(hits)
    }

    /// The one text of a row, for each of these ids that has a row.
    fn texts_of<'id>(
        &self,
        sql: &str,
        ids: impl Iterator<Item = &'id str>,
    ) -> Result<HashMap<&'id str, String>, IndexError> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let mut texts = HashMap::new();
        for id in ids.filter(|id| !id.is_empty()).collect::<HashSet<_>>() {
            if let Some(text) = statement.query_row([id], |row| row.get(0)).optional()? {
                texts.insert(id, text);
            }
        }
        Ok(texts)
    }
}

fn ranked_again(hits: impl Iterator<Item = SemanticHit>) -> Vec<SemanticHit> {
    hits.enumerate()
        .map(|(index, hit)| SemanticHit {
            rank: index + 1,
            ..hit
        })
        .collect()
}

/// The pieces near the question, without those no nearer than any text is to any other.
fn relevant_semantic(
    store: &RetrievalStore<'_>,
    meaning: &QueryMeaning<'_>,
    limit: usize,
) -> Vec<SemanticHit> {
    let hits = store
        .search_semantic(
            &meaning.vector,
            limit,
            CONVERSATION_CORPUS,
            meaning.model_tag,
        )
        .unwrap_or_default();
    let floor = meaning.noise_floor;
    let scale = 1.0 - floor;
    if floor.is_nan() || floor <= 0.0 || scale <= 0.0 {
        return hits;
    }
    ranked_again(hits.into_iter().filter(|hit| {
        let cosine = 1.0 - (hit.distance * hit.distance) / 2.0;
        (cosine - floor) / scale >= SEMANTIC_RELEVANCE_CUTOFF
    }))
}
