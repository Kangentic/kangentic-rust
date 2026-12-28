//! Which agent conversations have been sent the design guide (`design-guide-delivery-repository.ts`), so a
//! restart does not send it again.

use std::fmt::Write;

use kangentic_database::{Stamps, write_transaction};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::error::{RepositoryError, Result};
use crate::js::earlier;
use crate::sql::{exists, run};
use kangentic_shared_domain::js::trim;

/// How long a delivery is remembered: 30 days. A conversation left that long costs one more copy.
pub const GUIDE_DELIVERY_KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The key a guide's text is recorded under: a SHA-256 of the text as sent. Nothing reads it any more, but the
/// column has to hold one, and 0.73 compares it.
#[must_use]
pub fn design_guide_key(guide: &str) -> String {
    hex(&Sha256::digest(trim(guide)))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a String does not fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub struct DesignGuideDeliveryRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> DesignGuideDeliveryRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// Whether the conversation has a guide, whichever text it was.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn has_guide(&self, conversation_id: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM design_guide_deliveries WHERE conversation_id = ?";
        Ok(exists(self.connection, sql, [conversation_id])?)
    }

    /// The conversation has this guide now. Deliveries past their time are deleted.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record(&self, conversation_id: &str, guide: &str) -> Result<()> {
        let now = self.stamps.now();
        let cutoff = earlier(&now, GUIDE_DELIVERY_KEPT_MS);
        write_transaction(self.connection, |connection| {
            run(
                connection,
                "INSERT INTO design_guide_deliveries (conversation_id, guide_hash, sent_at) VALUES (?, ?, ?)
                 ON CONFLICT(conversation_id) DO UPDATE SET guide_hash = excluded.guide_hash, sent_at = excluded.sent_at",
                (conversation_id, design_guide_key(guide), &now),
            )?;
            let sql = "DELETE FROM design_guide_deliveries WHERE sent_at < ?";
            run(connection, sql, [&cutoff])?;
            Ok::<_, RepositoryError>(())
        })
    }

    /// The conversation does not hold the guide: it was compacted, or the message with it never went in.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn forget(&self, conversation_id: &str) -> Result<()> {
        let sql = "DELETE FROM design_guide_deliveries WHERE conversation_id = ?";
        run(self.connection, sql, [conversation_id])?;
        Ok(())
    }
}
