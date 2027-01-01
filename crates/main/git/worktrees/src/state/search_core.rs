//! `src/main/search/search-core.ts`: one search over tasks, the backlog, what agents did, projects and
//! conversations.
//!
//! Places in a text are counted as JavaScript does, in UTF-16 units, because a screen marks the match by them.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};
use std::sync::{Arc, Mutex};

use futures_util::future::{BoxFuture, join_all};
use kangentic_agent_common::Platform;
use kangentic_agent_launch::disk::{Disk, OpenFile};
use kangentic_config::databases::{Databases, OpenError};
use kangentic_git_core::error::Cause;
use kangentic_shared_content::board::ticket_query::{matches_ticket_prefix, parse_ticket_query};
use kangentic_shared_domain::js;
use kangentic_shared_domain::missing_file::{is_not_a_directory, is_not_found};
use kangentic_shared_types::{
    Number, Project, ProjectRemote, SearchHit, SearchHitBacklogSnippetField,
    SearchHitConversationMatchKind, SearchHitTaskSnippetField,
};
use rusqlite::Row;
use serde_json::{Map, Value};

use crate::disk::DiskError;
use crate::state::worktree_list::AgentPaths;
use crate::worktrees::{blocking, lock, parse_json_object};

/// `PER_KIND_CAP`: the most hits of each kind, so that one kind leaves room for the others.
pub const PER_KIND_CAP: Budget = Budget {
    task: 30,
    backlog: 20,
    session_event: 50,
    project: 10,
    conversation: 20,
};

const SNIPPET_RADIUS: usize = 60;
const EMBED_WAIT_MS: u64 = 400;

/// How many hits of each kind there may still be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub task: usize,
    pub backlog: usize,
    pub session_event: usize,
    pub project: usize,
    pub conversation: usize,
}

/// Why a search has no answer. Only a database that cannot be read ends one.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error(transparent)]
    Read(#[from] rusqlite::Error),
}

/// `TranscriptSearchHit` (`src/main/retrieval/memory-search.ts`): the best place in one conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptSearchHit {
    pub chunk_id: Number,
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
    pub match_start: Number,
    pub match_end: Number,
    pub score: Number,
    pub match_kind: SearchHitConversationMatchKind,
    pub match_count: Number,
}

/// `ConversationSearchRequest` (`src/main/retrieval/retrieval-queries.ts`), apart from its `embedder`, which
/// whoever makes the [`SearchConversations`] keeps in it.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationSearchRequest {
    pub query: String,
    pub projects: Vec<Project>,
    /// The most hits.
    pub limit: usize,
    pub task_id: Option<String>,
    /// How long the question may take to embed before the search goes on with its words alone.
    pub embed_wait_ms: u64,
}

/// `searchConversations(request)`: asks the search index.
pub type SearchConversations = Arc<
    dyn Fn(ConversationSearchRequest) -> BoxFuture<'static, Result<Vec<TranscriptSearchHit>, Cause>>
        + Send
        + Sync,
>;

/// `conversationSearch` of the original, for an index that is on.
#[derive(Clone)]
pub struct ConversationSearch {
    pub search: SearchConversations,
    /// 400 ms when it is missing.
    pub embed_wait_ms: Option<u64>,
    /// Only the conversations of this task.
    pub task_id: Option<String>,
}

/// `SearchEverythingInput`
#[derive(Clone, Default)]
pub struct SearchEverythingInput {
    pub query: String,
    /// Where tasks, the backlog, events and conversations are looked for.
    pub projects: Vec<Project>,
    /// Whether projects themselves are found too.
    pub include_project_hits: bool,
    /// The projects that can be found. `projects` when it is missing.
    pub projects_for_project_hits: Option<Vec<Project>>,
    /// `None` leaves conversations out.
    pub conversation_search: Option<ConversationSearch>,
}

/// `agentPathsForProject({ path, remote })`
pub type AgentPathsOf =
    Arc<dyn Fn(&str, Option<&ProjectRemote>) -> Box<dyn AgentPaths> + Send + Sync>;

