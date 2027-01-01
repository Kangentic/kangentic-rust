//! A copy of the conversations another install has in its search index, for a graph of a real size.
//!
//! The original copies from the app its owner uses every day, and only reads there. The port may not even open
//! that one, so it takes the folder to read from, and refuses it when it is the daily app's.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::paths::{is_same_path, to_forward_slash};
use kangentic_database::write_transaction;
use kangentic_db_repositories::{
    AppliedSettings, SessionMetricsInput, SessionRepository, SwimlaneRepository, TaskRepository,
    parse_string_list,
};
use kangentic_run_guard::RunGuard;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    DevSeedKnowledgeGraphRealOptions, DevSeedKnowledgeGraphRealOutcome,
    DevSeedKnowledgeGraphRealResult, DevSeedKnowledgeGraphRealUnavailable, Number, SwimlaneRole,
};
use rusqlite::types::Value as Cell;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::vectors::{EMBEDDING_BACKLOG_CHUNKS, pending_chunk_counts};
use super::{
    CurrentProject, EndedSession, MirrorDocument, MirrorIndex, RealApp, SeedError, Seeds,
    create_task, refused, whole, with_role,
};
use crate::app_data::AppData;
use crate::blocking;
use crate::loose::number_of;

const WORKTREE_MARKER: &str = "/.kangentic/worktrees/";
/// Every conversation.
const DOCUMENT_LIMIT: f64 = -1.0;
const NO_VECTORS: &str =
    "The real project has no embedded index to mirror (semantic search may never have run there)";

/// Why there is no copy: nothing to copy from, which the button shows, or a failure.
#[derive(Debug)]
enum Stop {
    Unavailable(String),
    Failed(SeedError),
}

impl<E: Into<SeedError>> From<E> for Stop {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

/// The work that blocks, and all it needs.
struct Mirroring {
    app: AppData,
    files: Arc<dyn Files>,
    platform: Platform,
    real_app: Option<RealApp>,
    options: DevSeedKnowledgeGraphRealOptions,
    project: CurrentProject,
    now: String,
}

struct Mirrored {
    mirror: MirrorIndex,
    tasks: usize,
}

impl Seeds {
    /// The handler of `DEV_SEED_KNOWLEDGE_GRAPH_REAL`: copies into the project on screen, and builds its map.
    ///
    /// # Errors
    /// When no project is open, it has no To Do column, or a database or the index fails.
    pub async fn knowledge_graph_from_real_index(
        &self,
        options: DevSeedKnowledgeGraphRealOptions,
    ) -> Result<DevSeedKnowledgeGraphRealOutcome, SeedError> {
        let project = (self.parts.app.current_project())
            .ok_or_else(|| refused("Open a project first to mirror the real index"))?;
        let parts = self.parts.clones.parts();
        let mirroring = Mirroring {
            app: parts.app.clone(),
            files: Arc::clone(&parts.files),
            platform: parts.git.platform,
            real_app: self.parts.real_app.clone(),
            options,
            project,
            now: self.now(),
        };
        let Mirrored { mirror, tasks } = match blocking(move || mirroring.run()).await {
            Ok(mirrored) => mirrored,
            Err(Stop::Failed(error)) => return Err(error),
            Err(Stop::Unavailable(unavailable)) => {
                let answer = DevSeedKnowledgeGraphRealUnavailable { unavailable };
                return Ok(
                    DevSeedKnowledgeGraphRealOutcome::DevSeedKnowledgeGraphRealUnavailable(answer),
                );
            }
        };
        let (documents, model_tag) = (mirror.documents.len(), mirror.model_tag.clone());
        let (source_project, dimensions) = (mirror.source_name.clone(), mirror.dimensions);
        let index = &self.parts.index;
        let copied = index.mirror_index(mirror).await?;
        // The project on screen by now, as in the original.
        if let Some(CurrentProject { id, .. }) = self.parts.app.current_project() {
            index.build_graph_now(&id).await?;
            index.sweep_tasks(&id).await?;
            index.mark_dirty(&id);
            // The commits of the clone are not those of the project the conversations are about.
            index.purge_commits(&id).await?;
            index.refresh_records(&id);
        }
        let answer = DevSeedKnowledgeGraphRealResult {
            source_project,
            documents: documents.into(),
            chunks: copied.chunks.into(),
            tasks: tasks.into(),
            dimensions,
            model_tag,
            pending_chunks: copied.pending_chunks.into(),
        };
        Ok(DevSeedKnowledgeGraphRealOutcome::DevSeedKnowledgeGraphRealResult(answer))
    }
}

struct SourceProject {
    name: String,
    database: String,
}

/// Only reads, and never makes a file.
fn open_source(path: &str) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

impl Mirroring {
    fn run(&self) -> Result<Mirrored, Stop> {
        let selector =
            (self.options.source_project.as_deref()).filter(|selector| !selector.is_empty());
        let source = self.source_project(selector)?.ok_or_else(|| {
            Stop::Unavailable(selector.map_or_else(
                || "No real parent project for this preview in the real index.db".to_owned(),
                |selector| {
                    format!("No real project matches \"{selector}\" (by id or name) in the real index.db")
                },
            ))
        })?;
        self.copy(&source, &open_source(&source.database)?)
    }

