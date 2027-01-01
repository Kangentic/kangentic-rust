//! Finds a conversation of a Command Terminal by its words (`command-terminal-search.ts`).

use std::collections::{HashMap, HashSet};

use kangentic_retrieval_index::search::corpora::COMMAND_TERMINAL_CORPUS;
use kangentic_retrieval_index::search::memory_search::mark_range;
use kangentic_retrieval_index::search::query_text::escape_fts_match_query;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_shared_domain::js;
use kangentic_shared_types::CommandTerminalHistorySearchHit;
use rusqlite::Connection;

const CHUNKS_PER_SEARCH: usize = 200;
const CONVERSATIONS_PER_SEARCH: usize = 50;

/// The conversations the query matches, the best first. None when the index cannot be searched.
#[must_use]
pub fn search_command_terminal_conversations(
    connection: &Connection,
    query: &str,
) -> Vec<CommandTerminalHistorySearchHit> {
    let Some(match_query) = escape_fts_match_query(query) else {
        return Vec::new();
    };
    search(connection, query, &match_query).unwrap_or_else(|error| {
        tracing::warn!("[retrieval] Command Terminal search failed: {error}");
        Vec::new()
    })
}

fn search(
    connection: &Connection,
    query: &str,
    match_query: &str,
) -> Result<Vec<CommandTerminalHistorySearchHit>, IndexError> {
    let store = RetrievalStore::new(connection);
    let lexical = store.search_lexical(
        match_query,
        CHUNKS_PER_SEARCH,
        &[COMMAND_TERMINAL_CORPUS],
        None,
    )?;
    let chunk_ids: Vec<i64> = lexical.iter().map(|hit| hit.chunk_id).collect();
    let conversations: HashMap<i64, String> = store
        .chunks(&chunk_ids)?
        .into_iter()
        .filter_map(|chunk| Some((chunk.id, chunk.agent_session_id?)))
        .filter(|(_, conversation)| !conversation.is_empty())
        .collect();
    let mut found = HashSet::new();
    let best = lexical.into_iter().filter_map(|hit| {
        let conversation = conversations.get(&hit.chunk_id)?;
        found.insert(conversation).then_some(())?;
        let snippet = hit.snippet.replace(js::is_space, " ");
        let (start, end) = mark_range(&snippet, query);
        Some(CommandTerminalHistorySearchHit {
            agent_session_id: conversation.clone(),
            snippet,
            match_start: start.into(),
            match_end: end.into(),
        })
    });
    Ok(best.take(CONVERSATIONS_PER_SEARCH).collect())
}
