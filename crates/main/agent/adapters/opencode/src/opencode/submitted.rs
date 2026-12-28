//! `command-injection-verifier.ts`: whether a text the app typed into a terminal became a message of the session.

use std::collections::HashMap;

use kangentic_shared_types::Number;
use rusqlite::{Connection, params_from_iter};
use serde_json::Value;

use super::history::OpenCodeStore;
use super::messages::{
    OpenCodeMessageRow, OpenCodePartRow, OpenCodeRemoteMessageEntry, OpenCodeV2MessageRow,
    OpenCodeV2Parts, open_code_v2_created_ms, open_code_v2_row_entries, parse_json_record,
};
use crate::js;
use crate::spawn::full;
use crate::store::{number_column, text_column};

/// How much earlier than the text was sent its message may be.
const SENT_AT_TOLERANCE_MS: f64 = 50.0;
const RECENT_MESSAGE_LIMIT: usize = 12;

fn is_since(created: Number, sent_at: Number) -> bool {
    created.get() >= sent_at.get() - SENT_AT_TOLERANCE_MS
}

/// `findOpenCodeSubmittedText(messageRows, partRows, text, sentAt)`
#[must_use]
pub fn find_open_code_submitted_text(
    message_rows: &[OpenCodeMessageRow],
    part_rows: &[OpenCodePartRow],
    text: &str,
    sent_at: Number,
) -> bool {
    let Some(expected) = full(Some(js::trim(text))) else {
        return false;
    };
    let mut text_by_message: HashMap<&str, String> = HashMap::new();
    for row in part_rows {
        let part = parse_json_record(&row.data).unwrap_or_default();
        let value = |name| part.get(name).and_then(Value::as_str);
        if let (Some("text"), Some(text)) = (value("type"), value("text")) {
            text_by_message
                .entry(&row.message_id)
                .or_default()
                .push_str(text);
        }
    }
    message_rows.iter().any(|row| {
        let message = parse_json_record(&row.data).unwrap_or_default();
        message.get("role").and_then(Value::as_str) == Some("user")
            && is_since(row.time_created, sent_at)
            && text_by_message
                .get(row.id.as_str())
                .is_some_and(|text| js::trim(text) == expected)
    })
}

/// `findOpenCodeSubmittedTextInMessages(messages, text, sentAt)`
#[must_use]
pub fn find_open_code_submitted_text_in_messages(
    messages: &[OpenCodeRemoteMessageEntry],
    text: &str,
    sent_at: Number,
) -> bool {
    let Some(expected) = full(Some(js::trim(text))) else {
        return false;
    };
    let recent = &messages[messages.len().saturating_sub(RECENT_MESSAGE_LIMIT)..];
    recent
        .iter()
        .any(|OpenCodeRemoteMessageEntry { info, parts }| {
            if info.get("role").and_then(Value::as_str) != Some("user")
                || !is_since(open_code_v2_created_ms(info, Number::ZERO), sent_at)
            {
                return false;
            }
            let texts = parts.iter().filter_map(|part| {
                let value = |name| part.get(name).and_then(Value::as_str);
                value("text").filter(|_| value("type") == Some("text"))
            });
            js::trim(&texts.collect::<String>()) == expected
        })
}

impl OpenCodeStore {
    /// `queryForSubmittedText(dbPath, sessionId, text, sentAt)`: `false` for a database that cannot be read.
    #[must_use]
    pub fn holds_submitted_text(
        &self,
        db_path: &str,
        session_id: &str,
        text: &str,
        sent_at: Number,
    ) -> bool {
        let found = self.read(db_path, |database| {
            let messages = recent_v1_messages(database, session_id, sent_at)?;
            if messages.is_empty() {
                let messages = recent_v2_messages(database, session_id, sent_at)?;
                return Ok(find_open_code_submitted_text_in_messages(
                    &messages, text, sent_at,
                ));
            }
            let parts = parts_of(database, session_id, &messages)?;
            Ok(find_open_code_submitted_text(
                &messages, &parts, text, sent_at,
            ))
        });
        found.unwrap_or(false)
    }
}

fn recent_v1_messages(
    database: &Connection,
    session_id: &str,
    sent_at: Number,
) -> rusqlite::Result<Vec<OpenCodeMessageRow>> {
    let mut statement = database.prepare(&format!(
        "SELECT id, time_created, data FROM message
         WHERE session_id = ? AND time_created >= ?
         ORDER BY time_created DESC LIMIT {RECENT_MESSAGE_LIMIT}"
    ))?;
    let since = sent_at.get() - SENT_AT_TOLERANCE_MS;
    let rows = statement.query_map((session_id, since), |row| {
        Ok(OpenCodeMessageRow {
            id: row.get("id")?,
            time_created: number_column(row, "time_created")?.unwrap_or_default(),
            data: text_column(row, "data")?.unwrap_or_default(),
        })
    })?;
    rows.collect()
}

/// The parts of these messages alone, because a long session has thousands of others.
fn parts_of(
    database: &Connection,
    session_id: &str,
    messages: &[OpenCodeMessageRow],
) -> rusqlite::Result<Vec<OpenCodePartRow>> {
    let mut statement = database.prepare(&format!(
        "SELECT message_id, data FROM part WHERE session_id = ? AND message_id IN ({}) ORDER BY time_created ASC",
        vec!["?"; messages.len()].join(", ")
    ))?;
    let ids = messages.iter().map(|message| message.id.as_str());
    let values = params_from_iter(std::iter::once(session_id).chain(ids));
    let rows = statement.query_map(values, |row| {
        Ok(OpenCodePartRow {
            message_id: row.get("message_id")?,
            data: text_column(row, "data")?.unwrap_or_default(),
        })
    })?;
    rows.collect()
}

fn recent_v2_messages(
    database: &Connection,
    session_id: &str,
    sent_at: Number,
) -> rusqlite::Result<Vec<OpenCodeRemoteMessageEntry>> {
    let mut statement = database.prepare(&format!(
        "SELECT id, type, time_created, data FROM session_message
         WHERE session_id = ? AND type = 'user' AND time_created >= ?
         ORDER BY seq DESC LIMIT {RECENT_MESSAGE_LIMIT}"
    ))?;
    let since = sent_at.get() - SENT_AT_TOLERANCE_MS;
    let rows = statement.query_map((session_id, since), |row| {
        Ok(OpenCodeV2MessageRow {
            id: row.get("id")?,
            kind: text_column(row, "type")?.unwrap_or_default(),
            time_created: number_column(row, "time_created")?.unwrap_or_default(),
            data: text_column(row, "data")?.unwrap_or_default(),
        })
    })?;
    let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
    Ok(open_code_v2_row_entries(&rows, &OpenCodeV2Parts::new()))
}
