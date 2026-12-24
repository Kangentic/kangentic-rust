//! What Kangentic itself typed into a session (`session-typed-message-repository.ts`), so its own messages are not
//! taken for the owner's. Only a hash of each is kept.

use indexmap::IndexSet;
use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_content::automations::final_line_match::normalize_for_match;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::error::{RepositoryError, Result};
use crate::sql::{column_of_all, exists, run};

pub const TYPED_MESSAGES_KEPT_PER_SESSION: i64 = 50;

/// The hash a message is known by. `None` for a message with no words.
#[must_use]
pub fn typed_message_key(text: &str) -> Option<String> {
    let normalized = normalize_for_match(text);
    (!normalized.is_empty()).then(|| {
        Sha256::digest(normalized)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    })
}

pub struct SessionTypedMessageRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> SessionTypedMessageRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Records a message, and forgets the session's oldest ones. Answers whether it was recorded: not for one
    /// with no words, or a session with no row.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record(&self, session_id: &str, text: &str) -> Result<bool> {
        let Some(key) = typed_message_key(text) else {
            return Ok(false);
        };
        write_transaction(self.connection, |connection| {
            if !has_session(connection, session_id)? {
                return Ok(false);
            }
            run(
                connection,
                "INSERT INTO session_typed_messages (id, session_id, text_hash, created_at) VALUES (?, ?, ?, ?)",
                [&self.stamps.new_id(), session_id, &key, &self.stamps.now()],
            )?;
            run(
                connection,
                "DELETE FROM session_typed_messages
                 WHERE session_id = ? AND id NOT IN (
                   SELECT id FROM session_typed_messages WHERE session_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?
                 )",
                (session_id, session_id, TYPED_MESSAGES_KEPT_PER_SESSION),
            )?;
            Ok::<_, RepositoryError>(true)
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn keys_for_session(&self, session_id: &str) -> Result<IndexSet<String>> {
        let sql = "SELECT text_hash FROM session_typed_messages WHERE session_id = ?";
        let keys: Vec<String> = column_of_all(self.connection, sql, [session_id])?;
        Ok(keys.into_iter().collect())
    }

    /// The keys of several sessions together. `None` when one has no row, because then its messages are not
    /// known.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn keys_for_sessions(&self, session_ids: &[String]) -> Result<Option<IndexSet<String>>> {
        let mut keys = IndexSet::new();
        for session_id in session_ids {
            if !has_session(self.connection, session_id)? {
                return Ok(None);
            }
            keys.extend(self.keys_for_session(session_id)?);
        }
        Ok(Some(keys))
    }
}

fn has_session(connection: &Connection, session_id: &str) -> rusqlite::Result<bool> {
    exists(connection, "SELECT id FROM sessions WHERE id = ?", [session_id])
}