/// `agentRegistry.getBySessionType(sessionType)?.displayName`
pub type AgentNameOf = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// What a search reads, and what it asks of the rest of the app.
#[derive(Clone)]
pub struct SearchParts {
    pub databases: Arc<Databases>,
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    pub agent_paths_of: AgentPathsOf,
    /// `sessionOutputPaths(sessionDir).eventsOutputPath`
    pub events_path_of: Arc<dyn Fn(&str) -> String + Send + Sync>,
    pub agent_name_of: AgentNameOf,
}

/// A piece of a text with the match in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    pub match_start: usize,
    pub match_end: usize,
}

/// `toConversationSearchHit(hit, sessionActive)`
#[must_use]
pub fn to_conversation_search_hit(hit: TranscriptSearchHit, session_active: bool) -> SearchHit {
    SearchHit::Conversation {
        project_id: hit.project_id,
        project_name: hit.project_name,
        snippet: hit.snippet,
        match_start: hit.match_start,
        match_end: hit.match_end,
        task_id: hit.task_id,
        task_title: hit.task_title,
        session_id: hit.session_id,
        agent_name: hit.agent_name,
        chunk_id: hit.chunk_id,
        turn_uuid: hit.turn_uuid,
        turn_kind: hit.role,
        turn_ts: hit.turn_ts,
        score: hit.score,
        match_kind: hit.match_kind,
        session_active,
        match_count: hit.match_count,
    }
}

/// `buildSnippet(haystack, matchStart, matchEnd)`: 60 units on each side, on one line.
///
/// A bug of the original's, kept: the match keeps its place although runs of spaces before it become one, so
/// it is marked too far to the right then.
#[must_use]
pub fn build_snippet(haystack: &str, match_start: usize, match_end: usize) -> Snippet {
    let units: Vec<u16> = haystack.encode_utf16().collect();
    let start = match_start.saturating_sub(SNIPPET_RADIUS);
    let end = units.len().min(match_end + SNIPPET_RADIUS);
    // Half of an emoji becomes one replacement character, which takes the same place.
    let mut text = String::from_utf16_lossy(units.get(start..end).unwrap_or_default());
    let mut shift = 0;
    if start > 0 {
        text.insert(0, '…');
        shift = 1;
    }
    if end < units.len() {
        text.push('…');
    }
    Snippet {
        text: js::join_spaces(&text),
        match_start: match_start - start + shift,
        match_end: match_end - start + shift,
    }
}

/// `findFirstMatch(text, needleLower)`: where the first match starts and ends.
///
/// A bug of the original's, kept: the place is the one in the lowercase text, which a letter such as İ makes
/// longer.
#[must_use]
pub fn find_first_match(text: &str, needle_lower: &str) -> Option<(usize, usize)> {
    let lower = text.to_lowercase();
    let start = js::length(&lower[..lower.find(needle_lower)?]);
    Some((start, start + js::length(needle_lower)))
}

/// The match in a title, or else in the description. Whether it is the title's.
fn match_in_either(title: &str, description: &str, needle_lower: &str) -> Option<(bool, Snippet)> {
    let snippet_of = |text: &str| {
        let (start, end) = find_first_match(text, needle_lower)?;
        Some(build_snippet(text, start, end))
    };
    snippet_of(title)
        .map(|snippet| (true, snippet))
        .or_else(|| Some((false, snippet_of(description)?)))
}

/// Takes the first hits there is room for, and puts the ones by title before the ones by description.
fn push_titles_first(
    found: impl Iterator<Item = (bool, SearchHit)>,
    room: &mut usize,
    hits: &mut Vec<SearchHit>,
) {
    let (by_title, by_description): (Vec<_>, Vec<_>) =
        found.take(*room).partition(|(in_title, _)| *in_title);
    *room -= by_title.len() + by_description.len();
    hits.extend(
        by_title
            .into_iter()
            .chain(by_description)
            .map(|(_, hit)| hit),
    );
}

struct TaskRow {
    id: String,
    display_id: Option<Number>,
    title: String,
    description: String,
    archived: bool,
}

