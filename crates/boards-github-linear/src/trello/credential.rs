//! The saved sign-in, in the same file and form as the Electron app's.

use kangentic_shared_types::{Secret, TrelloConnectKind};
use serde::Serialize;

use crate::answer::{filled, parse_json, text};
use crate::error::BoardError;

/// A key and a token, which together are a sign-in.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrelloCredential {
    /// Whose key it is.
    pub kind: TrelloConnectKind,
    /// The key of the program that asks.
    pub api_key: Secret,
    /// What the user allowed it.
    pub token: Secret,
    /// When it was saved.
    pub saved_at: String,
}

/// `parseCredential`: `None` when a part is missing.
pub(super) fn parse(plaintext: &str) -> Result<Option<TrelloCredential>, BoardError> {
    let stored = parse_json(plaintext)?;
    let secret = |key: &str| filled(&stored[key]).map(|secret| Secret(secret.to_owned()));
    let kind = match stored["kind"].as_str() {
        Some("kangentic-key") => TrelloConnectKind::KangenticKey,
        _ => TrelloConnectKind::OwnKey,
    };
    Ok(secret("apiKey")
        .zip(secret("token"))
        .map(|(api_key, token)| TrelloCredential {
            kind,
            api_key,
            token,
            saved_at: text(&stored["savedAt"]),
        }))
}
