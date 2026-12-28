//! The backlog (`backlog-repository.ts`).

use indexmap::IndexSet;
use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_shared_domain::issue_links::{
    IssueLinkServers, parse_issue_link, to_task_issue_link,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BacklogTask, BacklogTaskCreateInput, BacklogTaskUpdateInput, Number, TaskIssueLink,
};
use rusqlite::{Connection, params, params_from_iter};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{RepositoryError, Result, as_json, refused};
use crate::issue_links::{IssueLinkOwner, IssueLinkRepository};
use crate::js::parse_json;
use crate::labels::{Labelled, delete_label, remap_priorities, rename_label};
use crate::sql::{
    Row, all, at, column, column_of_all, first, from_row, number_positions, places, run,
};

/// How many ids one query asks for, because `SQLite` limits how many values a statement takes.
const EXTERNAL_ID_QUERY_CHUNK: usize = 400;

/// Where a task was imported from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExternalOrigin {
    pub external_id: Option<String>,
    pub external_source: Option<String>,
    pub external_url: Option<String>,
    pub external_repository: Option<String>,
}

fn read(row: &Row<'_>) -> rusqlite::Result<BacklogTask> {
    let labels: String = column(row, "labels")?;
    let metadata: Option<String> = column(row, "external_metadata")?;
    from_row!(row => BacklogTask {
        id, title, description, priority, position, assignee, due_date, item_type, external_id,
        external_source, external_url, sync_status, attachment_count, created_at, updated_at;
        labels: parse_json(&labels).unwrap_or_default(),
        external_repository: Some(column(row, "external_repository")?),
        external_metadata: metadata.and_then(|text| parse_json(&text).ok()),
    })
}

pub struct BacklogRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> BacklogRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self) -> Result<Vec<BacklogTask>> {
        let sql = "SELECT * FROM backlog_tasks ORDER BY position ASC";
        Ok(all(self.connection, sql, [], read)?)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<BacklogTask>> {
        let sql = "SELECT * FROM backlog_tasks WHERE id = ?";
        Ok(first(self.connection, sql, [id], read)?)
    }