impl TaskRow {
    const COLUMNS: &str = "id, display_id, title, description, archived_at";

    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            display_id: row.get::<_, Option<i64>>(1)?.map(Number::from),
            title: row.get(2)?,
            description: row.get(3)?,
            archived: row.get::<_, Option<String>>(4)?.is_some(),
        })
    }

    fn into_hit(
        self,
        project: &Project,
        field: SearchHitTaskSnippetField,
        snippet: Snippet,
    ) -> SearchHit {
        SearchHit::Task {
            project_id: project.id.clone(),
            project_name: project.name.clone(),
            snippet: snippet.text,
            match_start: snippet.match_start.into(),
            match_end: snippet.match_end.into(),
            task_id: self.id,
            // The schema allows none, and a hit does not. Every task the app made has one.
            display_id: self.display_id.unwrap_or_else(|| 0.into()),
            task_title: self.title,
            archived: self.archived,
            snippet_field: field,
        }
    }
}

/// The hits so far, and the room that is left.
struct Found {
    hits: Vec<SearchHit>,
    budget: Budget,
}

/// `readline`'s line ends. A `\r\n` is both.
const LINE_ENDS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

struct FromStart {
    file: Box<dyn OpenFile>,
    position: u64,
}

impl Read for FromStart {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes = self.file.read_at(self.position, buffer.len())?;
        buffer[..bytes.len()].copy_from_slice(&bytes);
        self.position += bytes.len() as u64;
        Ok(bytes.len())
    }
}

/// A link that leads back to itself, or a name that is too long.
fn is_a_path_that_leads_nowhere(error: &io::Error) -> bool {
    let error = DiskError::new(error, "access", "");
    error.is("ELOOP") || error.is("ENAMETOOLONG")
}

/// `searchEventsFile(filePath, needleLower, emit)`, until `emit` has enough. A file that is not there has none, and
/// neither has one that may not be read. Windows does not say so before the file is opened, and then it fails.
///
/// A bug of the original's, kept: it means to pass over a file that fails while it is read, and the error ends
/// the scan of the whole project.
fn search_events_file(
    (disk, platform): (&dyn Disk, Platform),
    path: &str,
    needle_lower: &str,
    mut emit: impl FnMut(&Map<String, Value>, Snippet) -> bool,
) -> io::Result<()> {
    let warn = |error: &io::Error| {
        tracing::warn!("[search:everything] events.jsonl stream error for {path}: {error}");
    };
    let file = match disk.open(path) {
        Ok(file) => file,
        Err(error) => {
            let is_passed_over = match error.kind() {
                // A network share that is out of reach is one of these. The search deletes nothing, so it passes it over.
                io::ErrorKind::NotFound => true,
                _ if is_not_found(&error) || is_not_a_directory(&error) => true,
                // `access` answers with these there too, and on Windows it only looks whether the file is there.
                io::ErrorKind::PermissionDenied => !platform.is_windows(),
                _ => !platform.is_windows() && is_a_path_that_leads_nowhere(&error),
            };
            if is_passed_over {
                return Ok(());
            }
            warn(&error);
            return Err(error);
        }
    };
    let mut reader = BufReader::with_capacity(64 * 1024, FromStart { file, position: 0 });
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if reader.read_until(b'\n', &mut bytes).inspect_err(warn)? == 0 {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&bytes);
        for line in text.split(LINE_ENDS).filter(|line| !line.is_empty()) {
            // `null`, a number or a list is no event.
            let Some(event) = parse_json_object(line) else {
                continue;
            };
            let field = |name| event.get(name).and_then(Value::as_str).unwrap_or_default();
            let haystack = match (field("tool"), field("detail")) {
                ("", only) | (only, "") => only.to_owned(),
                (tool, detail) => format!("{tool}: {detail}"),
            };
            if haystack.is_empty() {
                continue;
            }
            let Some((start, end)) = find_first_match(&haystack, needle_lower) else {
                continue;
            };
            if !emit(&event, build_snippet(&haystack, start, end)) {
                return Ok(());
            }
        }
    }
}

