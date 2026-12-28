//! The saved sign-in, in the same file and form as the Electron app's.

use kangentic_shared_types::{LinearAuthStatusKind, Secret};
use serde::Serialize;

use crate::answer::{filled, parse_json, text};
use crate::error::BoardError;

/// A sign-in to one workspace.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinearCredential {
    /// Who is signed in.
    pub user_name: String,
    /// The workspace, as its links have it.
    pub organization_url_key: String,
    /// When it was saved or renewed.
    pub saved_at: String,
    /// What Linear is shown.
    #[serde(flatten)]
    pub sign_in: LinearSignIn,
}

/// A key the user made, or a sign-in in the browser.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LinearSignIn {
    /// An API key.
    ApiKey {
        /// The key.
        api_key: Secret,
    },
    /// A sign-in in the browser.
    Oauth(LinearTokens),
}

/// What a sign-in in the browser gives.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinearTokens {
    /// Sent with every request.
    pub access_token: Secret,
    /// Traded once for the next pair.
    pub refresh_token: Secret,
    /// When the access token runs out.
    pub expires_at: String,
}

impl LinearSignIn {
    /// `authorizationHeaderFor`
    pub(super) fn authorization(&self) -> String {
        match self {
            Self::ApiKey { api_key } => api_key.0.clone(),
            Self::Oauth(tokens) => format!("Bearer {}", tokens.access_token.0),
        }
    }

    pub(super) const fn kind(&self) -> LinearAuthStatusKind {
        match self {
            Self::ApiKey { .. } => LinearAuthStatusKind::ApiKey,
            Self::Oauth(_) => LinearAuthStatusKind::Oauth,
        }
    }

    /// `isSameCredential`: whether both came from the same connect or renewal.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ApiKey { api_key }, Self::ApiKey { api_key: other }) => api_key == other,
            (Self::Oauth(tokens), Self::Oauth(other)) => {
                tokens.refresh_token == other.refresh_token
            }
            _ => false,
        }
    }
}

/// `parseLinearCredential`: `None` when a part is missing.
pub(super) fn parse(plaintext: &str) -> Result<Option<LinearCredential>, BoardError> {
    let stored = parse_json(plaintext)?;
    let secret = |key: &str| filled(&stored[key]).map(|secret| Secret(secret.to_owned()));
    let sign_in = match stored["kind"].as_str() {
        Some("api_key") => secret("apiKey").map(|api_key| LinearSignIn::ApiKey { api_key }),
        Some("oauth") => secret("accessToken")
            .zip(secret("refreshToken"))
            .zip(filled(&stored["expiresAt"]))
            .map(|((access_token, refresh_token), expires_at)| {
                LinearSignIn::Oauth(LinearTokens {
                    access_token,
                    refresh_token,
                    expires_at: expires_at.to_owned(),
                })
            }),
        _ => None,
    };
    // Every link to a team is built from the workspace.
    let organization = filled(&stored["organizationUrlKey"]);
    Ok(sign_in
        .zip(organization)
        .map(|(sign_in, organization)| LinearCredential {
            user_name: text(&stored["userName"]),
            organization_url_key: organization.to_owned(),
            saved_at: text(&stored["savedAt"]),
            sign_in,
        }))
}
