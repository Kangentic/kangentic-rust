//! The issues a task or a backlog task is linked to (`issue-link-repository.ts`).

use std::collections::HashSet;

use kangentic_database::Stamps;
use kangentic_shared_domain::issue_links::issue_link_key;
use kangentic_shared_types::{Number, TaskIssueLink, TaskIssueLinkChanges};
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;

use crate::error::Result;
use crate::js::parse_json;
use crate::sql::{Row, all, at, column, column_of_all, first, from_row, run};

/// Whose links they are, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueLinkOwner<'a> {
    Task(&'a str),
    BacklogTask(&'a str),
}

impl<'a> IssueLinkOwner<'a> {
    const fn column(self) -> &'static str {
        match self {
            Self::Task(_) => "task_id",
            Self::BacklogTask(_) => "backlog_task_id",
        }
    }

    const fn id(self) -> &'a str {
        match self {
            Self::Task(id) | Self::BacklogTask(id) => id,
        }
    }
}

/// A link whose title was not read yet, and whose it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UntitledIssueLink {
    #[serde(flatten)]
    pub link: TaskIssueLink,
    #[serde(rename = "taskId")]
    pub task_id: Option<String>,
    #[serde(rename = "backlogTaskId")]
    pub backlog_task_id: Option<String>,
}

/// A task's links as one column, `issue_links_json`, for a query that calls the tasks `t`.
/// [`parse_issue_links_column`] reads it.
pub const ISSUE_LINKS_SELECT_COLUMN: &str = "(
  SELECT json_group_array(json_object(
    'url', ordered.url, 'tracker', ordered.tracker, 'issue_id', ordered.issue_id,
    'display_id', ordered.display_id, 'repository', ordered.repository, 'title', ordered.title
  ))
  FROM (SELECT * FROM task_issue_links WHERE task_id = t.id ORDER BY position, created_at) ordered
) AS issue_links_json";

/// Whether the port knows the link's tracker. A later version may have added one.
fn is_issue_link(link: &TaskIssueLink) -> bool {
    link.tracker.known().is_some()
}

#[must_use]
pub fn parse_issue_links_column(json: Option<&str>) -> Vec<TaskIssueLink> {
    let Some(Ok(Value::Array(links))) = json.map(parse_json) else {
        return Vec::new();
    };
    links
        .into_iter()
        .filter(|link| link.get("repository").is_some() && link.get("title").is_some())
        .filter_map(|link| serde_json::from_value(link).ok())
        .filter(is_issue_link)
        .collect()
}

fn read(row: &Row<'_>) -> rusqlite::Result<TaskIssueLink> {
    from_row!(row => TaskIssueLink { url, tracker, issue_id, display_id, repository, title })
}

pub struct IssueLinkRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> IssueLinkRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self, owner: IssueLinkOwner<'_>) -> Result<Vec<TaskIssueLink>> {
        let sql = format!(
            "SELECT * FROM task_issue_links WHERE {} = ? ORDER BY position, created_at",
            owner.column()
        );
        let mut links = all(self.connection, &sql, [owner.id()], read)?;
        links.retain(is_issue_link);
        Ok(links)
    }

    /// Adds links after the ones that are there. One to an issue that is linked already is passed over.
    /// Answers how many were added.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn add(&self, owner: IssueLinkOwner<'_>, links: &[TaskIssueLink]) -> Result<usize> {
        let (task_id, backlog_task_id) = match owner {
            IssueLinkOwner::Task(id) => (Some(id), None),
            IssueLinkOwner::BacklogTask(id) => (None, Some(id)),
        };
        let sql = format!(
            "SELECT COALESCE(MAX(position), -1) FROM task_issue_links WHERE {} = ?",
            owner.column()
        );
        let last: Option<Number> = first(self.connection, &sql, [owner.id()], |row| at(row, 0))?;
        let mut position = last.map_or(-1.0, Number::get);
        let now = self.stamps.now();
        let mut held: HashSet<String> = self
            .list(owner)?
            .iter()
            .map(|link| issue_link_key(&link.url))
            .collect();
        let mut added = 0;
        for link in links {
            if !held.insert(issue_link_key(&link.url)) {
                continue;
            }
            position += 1.0;
            added += run(
                self.connection,
                "INSERT OR IGNORE INTO task_issue_links (id, task_id, backlog_task_id, tracker, issue_id, display_id, repository, url, title, position, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    self.stamps.new_id(),
                    task_id,
                    backlog_task_id,
                    link.tracker.as_str(),
                    link.issue_id,
                    link.display_id,
                    link.repository,
                    link.url,
                    link.title,
                    position,
                    now,
                ],
            )?;
        }
        Ok(added)
    }

    /// Answers how many were removed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remove(&self, owner: IssueLinkOwner<'_>, urls: &[String]) -> Result<usize> {
        let sql = format!(
            "DELETE FROM task_issue_links WHERE {} = ? AND url = ?",
            owner.column()
        );
        let mut removed = 0;
        for url in urls {
            removed += run(self.connection, &sql, [owner.id(), url])?;
        }
        Ok(removed)
    }

    /// Removes and adds links. Answers whether anything changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn apply(&self, owner: IssueLinkOwner<'_>, changes: &TaskIssueLinkChanges) -> Result<bool> {
        let removed = match changes.remove.as_deref() {
            None | Some([]) => 0,
            Some(urls) => self.remove(owner, urls)?,
        };
        let added = match changes.add.as_deref() {
            None | Some([]) => 0,
            Some(links) => self.add(owner, links)?,
        };
        Ok(removed + added > 0)
    }

    /// Up to `limit` links with no title, the newest first, each address once.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_untitled(
        &self,
        limit: usize,
        skip_urls: &HashSet<String>,
    ) -> Result<Vec<UntitledIssueLink>> {
        let sql =
            "SELECT * FROM task_issue_links WHERE title IS NULL ORDER BY created_at DESC, url";
        let links = all(self.connection, sql, [], |row| {
            Ok(UntitledIssueLink {
                link: read(row)?,
                task_id: column(row, "task_id")?,
                backlog_task_id: column(row, "backlog_task_id")?,
            })
        })?;
        let mut seen = HashSet::new();
        let untitled = links
            .into_iter()
            .filter(|untitled| {
                !skip_urls.contains(&untitled.link.url) && seen.insert(untitled.link.url.clone())
            })
            .filter(|untitled| is_issue_link(&untitled.link));
        Ok(untitled.take(limit).collect())
    }

    /// Gives every link to an address its title. Answers the tasks that had one without.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_title(&self, url: &str, title: &str) -> Result<Vec<String>> {
        let sql = "SELECT DISTINCT task_id FROM task_issue_links WHERE url = ? AND title IS NULL AND task_id IS NOT NULL";
        let task_ids = column_of_all(self.connection, sql, [url])?;
        let sql = "UPDATE task_issue_links SET title = ? WHERE url = ? AND title IS NULL";
        run(self.connection, sql, [title, url])?;
        Ok(task_ids)
    }

    /// Hands every link from one owner to another.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn move_all(&self, from: IssueLinkOwner<'_>, to: IssueLinkOwner<'_>) -> Result<()> {
        let links = self.list(from)?;
        if links.is_empty() {
            return Ok(());
        }
        self.add(to, &links)?;
        self.delete_all(from)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_all(&self, owner: IssueLinkOwner<'_>) -> Result<()> {
        let sql = format!("DELETE FROM task_issue_links WHERE {} = ?", owner.column());
        run(self.connection, &sql, [owner.id()])?;
        Ok(())
    }
}