/// Why the events of a project could not be scanned.
#[derive(Debug, thiserror::Error)]
enum EventScanError {
    #[error(transparent)]
    Database(#[from] SearchError),
    #[error(transparent)]
    File(#[from] io::Error),
}

struct SessionRow {
    id: String,
    task_id: String,
    session_type: String,
}

impl SearchParts {
    fn rows<Item>(
        &self,
        project_id: &str,
        query: &str,
        read: impl FnMut(&Row<'_>) -> rusqlite::Result<Item>,
    ) -> Result<Vec<Item>, SearchError> {
        let connection = self.databases.project(project_id)?;
        let mut statement = connection.prepare_cached(query)?;
        Ok(statement.query_map([], read)?.collect::<Result<_, _>>()?)
    }

    /// `pushTaskHits(...)`
    fn push_task_hits(
        &self,
        project: &Project,
        needle_lower: &str,
        found: &mut Found,
    ) -> Result<(), SearchError> {
        if found.budget.task == 0 {
            return Ok(());
        }
        let columns = TaskRow::COLUMNS;
        let query = format!(
            "SELECT {columns} FROM tasks ORDER BY archived_at IS NOT NULL, display_id DESC"
        );
        let rows = self.rows(&project.id, &query, TaskRow::read)?;
        let matched = rows.into_iter().filter_map(|row| {
            let (in_title, snippet) = match_in_either(&row.title, &row.description, needle_lower)?;
            let field = if in_title {
                SearchHitTaskSnippetField::Title
            } else {
                SearchHitTaskSnippetField::Description
            };
            Some((in_title, row.into_hit(project, field, snippet)))
        });
        push_titles_first(matched, &mut found.budget.task, &mut found.hits);
        Ok(())
    }

    /// `pushTaskHitsByDisplayId(...)`: tasks on the board first, then the very number, then by number. Nothing
    /// is marked in the title.
    fn push_task_hits_by_display_id(
        &self,
        project: &Project,
        digits: &str,
        found: &mut Found,
    ) -> Result<(), SearchError> {
        if found.budget.task == 0 {
            return Ok(());
        }
        let query = format!("SELECT {} FROM tasks", TaskRow::COLUMNS);
        let mut rows = self.rows(&project.id, &query, TaskRow::read)?;
        rows.retain(|row| {
            row.display_id
                .is_some_and(|id| matches_ticket_prefix(id, digits))
        });
        let exact = digits.parse::<f64>().unwrap_or(f64::NAN);
        rows.sort_by(|first, second| {
            let number = |row: &TaskRow| row.display_id.map_or(f64::NAN, Number::get);
            let group = |row: &TaskRow| (row.archived, row.display_id.is_none_or(|id| id != exact));
            let by_number = number(first).total_cmp(&number(second));
            group(first).cmp(&group(second)).then(by_number)
        });
        rows.truncate(found.budget.task);
        found.budget.task -= rows.len();
        found.hits.extend(rows.into_iter().map(|row| {
            let snippet = build_snippet(&row.title, 0, 0);
            row.into_hit(project, SearchHitTaskSnippetField::Title, snippet)
        }));
        Ok(())
    }

    /// `pushBacklogHits(...)`
    fn push_backlog_hits(
        &self,
        project: &Project,
        needle_lower: &str,
        found: &mut Found,
    ) -> Result<(), SearchError> {
        if found.budget.backlog == 0 {
            return Ok(());
        }
        let query = "SELECT id, title, description FROM backlog_tasks ORDER BY position ASC";
        let read = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
        let rows: Vec<(String, String, String)> = self.rows(&project.id, query, read)?;
        let matched = rows.into_iter().filter_map(|(id, title, description)| {
            let (in_title, snippet) = match_in_either(&title, &description, needle_lower)?;
            let hit = SearchHit::Backlog {
                project_id: project.id.clone(),
                project_name: project.name.clone(),
                snippet: snippet.text,
                match_start: snippet.match_start.into(),
                match_end: snippet.match_end.into(),
                backlog_id: id,
                backlog_title: title,
                snippet_field: if in_title {
                    SearchHitBacklogSnippetField::Title
                } else {
                    SearchHitBacklogSnippetField::Description
                },
            };
            Some((in_title, hit))
        });
        push_titles_first(matched, &mut found.budget.backlog, &mut found.hits);
        Ok(())
    }

    /// `pushProjectHits(...)`: by the name, or else by the folder, which for a remote project is its host's.
    fn push_project_hits(&self, projects: &[Project], needle_lower: &str, found: &mut Found) {
        for project in projects {
            if found.budget.project == 0 {
                return;
            }
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            let paths = (self.agent_paths_of)(&project.path, remote);
            let folder = paths.project_folder();
            let Some((_, snippet)) = match_in_either(&project.name, folder, needle_lower) else {
                continue;
            };
            found.hits.push(SearchHit::Project {
                project_id: project.id.clone(),
                project_name: project.name.clone(),
                snippet: snippet.text,
                match_start: snippet.match_start.into(),
                match_end: snippet.match_end.into(),
                project_path: folder.to_owned(),
                location: paths.location(),
            });
            found.budget.project -= 1;
        }
    }

    /// `pushSessionEventHits(...)`: the sessions of the project one after the other, the newest first.
    ///
    /// Kept from the original: projects that are scanned at once can each add one hit after the room is gone.
    fn push_session_event_hits(
        &self,
        project: &Project,
        needle_lower: &str,
        found: &Mutex<Found>,
    ) -> Result<(), EventScanError> {
        let has_room = || lock(found).budget.session_event > 0;
        if !has_room() {
            return Ok(());
        }
        let query = "SELECT id, task_id, session_type FROM sessions ORDER BY started_at DESC";
        let sessions = self.rows(&project.id, query, |row| {
            Ok(SessionRow {
                id: row.get(0)?,
                task_id: row.get(1)?,
                session_type: row.get(2)?,
            })
        })?;
        if sessions.is_empty() {
            return Ok(());
        }
        let read = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?));
        let titles = self.rows(&project.id, "SELECT id, title FROM tasks", read)?;
        let titles: HashMap<String, String> = titles.into_iter().collect();
        for session in sessions {
            if !has_room() {
                return Ok(());
            }
            let folder =
                self.platform
                    .join(&[&project.path, ".kangentic", "sessions", &session.id]);
            let agent_name = (self.agent_name_of)(&session.session_type);
            let agent_name = agent_name.unwrap_or(session.session_type);
            let task_title = titles.get(&session.task_id);
            let task_title = task_title.map_or("(unknown task)", String::as_str);
            let path = (self.events_path_of)(&folder);
            search_events_file(
                (&*self.disk, self.platform),
                &path,
                needle_lower,
                |event, snippet| {
                    // Every event the app writes has a time and a type.
                    let time = event.get("ts").and_then(Value::as_f64).unwrap_or_default();
                    let time = Number::new(time);
                    let kind = event
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let mut found = lock(found);
                    found.hits.push(SearchHit::SessionEvent {
                        project_id: project.id.clone(),
                        project_name: project.name.clone(),
                        snippet: snippet.text,
                        match_start: snippet.match_start.into(),
                        match_end: snippet.match_end.into(),
                        task_id: session.task_id.clone(),
                        task_title: task_title.to_owned(),
                        session_id: session.id.clone(),
                        agent_name: agent_name.clone(),
                        event_ts: time,
                        event_key: format!("{}-{time}", session.id),
                        event_type: kind.to_owned(),
                    });
                    found.budget.session_event = found.budget.session_event.saturating_sub(1);
                    found.budget.session_event > 0
                },
            )?;
        }
        Ok(())
    }

    /// `liveSessionIdsFor(projectId)`: the sessions whose agent runs or waits to. None when the database cannot
    /// be read, and then a hit opens the history.
    fn live_session_ids(&self, project_id: &str) -> HashSet<String> {
        let query = "SELECT id FROM sessions WHERE status IN ('running', 'queued')";
        let ids = self.rows(project_id, query, |row| row.get(0));
        ids.unwrap_or_default().into_iter().collect()
    }

    async fn scan_events(
        &self,
        project: &Arc<Vec<Project>>,
        index: usize,
        needle_lower: &Arc<str>,
        found: &Arc<Mutex<Found>>,
    ) {
        let (parts, projects) = (self.clone(), Arc::clone(project));
        let (needle, found) = (Arc::clone(needle_lower), Arc::clone(found));
        blocking(move || {
            let project = &projects[index];
            if let Err(error) = parts.push_session_event_hits(project, &needle, &found) {
                tracing::warn!(
                    "[search:everything] event scan failed for project {}: {error}",
                    project.id
                );
            }
        })
        .await;
    }

    async fn scan_conversations(
        &self,
        conversations: ConversationSearch,
        query: String,
        projects: Vec<Project>,
        found: &Arc<Mutex<Found>>,
    ) {
        let request = ConversationSearchRequest {
            query,
            projects,
            limit: PER_KIND_CAP.conversation,
            task_id: conversations.task_id,
            embed_wait_ms: conversations.embed_wait_ms.unwrap_or(EMBED_WAIT_MS),
        };
        let answer = match (conversations.search)(request).await {
            Ok(answer) => answer,
            Err(error) => {
                tracing::warn!("[search:everything] conversation scan failed: {error}");
                return;
            }
        };
        let (parts, found) = (self.clone(), Arc::clone(found));
        blocking(move || {
            let mut live: HashMap<String, HashSet<String>> = HashMap::new();
            let hits = answer.into_iter().map(|hit| {
                let live = live
                    .entry(hit.project_id.clone())
                    .or_insert_with(|| parts.live_session_ids(&hit.project_id));
                let is_active = live.contains(&hit.session_id);
                to_conversation_search_hit(hit, is_active)
            });
            // All at once, so that no event gets in between.
            let hits: Vec<SearchHit> = hits.collect();
            lock(&found).hits.extend(hits);
        })
        .await;
    }

    /// `runSearchEverything(input)`: the hits project by project, and in each the ones by title first. `#123`
    /// finds only tasks, by their number.
    ///
    /// # Errors
    /// When the tasks or the backlog of a project cannot be read. Events and conversations that cannot be are
    /// only missing.
    pub async fn run_search_everything(
        &self,
        input: SearchEverythingInput,
    ) -> Result<Vec<SearchHit>, SearchError> {
        let query = js::trim(&input.query).to_owned();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Found {
            hits: Vec::new(),
            budget: PER_KIND_CAP,
        };
        let projects = Arc::new(input.projects);
        let (parts, searched) = (self.clone(), Arc::clone(&projects));
        if let Some(digits) = parse_ticket_query(&query).map(str::to_owned) {
            return blocking(move || {
                for project in &*searched {
                    parts.push_task_hits_by_display_id(project, &digits, &mut found)?;
                }
                Ok(found.hits)
            })
            .await;
        }

        let needle_lower: Arc<str> = query.to_lowercase().into();
        let needle = Arc::clone(&needle_lower);
        let findable = input.projects_for_project_hits;
        let includes_projects = input.include_project_hits;
        // This also opens every database before the scans below want them at once.
        let found = blocking(move || {
            if includes_projects {
                let findable = findable.as_ref().unwrap_or(&searched);
                parts.push_project_hits(findable, &needle, &mut found);
            }
            for project in &*searched {
                parts.push_task_hits(project, &needle, &mut found)?;
                parts.push_backlog_hits(project, &needle, &mut found)?;
            }
            Ok::<_, SearchError>(found)
        })
        .await?;

        let found = Arc::new(Mutex::new(found));
        let events = (0..projects.len())
            .map(|index| self.scan_events(&projects, index, &needle_lower, &found));
        let conversations = async {
            if let Some(conversations) = input.conversation_search {
                let projects = projects.to_vec();
                self.scan_conversations(conversations, query, projects, &found)
                    .await;
            }
        };
        tokio::join!(join_all(events), conversations);
        let hits = std::mem::take(&mut lock(&found).hits);
        Ok(hits)
    }
}

#[cfg(test)]
#[path = "../search_core_tests.rs"]
mod tests;
