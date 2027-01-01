//! What the summary of a finished task is written from (`summary-sources.ts`). A task is finished when it is in a
//! Done column, archived or not.
//!
//! The passages of the index are read by document and never by task, because no index of the table has the task.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_shared_domain::js;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::prompt::{SummaryInput, summary_input_hash};
use crate::change::{CHANGE_HEADER, path_words};
use crate::commit::commit_subject_of;

/// The last sessions whose closing message is read.
const CLOSING_SESSIONS: usize = 3;
const CHANGED_FILES: usize = 8;
/// The tasks that are read before others go first.
const TASKS_PER_SLICE: usize = 40;

/// A finished task, and what its summary would be written from now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryCandidate {
    pub input: SummaryInput,
    pub hash: String,
    /// When its last session was, in milliseconds since 1970. 0 for a task without one.
    pub last_activity_ms: i64,
}

/// The last thing the agent said in a passage of a conversation.
#[must_use]
pub fn last_assistant_message(text: &str) -> Option<String> {
    static FRAGMENT_START: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"\n(?=(?:User|Assistant|Assistant \(thinking\)|Tool|Tool result|Tool error|\[[^\]\n]+\]): )",
            "",
        )
    });
    let text = format!("\n{text}");
    let message = |fragment: &str| {
        let fragment = fragment.strip_prefix('\n').unwrap_or(fragment);
        let message = js::trim(fragment.strip_prefix("Assistant: ")?);
        (!message.is_empty()).then(|| message.to_owned())
    };
    FRAGMENT_START
        .split(&text)
        .into_iter()
        .rev()
        .find_map(message)
}

/// The files a document of changes lists, in its order. Its passages come joined, and each starts with the
/// header.
#[must_use]
pub fn changed_files_of(change_text: &str) -> Vec<String> {
    change_text
        .split('\n')
        .map(|line| path_of_change_line(js::trim(line)))
        .filter(|path| !path.is_empty() && *path != CHANGE_HEADER)
        .map(str::to_owned)
        .collect()
}

/// The path in a line of a document of changes: the line without the ` (<words of the path>)` at its end. The
/// words are made from the path itself, so a path with parentheses of its own keeps them.
fn path_of_change_line(line: &str) -> &str {
    if !line.ends_with(')') {
        return line;
    }
    let mut end = line.len();
    while let Some(index) = line[..end].rfind(" (").filter(|index| *index > 0) {
        let path = &line[..index];
        let words: Vec<String> = path_words(path).into_iter().collect();
        if !words.is_empty() && line[index..] == format!(" ({})", words.join(" ")) {
            return path;
        }
        // The next one starts before this one, and may share its space.
        end = index + 1;
    }
    strip_last_group(line)
}

/// A line from before the words were made as they are now: without the last ` (...)`. A group with no space
/// before it is part of the path.
fn strip_last_group(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut depth = 0_usize;
    for index in (1..bytes.len()).rev() {
        match bytes[index] {
            b')' => depth += 1,
            b'(' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return if bytes[index - 1] == b' ' {
                js::trim_end(&line[..index - 1])
            } else {
                line
            };
        }
    }
    line
}

/// A task's changed files, those that most of its sessions changed first. Each text is one session's document.
#[must_use]
pub fn rank_changed_files(change_texts: &[String]) -> Vec<String> {
    let mut sessions: IndexMap<String, usize> = IndexMap::new();
    for text in change_texts {
        for file in changed_files_of(text).into_iter().collect::<IndexSet<_>>() {
            *sessions.entry(file).or_default() += 1;
        }
    }
    sessions.sort_by_key(|_, count| Reverse(*count));
    sessions.into_keys().collect()
}

