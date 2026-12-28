//! The issues last fetched from a tracker (`remote-item-cache-repository.ts`), so the import dialog has a list
//! before the tracker answers.

use std::collections::HashSet;

use jiff::tz::TimeZone;
use kangentic_database::write_transaction;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ExternalIssue, ExternalSource, Number, OrValue};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::error::{RepositoryError, Result, as_json};
use crate::js::parse_json;
use crate::sql::{at, column_of_all, first, run};

/// How many of the issues that were written are new, and how many were there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct CachedIssues {
    pub added: usize,
    pub updated: usize,
}

/// Trackers write a time in several forms, and the newest is found by comparing texts. Every adapter gives one
/// with its offset, so the computer's own time zone never counts.
fn normalize_remote_timestamp(value: &str) -> String {
    js::parse_date(value, &TimeZone::UTC)
        .and_then(|milliseconds| jiff::Timestamp::from_millisecond(milliseconds).ok())
        .map_or_else(|| value.to_owned(), js::to_iso_string)
}

/// Whether a stored issue has what the dialog cannot do without.
fn is_usable(issue: &Value) -> bool {
    let text = |name: &str| issue.get(name).and_then(Value::as_str);
    text("externalId").is_some() && matches!(text("stateCategory"), Some("open" | "closed"))
}

pub struct RemoteItemCacheRepository<'a> {
    connection: &'a Connection,
}

impl<'a> RemoteItemCacheRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// The stored issues, the last changed first. One an earlier version stored in another form comes as it is.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_for_source(
        &self,
        source: ExternalSource,
        repository: &str,
    ) -> Result<Vec<OrValue<ExternalIssue>>> {
        let sql = "SELECT payload FROM remote_item_cache WHERE external_source = ? AND repository = ? ORDER BY remote_updated_at DESC";
        let payloads: Vec<String> =
            column_of_all(self.connection, sql, [source.as_str(), repository])?;
        let mut issues = Vec::with_capacity(payloads.len());
        for payload in payloads {
            let Ok(issue) = parse_json::<Value>(&payload) else {
                continue;
            };
            if is_usable(&issue) {
                let read = serde_json::from_value(issue.clone());
                issues.push(read.map_or(OrValue::Unknown(issue), OrValue::Read));
            } else {
                tracing::warn!(
                    "[RemoteItemCacheRepository] skipping a cached row with an unusable shape"
                );
            }
        }
        Ok(issues)
    }

    /// When the issue that was fetched the longest ago was fetched.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_oldest_fetched_at(
        &self,
        source: ExternalSource,
        repository: &str,
    ) -> Result<Option<String>> {
        let sql = "SELECT MIN(fetched_at) FROM remote_item_cache WHERE external_source = ? AND repository = ?";
        self.one(sql, source, repository)
    }

    /// When the tracker last changed an issue that is stored.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_watermark(
        &self,
        source: ExternalSource,
        repository: &str,
    ) -> Result<Option<String>> {
        let sql = "SELECT MAX(remote_updated_at) FROM remote_item_cache WHERE external_source = ? AND repository = ?";
        self.one(sql, source, repository)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn count(&self, source: ExternalSource, repository: &str) -> Result<Number> {
        let sql =
            "SELECT COUNT(*) FROM remote_item_cache WHERE external_source = ? AND repository = ?";
        let count = first(self.connection, sql, [source.as_str(), repository], |row| {
            at(row, 0)
        })?;
        Ok(count.unwrap_or(Number::ZERO))
    }

    /// Stores issues, each in the place of the one with its id.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn upsert_many(
        &self,
        source: ExternalSource,
        repository: &str,
        issues: &[ExternalIssue],
        fetched_at: &str,
    ) -> Result<CachedIssues> {
        let mut counts = CachedIssues::default();
        if issues.is_empty() {
            return Ok(counts);
        }
        let mut existing: HashSet<String> =
            self.cached_ids(source, repository)?.into_iter().collect();
        write_transaction(self.connection, |connection| {
            for issue in issues {
                if existing.insert(issue.external_id.clone()) {
                    counts.added += 1;
                } else {
                    counts.updated += 1;
                }
                // Whether it is on the board changes without the tracker, so it is never stored.
                let stored = ExternalIssue {
                    already_imported: false,
                    ..issue.clone()
                };
                run(
                    connection,
                    "INSERT INTO remote_item_cache
                       (external_source, repository, external_id, remote_updated_at, state_category, payload, fetched_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT(external_source, repository, external_id) DO UPDATE SET
                       remote_updated_at = excluded.remote_updated_at,
                       state_category = excluded.state_category,
                       payload = excluded.payload,
                       fetched_at = excluded.fetched_at",
                    [
                        source.as_str(),
                        repository,
                        &issue.external_id,
                        &normalize_remote_timestamp(&issue.updated_at),
                        issue.state_category.as_str(),
                        &as_json(&stored)?,
                        fetched_at,
                    ],
                )?;
            }
            Ok::<_, RepositoryError>(())
        })?;
        Ok(counts)
    }

    /// Deletes the issues the tracker no longer has. Answers how many.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn prune_missing(
        &self,
        source: ExternalSource,
        repository: &str,
        keep_ids: &[String],
    ) -> Result<usize> {
        let keep: HashSet<&String> = keep_ids.iter().collect();
        let mut gone = self.cached_ids(source, repository)?;
        gone.retain(|id| !keep.contains(id));
        if gone.is_empty() {
            return Ok(0);
        }
        write_transaction(self.connection, |connection| {
            let sql = "DELETE FROM remote_item_cache WHERE external_source = ? AND repository = ? AND external_id = ?";
            for id in &gone {
                run(connection, sql, [source.as_str(), repository, id])?;
            }
            Ok::<_, RepositoryError>(())
        })?;
        Ok(gone.len())
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn clear(&self, source: ExternalSource, repository: &str) -> Result<()> {
        let sql = "DELETE FROM remote_item_cache WHERE external_source = ? AND repository = ?";
        run(self.connection, sql, [source.as_str(), repository])?;
        Ok(())
    }

    fn cached_ids(&self, source: ExternalSource, repository: &str) -> Result<Vec<String>> {
        let sql = "SELECT external_id FROM remote_item_cache WHERE external_source = ? AND repository = ?";
        Ok(column_of_all(
            self.connection,
            sql,
            [source.as_str(), repository],
        )?)
    }

    fn one(&self, sql: &str, source: ExternalSource, repository: &str) -> Result<Option<String>> {
        let found: Option<Option<String>> =
            first(self.connection, sql, [source.as_str(), repository], |row| {
                at(row, 0)
            })?;
        Ok(found.flatten())
    }
}