    /// `resolveSourceProject(selector)`: by id or name, or the project this checkout belongs to.
    fn source_project(&self, selector: Option<&str>) -> Result<Option<SourceProject>, Stop> {
        let Some(real_app) = &self.real_app else {
            return Ok(None);
        };
        RunGuard::new(Path::new(&real_app.data_folder))?;
        let path = |parts: &[&str]| {
            self.platform
                .join(&[&[real_app.data_folder.as_str()], parts].concat())
        };
        let global = path(&["index.db"]);
        if !self.files.exists(&global) {
            return Ok(None);
        }
        let global = open_source(&global)?;
        let mut projects = global.prepare("SELECT id, name, path FROM projects")?;
        let projects = projects.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        let projects = projects.collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;

        let wanted = selector.map(|selector| js::trim(selector).to_lowercase());
        let found = match wanted.filter(|wanted| !wanted.is_empty()) {
            Some(wanted) => projects.into_iter().find(|(id, name, _)| {
                Some(id.as_str()) == selector || name.to_lowercase() == wanted
            }),
            None => {
                let here = to_forward_slash(&self.platform.resolve(&[&real_app.working_folder]));
                let root = here
                    .split_once(WORKTREE_MARKER)
                    .map_or(&*here, |(root, _)| root);
                (projects.into_iter()).find(|(_, _, path)| is_same_path(path, root, self.platform))
            }
        };
        let source = found.map(|(id, name, _)| SourceProject {
            name,
            database: path(&["projects", &format!("{id}.db")]),
        });
        Ok(source.filter(|source| self.files.exists(&source.database)))
    }