fn texts_of(connection: &Connection, sql: &str, id: &str) -> Result<Vec<String>, IndexError> {
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([id], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A conversation's document of changes. Empty when it has none.
fn change_text_of(connection: &Connection, doc_id: &str) -> Result<String, IndexError> {
    let sql = "SELECT text FROM memory_chunks WHERE corpus = 'change' AND doc_id = ? ORDER BY seq";
    Ok(texts_of(connection, sql, doc_id)?.join("\n"))
}

/// A task's documents of changes, the newest session first (`createTaskChangeTextsReader`). Two sessions can
/// share a conversation, which counts once.
///
/// # Errors
/// When the database does not answer.
pub fn task_change_texts(
    connection: &Connection,
    task_id: &str,
) -> Result<Vec<String>, IndexError> {
    let sql = "SELECT agent_session_id FROM sessions
               WHERE task_id = ? AND agent_session_id IS NOT NULL
               ORDER BY started_at DESC";
    let conversations: IndexSet<String> = texts_of(connection, sql, task_id)?.into_iter().collect();
    let mut texts = Vec::new();
    for doc_id in &conversations {
        let text = change_text_of(connection, doc_id)?;
        if !text.is_empty() {
            texts.push(text);
        }
    }
    Ok(texts)
}

/// Changes with anything a finished task's summary is written from, so that a pass can see in one query that
/// there is nothing to do. The conversation of a task that still runs does not change it.
///
/// # Errors
/// When the database does not answer.
pub fn read_summary_fingerprint(connection: &Connection) -> Result<String, IndexError> {
    let mut statement = connection.prepare_cached(
        "SELECT COUNT(DISTINCT t.id), MAX(t.updated_at), MAX(m.indexed_at),
                (SELECT MAX(indexed_at) FROM memory_index_state WHERE corpus = 'commit')
         FROM tasks t
         JOIN swimlanes w ON w.id = t.swimlane_id
         LEFT JOIN sessions s ON s.task_id = t.id AND s.agent_session_id IS NOT NULL
         LEFT JOIN memory_index_state m ON m.doc_id = s.agent_session_id AND m.corpus IN ('conversation', 'change')
         WHERE w.role = 'done'",
    )?;
    let text = |time: Option<String>| time.unwrap_or_default();
    Ok(statement.query_row([], |row| {
        let tasks: i64 = row.get(0)?;
        let (edited, indexed, commits) = (text(row.get(1)?), text(row.get(2)?), text(row.get(3)?));
        Ok(format!("{tasks}|{edited}|{indexed}|{commits}"))
    })?)
}

/// The subjects of each task's commits, the newest first. Read once for all tasks.
fn read_commit_subjects(
    connection: &Connection,
) -> Result<HashMap<String, Vec<String>>, IndexError> {
    let mut statement = connection.prepare_cached(
        "SELECT task_id, text FROM memory_chunks
         WHERE corpus = 'commit' AND seq = 0 AND task_id IS NOT NULL
         ORDER BY ts_start DESC",
    )?;
    let mut rows = statement.query([])?;
    let mut subjects: HashMap<String, Vec<String>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get(1)?;
        let subject = commit_subject_of(&text);
        if !subject.is_empty() {
            subjects
                .entry(row.get(0)?)
                .or_default()
                .push(subject.to_owned());
        }
    }
    Ok(subjects)
}

struct FinishedTask {
    id: String,
    title: String,
    description: Option<String>,
}

fn read_finished_tasks(connection: &Connection) -> Result<Vec<FinishedTask>, IndexError> {
    let mut statement = connection.prepare_cached(
        "SELECT t.id, t.title, t.description
         FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id
         WHERE w.role = 'done'",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(FinishedTask {
            id: row.get(0)?,
            title: row.get(1)?,
            description: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every finished task with what its summary is written from. Others go first after every few tasks.
///
/// # Errors
/// When the database does not answer, or is closed meanwhile.
pub async fn read_summary_candidates(
    database: &impl IndexDatabase,
    clock: &dyn WorkClock,
    zone: &TimeZone,
) -> Result<Vec<SummaryCandidate>, IndexError> {
    let (tasks, mut commits) = database.with(|connection| {
        let tasks = read_finished_tasks(connection)?;
        Ok((tasks, read_commit_subjects(connection)?))
    })?;
    let mut candidates = Vec::with_capacity(tasks.len());
    let mut tasks = tasks.into_iter().peekable();
    while tasks.peek().is_some() {
        database.with(|connection| {
            for task in tasks.by_ref().take(TASKS_PER_SLICE) {
                let commits = commits.remove(&task.id).unwrap_or_default();
                candidates.push(read_candidate(connection, task, commits, zone)?);
            }
            Ok(())
        })?;
        clock.yield_turn().await;
    }
    Ok(candidates)
}

fn read_candidate(
    connection: &Connection,
    task: FinishedTask,
    commits: Vec<String>,
    zone: &TimeZone,
) -> Result<SummaryCandidate, IndexError> {
    let mut statement = connection.prepare_cached(
        "SELECT agent_session_id, COALESCE(exited_at, suspended_at, started_at)
         FROM sessions WHERE task_id = ? AND agent_session_id IS NOT NULL
         ORDER BY started_at DESC",
    )?;
    let sessions = statement.query_map([&task.id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let sessions: Vec<(String, Option<String>)> = sessions.collect::<Result<_, _>>()?;
    let times = sessions
        .iter()
        .filter_map(|(_, at)| js::parse_date(at.as_deref()?, zone));
    let last_activity_ms = times.fold(0, i64::max);
    // A session that was resumed has the conversation of the one before it.
    let conversations: IndexSet<String> = sessions.into_iter().map(|(doc_id, _)| doc_id).collect();

    let changes: Result<Vec<String>, IndexError> = conversations
        .iter()
        .map(|doc_id| change_text_of(connection, doc_id))
        .collect();
    let mut changed_files = rank_changed_files(&changes?);
    changed_files.truncate(CHANGED_FILES);

    let mut closing_messages = Vec::new();
    for doc_id in conversations.iter().take(CLOSING_SESSIONS) {
        // The one before the last is for a last one that ends in the middle of a tool call.
        let sql = "SELECT text FROM memory_chunks WHERE corpus = 'conversation' AND doc_id = ?
                   ORDER BY seq DESC LIMIT 2";
        let last = texts_of(connection, sql, doc_id)?;
        closing_messages.extend(last.iter().find_map(|text| last_assistant_message(text)));
    }

    let input = SummaryInput {
        task_id: task.id,
        title: task.title,
        description: task.description.unwrap_or_default(),
        changed_files,
        commits,
        closing_messages,
    };
    Ok(SummaryCandidate {
        hash: summary_input_hash(&input),
        input,
        last_activity_ms,
    })
}