    /// Adds a backlog task last. With no links given, the address it was imported from becomes one.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn create(
        &self,
        input: BacklogTaskCreateInput,
        issue_link_servers: &IssueLinkServers,
    ) -> Result<BacklogTask> {
        write_transaction(self.connection, |connection| {
            let now = self.stamps.now();
            let id = self.stamps.new_id();
            let sql = "SELECT COALESCE(MAX(position), -1) + 1 FROM backlog_tasks";
            let position: Option<Number> = first(connection, sql, [], |row| at(row, 0))?;
            let imported = input
                .external_url
                .as_deref()
                .and_then(|url| parse_issue_link(url, issue_link_servers, parse_artifact_url))
                .map(|link| to_task_issue_link(link, Some(input.title.clone())));
            let issue_links = input
                .issue_links
                .unwrap_or_else(|| imported.into_iter().collect());
            let task = BacklogTask {
                id,
                title: input.title,
                description: input.description.unwrap_or_default(),
                priority: input.priority.unwrap_or(Number::ZERO),
                labels: input.labels.unwrap_or_default(),
                position: position.unwrap_or(Number::ZERO),
                assignee: input.assignee,
                due_date: input.due_date,
                item_type: input.item_type,
                external_id: input.external_id,
                external_source: input.external_source,
                external_url: input.external_url,
                external_repository: Some(input.external_repository),
                sync_status: input.sync_status,
                external_metadata: input.external_metadata,
                attachment_count: Number::ZERO,
                created_at: now.clone(),
                updated_at: now,
            };
            let metadata = task.external_metadata.as_ref().map(|metadata| {
                js::stringify(&Value::Object(metadata.clone().into_iter().collect()))
            });
            run(
                connection,
                "INSERT INTO backlog_tasks (id, title, description, priority, labels, position, assignee, due_date, item_type, external_id, external_source, external_url, external_repository, sync_status, external_metadata, attachment_count, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?)",
                params![
                    task.id,
                    task.title,
                    task.description,
                    task.priority.get(),
                    as_json(&task.labels)?,
                    task.position.get(),
                    task.assignee,
                    task.due_date,
                    task.item_type,
                    task.external_id,
                    task.external_source,
                    task.external_url,
                    task.external_repository.as_ref().and_then(Option::as_ref),
                    task.sync_status,
                    metadata,
                    task.created_at,
                    task.updated_at,
                ],
            )?;
            if !issue_links.is_empty() {
                self.links()
                    .add(IssueLinkOwner::BacklogTask(&task.id), &issue_links)?;
            }
            Ok::<_, RepositoryError>(task)
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_issue_links(&self, id: &str) -> Result<Vec<TaskIssueLink>> {
        self.links().list(IssueLinkOwner::BacklogTask(id))
    }

    /// # Errors
    /// When there is no such backlog task, or `SQLite` fails.
    pub fn update(&self, input: BacklogTaskUpdateInput) -> Result<BacklogTask> {
        let Some(mut task) = self.get_by_id(&input.id)? else {
            return refused(format!("Backlog task {} not found", input.id));
        };
        task.title = input.title.unwrap_or(task.title);
        task.description = input.description.unwrap_or(task.description);
        task.priority = input.priority.unwrap_or(task.priority);
        task.labels = input.labels.unwrap_or(task.labels);
        task.updated_at = self.stamps.now();
        run(
            self.connection,
            "UPDATE backlog_tasks SET title = ?, description = ?, priority = ?, labels = ?, updated_at = ? WHERE id = ?",
            (
                &task.title,
                &task.description,
                task.priority.get(),
                as_json(&task.labels)?,
                &task.updated_at,
                &task.id,
            ),
        )?;
        Ok(task)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn delete(&self, id: &str) -> Result<()> {
        let Some(task) = self.get_by_id(id)? else {
            return Ok(());
        };
        write_transaction(self.connection, |connection| {
            delete_with_links(connection, id)?;
            let sql = "UPDATE backlog_tasks SET position = position - 1 WHERE position > ?";
            run(connection, sql, [task.position.get()])?;
            Ok(())
        })
    }

    /// Numbers the backlog in the order of `ids`. The one that was dragged counts as changed now.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn reorder(&self, ids: &[String], moved_id: Option<&str>) -> Result<()> {
        write_transaction(self.connection, |connection| {
            number_positions(connection, "backlog_tasks", ids)?;
            if let Some(moved_id) = moved_id.filter(|moved| ids.iter().any(|id| id == moved)) {
                let sql = "UPDATE backlog_tasks SET updated_at = ? WHERE id = ?";
                run(connection, sql, [&self.stamps.now(), moved_id])?;
            }
            Ok(())
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn bulk_delete(&self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        write_transaction(self.connection, |connection| {
            for id in ids {
                delete_with_links(connection, id)?;
            }
            let sql = "SELECT id FROM backlog_tasks ORDER BY position ASC";
            let left: Vec<String> = column_of_all(connection, sql, [])?;
            Ok(number_positions(connection, "backlog_tasks", &left)?)
        })
    }

    /// Answers how many backlog tasks had the label.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn rename_label(&self, old_name: &str, new_name: &str) -> Result<usize> {
        let now = self.stamps.now();
        rename_label(
            self.connection,
            Labelled::BacklogTasks,
            old_name,
            new_name,
            &now,
        )
    }

    /// Answers how many backlog tasks had the label.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_label(&self, name: &str) -> Result<usize> {
        delete_label(
            self.connection,
            Labelled::BacklogTasks,
            name,
            &self.stamps.now(),
        )
    }

    /// Gives each backlog task the level `new_level` has for its own. Answers how many changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remap_priorities(&self, new_level: impl Fn(Number) -> Option<Number>) -> Result<usize> {
        let now = self.stamps.now();
        remap_priorities(self.connection, Labelled::BacklogTasks, new_level, &now)
    }

    /// Which of a tracker's issues are on the board or in the backlog. One stored with no repository counts for
    /// every repository.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn find_by_external_ids(
        &self,
        source: &str,
        external_ids: &[String],
        repository: Option<&str>,
    ) -> Result<IndexSet<String>> {
        let mut matched = IndexSet::new();
        for chunk in external_ids.chunks(EXTERNAL_ID_QUERY_CHUNK) {
            let places = places(chunk.len());
            let filter = format!(
                "external_source = ? AND external_id IN ({places}) AND (? IS NULL OR external_repository IS NULL OR external_repository = ?)"
            );
            let sql = format!(
                "SELECT external_id FROM backlog_tasks WHERE {filter} UNION SELECT external_id FROM tasks WHERE {filter}"
            );
            let of_one = std::iter::once(Some(source))
                .chain(chunk.iter().map(|id| Some(id.as_str())))
                .chain([repository, repository]);
            let values = params_from_iter(of_one.clone().chain(of_one));
            let found: Vec<String> = column_of_all(self.connection, &sql, values)?;
            matched.extend(found);
        }
        Ok(matched)
    }

    /// Puts what a board task holds in the backlog.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn create_from_task(
        &self,
        title: String,
        description: String,
        priority: Option<Number>,
        labels: Option<Vec<String>>,
        origin: ExternalOrigin,
        issue_links: Option<Vec<TaskIssueLink>>,
    ) -> Result<BacklogTask> {
        let input = BacklogTaskCreateInput {
            title,
            description: Some(description),
            priority,
            labels,
            assignee: None,
            item_type: None,
            due_date: None,
            external_id: origin.external_id,
            external_source: origin.external_source,
            external_url: origin.external_url,
            external_repository: origin.external_repository,
            sync_status: None,
            external_metadata: None,
            pending_attachments: None,
            issue_links,
        };
        self.create(input, &IssueLinkServers::default())
    }

    fn links(&self) -> IssueLinkRepository<'a> {
        IssueLinkRepository::new(self.connection, self.stamps)
    }
}

fn delete_with_links(connection: &Connection, id: &str) -> Result<()> {
    run(connection, "DELETE FROM backlog_tasks WHERE id = ?", [id])?;
    run(
        connection,
        "DELETE FROM task_issue_links WHERE backlog_task_id = ?",
        [id],
    )?;
    Ok(())
}
