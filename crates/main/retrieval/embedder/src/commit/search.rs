//! The commits that match a question of an agent, each with the task it came from (`commit-search.ts`).

use std::collections::HashMap;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::search::query_text::escape_fts_match_query;
use kangentic_retrieval_index::search::retrieval_queries::CommitHit;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use rusqlite::{Connection, params_from_iter};

use super::record::{commit_subject_of, subject_for_agents};

/// How many commits an answer has.
pub const COMMIT_HITS: usize = 10;

struct Found {
    text: String,
    committed_ms: Number,
    task_id: Option<String>,
}

/// The commits whose hash starts with the question, the newest first. Then those with its words, the best first. A
/// plain number is both. With `task_id` only the commits of that task.
///
/// # Errors
/// When the database does not answer.
pub fn search_commits(
    connection: &Connection,
    query: &str,
    task_id: Option<&str>,
    limit: usize,
) -> Result<Vec<CommitHit>, IndexError> {
    static SHA_PREFIX: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f]{7,40}$", "i"));
    let query = js::trim(query);
    let task_id = task_id.filter(|task_id| !task_id.is_empty());
    let store = RetrievalStore::new(connection);
    let mut found: IndexMap<String, Found> = IndexMap::new();

    if SHA_PREFIX.is_match(query) {
        // The limit counts the commits of other tasks too, as in the original.
        for hit in store.commits_by_sha_prefix(query, limit)? {
            if task_id.is_some() && hit.task_id.as_deref() != task_id {
                continue;
            }
            let commit = Found {
                text: hit.commit.text,
                committed_ms: hit.commit.committed_ms,
                task_id: hit.task_id,
            };
            found.insert(hit.commit.sha, commit);
        }
    }

    if let Some(words) = escape_fts_match_query(query).filter(|_| found.len() < limit) {
        let hits = store.search_lexical(&words, limit, &[IndexCorpus::Commit], task_id)?;
        let ids: Vec<i64> = hits.iter().map(|hit| hit.chunk_id).collect();
        let mut chunks: HashMap<i64, _> = store
            .chunks(&ids)?
            .into_iter()
            .map(|chunk| (chunk.id, chunk))
            .collect();
        for id in ids {
            let Some(chunk) = chunks.remove(&id) else {
                continue;
            };
            if found.len() >= limit || found.contains_key(&chunk.doc_id) {
                continue;
            }
            let commit = Found {
                text: chunk.text,
                committed_ms: chunk.ts_start.unwrap_or(Number::ZERO),
                task_id: chunk.task_id,
            };
            found.insert(chunk.doc_id, commit);
        }
    }

    let tasks = read_tasks(connection, &found)?;
    let hits = found.into_iter().map(|(sha, commit)| {
        // A task that was deleted counts as none.
        let task = commit
            .task_id
            .as_ref()
            .and_then(|task_id| tasks.get(task_id));
        CommitHit {
            sha,
            subject: subject_for_agents(commit_subject_of(&commit.text)),
            committed_ms: commit.committed_ms,
            display_id: task.and_then(|(display_id, _)| *display_id),
            task_title: task.map(|(_, title)| title.clone()),
            task_id: task.and(commit.task_id.clone()),
        }
    });
    Ok(hits.collect())
}

/// The number and the title of each task, by its id.
fn read_tasks(
    connection: &Connection,
    found: &IndexMap<String, Found>,
) -> Result<HashMap<String, (Option<Number>, String)>, IndexError> {
    let ids: IndexSet<&String> = found
        .values()
        .filter_map(|commit| commit.task_id.as_ref())
        .collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let places = vec!["?"; ids.len()].join(",");
    let sql = format!("SELECT id, display_id, title FROM tasks WHERE id IN ({places})");
    let mut statement = connection.prepare(&sql)?;
    let tasks = statement.query_map(params_from_iter(ids), |row| {
        let display_id: Option<i64> = row.get(1)?;
        Ok((row.get(0)?, (display_id.map(Number::from), row.get(2)?)))
    })?;
    Ok(tasks.collect::<Result<_, _>>()?)
}