    /// Copies the board, and answers what the worker copies from the index.
    fn copy(&self, project: &SourceProject, source: &Connection) -> Result<Mirrored, Stop> {
        let index = read_index(source, self.options.document_limit)?;
        let chunk_counts: Vec<usize> = index
            .documents
            .iter()
            .map(|document| document.chunks)
            .collect();
        let backlog = (self.options.embedding_backlog).map_or(EMBEDDING_BACKLOG_CHUNKS, whole);
        let pending = pending_chunk_counts(&chunk_counts, backlog);
        let tasks = read_tasks(source)?;
        let sessions = SourceSessions::read(source)?;

        let target = self.app.databases.project(&self.project.id)?;
        let stamps = &*self.app.stamps;
        let lanes = SwimlaneRepository::new(&target, stamps).list_home()?;
        let todo = with_role(&lanes, SwimlaneRole::Todo)
            .ok_or_else(|| refused("No To Do column to hang mirrored conversations off"))?;
        let mut board = Board {
            mirroring: self,
            source: &tasks,
            tasks: TaskRepository::new(&target, stamps),
            sessions: SessionRepository::new(&target, stamps),
            todo: &todo.id,
            done: with_role(&lanes, SwimlaneRole::Done).map(|lane| lane.id.as_str()),
            made: IndexMap::new(),
        };
        let mut documents = Vec::with_capacity(index.documents.len());
        for (document, pending) in index.documents.into_iter().zip(pending) {
            let task_id = board.task(document.task_id.as_deref())?;
            let session = document.session_id.and_then(|id| sessions.by_id.get(&id));
            let session_id = board.session(&task_id, session, Some(&document.doc_id))?;
            documents.push(MirrorDocument {
                doc_id: document.doc_id,
                preview_session_id: session_id,
                preview_task_id: task_id,
                pending,
            });
        }
        // The rest of the board, whose sessions have no conversation in the index.
        for id in tasks.keys() {
            if board.made.contains_key(&Some(id.clone())) {
                continue;
            }
            let task_id = board.task(Some(id))?;
            for session in sessions.by_task.get(id).into_iter().flatten() {
                board.session(&task_id, Some(session), None)?;
            }
        }
        let made = board.made;
        copy_task_facts(source, &target, &made)?;
        restamp_tickets(&target, &tasks, &made)?;
        Ok(Mirrored {
            tasks: made.len(),
            mirror: MirrorIndex {
                project_id: self.project.id.clone(),
                source_database: project.database.clone(),
                source_name: project.name.clone(),
                dimensions: index.dimensions,
                model_tag: index.model_tag,
                documents,
            },
        })
    }
}

struct SourceDocument {
    doc_id: String,
    session_id: Option<String>,
    task_id: Option<String>,
    chunks: usize,
}

struct SourceIndex {
    dimensions: Number,
    model_tag: String,
    /// The newest first.
    documents: Vec<SourceDocument>,
}

fn read_index(source: &Connection, limit: Option<Number>) -> Result<SourceIndex, Stop> {
    let dimensions: Option<String> = source
        .query_row(
            "SELECT value FROM memory_meta WHERE key = 'vec_dims'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let dimensions = dimensions.map(|text| number_of(&text));
    let has_vectors = source
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name IN ('memory_chunks_vec', 'memory_vec_conversation')")?
        .exists([])?;
    let dimensions = dimensions
        .filter(|dimensions| has_vectors && *dimensions != 0.0 && !dimensions.is_nan())
        .map(Number::new)
        .ok_or_else(|| Stop::Unavailable(NO_VECTORS.to_owned()))?;
    let model_tag: Option<String> = source
        .query_row(
            "SELECT embedded_model AS tag FROM memory_chunks
             WHERE embedded_model IS NOT NULL AND corpus = 'conversation'
             GROUP BY embedded_model ORDER BY COUNT(*) DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let mut documents = source.prepare(
        "SELECT c.doc_id AS docId,
                MAX(c.session_id) AS sessionId,
                MAX(c.task_id) AS taskId,
                COUNT(*) AS chunkCount
         FROM memory_chunks c
         WHERE c.corpus = 'conversation' AND c.embedded_model IS NOT NULL
         GROUP BY c.doc_id
         ORDER BY COALESCE(MAX(c.ts_end), 0) DESC
         LIMIT ?",
    )?;
    let limit = limit.map_or(DOCUMENT_LIMIT, Number::get);
    let documents = documents.query_map([limit], |row| {
        Ok(SourceDocument {
            doc_id: row.get(0)?,
            session_id: row.get(1)?,
            task_id: row.get(2)?,
            chunks: usize::try_from(row.get::<_, i64>(3)?).unwrap_or_default(),
        })
    })?;
    let documents = documents.collect::<rusqlite::Result<Vec<_>>>()?;
    if documents.is_empty() {
        let text = "The real project has no embedded conversations to mirror";
        return Err(Stop::Unavailable(text.to_owned()));
    }
    Ok(SourceIndex {
        dimensions,
        model_tag: model_tag.unwrap_or_else(|| format!("mirrored@{dimensions}")),
        documents,
    })
}

struct SourceTask {
    title: String,
    description: String,
    labels: Vec<String>,
    is_archived: bool,
    is_done: bool,
    display_id: Option<i64>,
}

fn read_tasks(source: &Connection) -> rusqlite::Result<IndexMap<String, SourceTask>> {
    let mut tasks = source.prepare(
        "SELECT t.id, t.title, t.description, t.labels, t.archived_at AS archivedAt, t.display_id AS displayId, w.role AS laneRole
         FROM tasks t LEFT JOIN swimlanes w ON w.id = t.swimlane_id",
    )?;
    let tasks = tasks.query_map([], |row| {
        let task = SourceTask {
            title: row.get(1)?,
            description: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            labels: parse_string_list(row.get::<_, Option<String>>(3)?.as_deref()),
            is_archived: row.get::<_, Option<String>>(4)?.is_some(),
            display_id: row.get(5)?,
            is_done: row.get::<_, Option<String>>(6)?.as_deref() == Some("done"),
        };
        Ok((row.get(0)?, task))
    })?;
    tasks.collect()
}

#[derive(Clone)]
struct SourceSession {
    session_type: String,
    model: Option<String>,
    effort: Option<String>,
    cost_usd: Option<f64>,
    duration_ms: Option<f64>,
    input_tokens: Option<f64>,
    output_tokens: Option<f64>,
    tool_calls: Option<f64>,
}

struct SourceSessions {
    by_id: HashMap<String, SourceSession>,
    by_task: HashMap<String, Vec<SourceSession>>,
}

impl SourceSessions {
    fn read(source: &Connection) -> rusqlite::Result<Self> {
        let mut rows = source.prepare(
            "SELECT id, task_id, session_type, applied_model, model_display_name, applied_effort,
                    total_cost_usd, total_duration_ms, total_input_tokens, total_output_tokens,
                    tool_call_count
             FROM sessions",
        )?;
        let rows = rows.query_map([], |row| {
            let applied: Option<String> = row.get(3)?;
            let session = SourceSession {
                session_type: row.get(2)?,
                model: applied.map_or_else(|| row.get(4), |model| Ok(Some(model)))?,
                effort: row.get(5)?,
                cost_usd: row.get(6)?,
                duration_ms: row.get(7)?,
                input_tokens: row.get(8)?,
                output_tokens: row.get(9)?,
                tool_calls: row.get(10)?,
            };
            Ok((row.get(0)?, row.get(1)?, session))
        })?;
        let mut sessions = Self {
            by_id: HashMap::new(),
            by_task: HashMap::new(),
        };
        for row in rows {
            let (id, task_id, session): (String, Option<String>, SourceSession) = row?;
            if let Some(task_id) = task_id.filter(|id| !id.is_empty()) {
                let of_task = sessions.by_task.entry(task_id).or_default();
                of_task.push(session.clone());
            }
            sessions.by_id.insert(id, session);
        }
        Ok(sessions)
    }
}

/// The board of the preview, as far as it was copied.
struct Board<'a> {
    mirroring: &'a Mirroring,
    source: &'a IndexMap<String, SourceTask>,
    tasks: TaskRepository<'a>,
    sessions: SessionRepository<'a>,
    todo: &'a str,
    done: Option<&'a str>,
    /// The task here of each task there. `None` is the one for conversations that have no task.
    made: IndexMap<Option<String>, String>,
}

impl Board<'_> {
    fn task(&mut self, source_id: Option<&str>) -> Result<String, SeedError> {
        let key = source_id.map(str::to_owned);
        if let Some(made) = self.made.get(&key) {
            return Ok(made.clone());
        }
        let source = source_id.and_then(|id| self.source.get(id));
        let fallback = match source_id {
            Some(id) if !id.is_empty() => "Untitled task",
            _ => "Conversations with no task",
        };
        let title = source.map_or(fallback, |source| &source.title);
        let description = source.map(|source| source.description.as_str());
        let description = (description.filter(|text| !text.is_empty()))
            .unwrap_or("Mirrored from the real conversation index by the Test Harness.");
        let done = self
            .done
            .filter(|_| source.is_some_and(|source| source.is_done));
        let labels = source.map_or(&[][..], |source| &source.labels);
        let lane = done.unwrap_or(self.todo);
        let created = create_task(&self.tasks, title, description, lane, Some(labels))?;
        if source.is_some_and(|source| source.is_archived) {
            self.tasks.archive(&created.id)?;
        }
        self.made.insert(key, created.id.clone());
        Ok(created.id)
    }

    fn session(
        &self,
        task_id: &str,
        source: Option<&SourceSession>,
        agent_session_id: Option<&str>,
    ) -> Result<String, SeedError> {
        let id = self.mirroring.app.stamps.new_id();
        let session = EndedSession {
            id: id.clone(),
            task_id,
            session_type: source.map_or("claude_agent", |source| &source.session_type),
            agent_session_id,
            cwd: &self.mirroring.project.path,
            now: &self.mirroring.now,
        };
        self.sessions.insert(session.input())?;
        let Some(source) = source else {
            return Ok(id);
        };
        let is_set = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
        if is_set(&source.model) || is_set(&source.effort) {
            let applied = AppliedSettings {
                model: Some(source.model.as_deref()),
                effort: Some(source.effort.as_deref()),
            };
            self.sessions.update_applied_settings(&id, applied)?;
        }
        if source.cost_usd.is_some() || source.duration_ms.is_some() {
            let or_zero = |value: Option<f64>| Some(Number::new(value.unwrap_or_default()));
            let metrics = SessionMetricsInput {
                total_cost_usd: or_zero(source.cost_usd),
                total_input_tokens: or_zero(source.input_tokens),
                total_output_tokens: or_zero(source.output_tokens),
                model_id: None,
                model_display_name: source.model.clone(),
                total_duration_ms: source.duration_ms.map(Number::new),
                tool_call_count: or_zero(source.tool_calls),
                tool_breakdown: None,
                compaction_count: Number::ZERO,
                used_percentage: None,
            };
            self.sessions.update_metrics(&id, &metrics)?;
        }
        Ok(id)
    }
}

/// The lines each task changed, all on its first session, and its pull request.
fn copy_task_facts(
    source: &Connection,
    target: &Connection,
    made: &IndexMap<Option<String>, String>,
) -> rusqlite::Result<()> {
    let mut churn = source.prepare(
        "SELECT task_id AS taskId, SUM(lines_added) AS linesAdded,
                SUM(lines_removed) AS linesRemoved, MAX(files_changed) AS filesChanged
         FROM sessions WHERE task_id IS NOT NULL GROUP BY task_id",
    )?;
    let churn = churn.query_map([], |row| {
        Ok((Some(row.get(0)?), [row.get(1)?, row.get(2)?, row.get(3)?]))
    })?;
    let churn = churn.collect::<rusqlite::Result<Vec<(Option<String>, [Cell; 3])>>>()?;
    let mut pull_requests = source.prepare(
        "SELECT id, pr_number AS prNumber, pr_state AS prState FROM tasks WHERE pr_number IS NOT NULL",
    )?;
    let pull_requests =
        pull_requests.query_map([], |row| Ok((Some(row.get(0)?), row.get(1)?, row.get(2)?)))?;
    let pull_requests =
        pull_requests.collect::<rusqlite::Result<Vec<(Option<String>, Cell, Cell)>>>()?;

    write_transaction(target, |target| {
        let mut write_churn = target.prepare(
            "UPDATE sessions SET lines_added = ?, lines_removed = ?, files_changed = ?
             WHERE id = (SELECT id FROM sessions WHERE task_id = ? ORDER BY started_at LIMIT 1)",
        )?;
        let mut write_pull_request =
            target.prepare("UPDATE tasks SET pr_number = ?, pr_state = ? WHERE id = ?")?;
        for (task, [added, removed, files]) in &churn {
            let is_empty = [added, removed, files]
                .into_iter()
                .all(|cell| *cell == Cell::Null);
            if let Some(task) = made.get(task).filter(|_| !is_empty) {
                write_churn.execute(params![added, removed, files, task])?;
            }
        }
        for (task, number, state) in &pull_requests {
            if let Some(task) = made.get(task) {
                write_pull_request.execute(params![number, state, task])?;
            }
        }
        Ok(())
    })
}

/// Gives each task the number it has there. A task that has none comes after them.
fn restamp_tickets(
    target: &Connection,
    tasks: &IndexMap<String, SourceTask>,
    made: &IndexMap<Option<String>, String>,
) -> rusqlite::Result<()> {
    write_transaction(target, |target| {
        // Out of the way first, because two tasks may not have one number even for a moment.
        target.execute(
            "UPDATE tasks SET display_id = -display_id WHERE display_id > 0",
            [],
        )?;
        let mut set_ticket = target.prepare("UPDATE tasks SET display_id = ? WHERE id = ?")?;
        let mut highest = 0;
        for (source_id, task) in made {
            let source = source_id.as_ref().and_then(|id| tasks.get(id));
            let Some(display_id) = source.and_then(|source| source.display_id) else {
                continue;
            };
            set_ticket.execute(params![display_id, task])?;
            highest = highest.max(display_id);
        }
        let mut rest =
            target.prepare("SELECT id FROM tasks WHERE display_id < 0 ORDER BY display_id DESC")?;
        let rest = rest.query_map([], |row| row.get(0))?;
        for task in rest.collect::<rusqlite::Result<Vec<String>>>()? {
            highest += 1;
            set_ticket.execute(params![highest, task])?;
        }
        target.execute(
            "INSERT INTO project_meta (key, value) VALUES ('display_id_high_water', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [highest.to_string()],
        )?;
        Ok(())
    })
}
