//! What a route of the inspection server answers with.

use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::{Value, json};

/// A status and a body in JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    /// `None` for a value JavaScript has no JSON for, which goes out as an empty body.
    pub body: Option<Value>,
}

impl Reply {
    /// `respondJson(response, statusCode, body)`
    #[must_use]
    pub fn json(status: u16, body: &impl Serialize) -> Self {
        match serde_json::to_value(body) {
            Ok(body) => Self {
                status,
                body: Some(body),
            },
            Err(error) => Self::error(500, "internal-error", &error.to_string()),
        }
    }

    #[must_use]
    pub fn ok(body: &impl Serialize) -> Self {
        Self::json(200, body)
    }

    /// `respondError(response, statusCode, kind, detail)`
    #[must_use]
    pub fn error(status: u16, kind: &str, detail: &str) -> Self {
        Self {
            status,
            body: Some(json!({ "ok": false, "error": { "kind": kind, "detail": detail } })),
        }
    }

    /// The body as it goes over the wire.
    #[must_use]
    pub fn text(&self) -> String {
        self.body.as_ref().map(js::stringify).unwrap_or_default()
    }
}

/// Something a route did not expect. The server answers with 500, `internal-error` and this text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unexpected(pub String);

impl Unexpected {
    pub(crate) fn from(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}
