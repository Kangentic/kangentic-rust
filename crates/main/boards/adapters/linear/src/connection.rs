//! What the connect dialog asks: `ipc-handlers.ts`.

use std::sync::Arc;

use kangentic_i18n::t;
use kangentic_shared_types::{
    LinearAuthStatus, LinearConnectResult, LinearListTeamsResult, LinearSetApiKeyInput,
    LinearTeamSummary, Secret,
};
use serde_json::Value;

use super::adapter::team_url;
use super::client::LinearClient;
use super::credential::{LinearCredential, LinearSignIn, LinearTokens};
use super::oauth::sign_in_options;
use super::tokens::{LinearViewer, revoke_token};
use crate::error::BoardError;
use crate::js::{is_space, to_iso_string, trim};
use crate::outside::Browser;
use crate::shared::in_order::to_the_end;
use crate::shared::loopback_sign_in::{LoopbackProvider, LoopbackSignInResult, LoopbackSignIns};

/// Connects the app to Linear. Its clones are the same connection.
#[derive(Clone)]
pub struct LinearConnection {
    linear: Arc<LinearClient>,
    sign_ins: LoopbackSignIns,
    browser: Arc<dyn Browser>,
}

const CONNECTED: LinearConnectResult = LinearConnectResult {
    ok: true,
    error: None,
    cancelled: None,
};

const fn not_connected(error: String) -> LinearConnectResult {
    LinearConnectResult {
        ok: false,
        error: Some(error),
        cancelled: None,
    }
}

/// `isAnswerForUser`: Linear's own message, or one that is written for the user.
fn answer_for_user(error: BoardError) -> Result<String, BoardError> {
    match error {
        BoardError::Service(_) | BoardError::Refusal(_) => Ok(error.to_string()),
        _ => Err(error),
    }
}

impl LinearConnection {
    /// A connection over the app's one client and its one list of sign-ins.
    #[must_use]
    pub const fn new(
        linear: Arc<LinearClient>,
        sign_ins: LoopbackSignIns,
        browser: Arc<dyn Browser>,
    ) -> Self {
        Self {
            linear,
            sign_ins,
            browser,
        }
    }

    /// Whether the user is signed in, and how.
    pub async fn auth_status(&self) -> LinearAuthStatus {
        let credential = self.linear.credential().await;
        LinearAuthStatus {
            connected: credential.is_some(),
            kind: credential
                .as_ref()
                .map(|credential| credential.sign_in.kind()),
            user_name: credential
                .map(|credential| credential.user_name)
                .filter(|name| !name.is_empty()),
            sign_in_available: true,
        }
    }

    /// Checks a pasted key with Linear, and saves it.
    ///
    /// # Errors
    ///
    /// With anything but Linear's own answer, such as no connection.
    pub async fn set_api_key(
        &self,
        input: &LinearSetApiKeyInput,
    ) -> Result<LinearConnectResult, BoardError> {
        let api_key = trim(&input.api_key.0);
        if api_key.is_empty() {
            return Ok(not_connected(
                t!("Paste your API key.", context: "Linear connect error"),
            ));
        }
        if api_key.contains(is_space) {
            return Ok(not_connected(t!(
                "An API key has no spaces. Copy it again from Linear.",
                context: "Linear connect error"
            )));
        }
        let sign_in = LinearSignIn::ApiKey {
            api_key: Secret(api_key.to_owned()),
        };
        let saved = async {
            let viewer = self.linear.account.validate(&sign_in).await?;
            self.save(viewer.as_ref(), sign_in).await
        };
        match saved.await {
            Ok(()) => Ok(CONNECTED),
            Err(error) => answer_for_user(error).map(not_connected),
        }
    }

    async fn save(&self, viewer: Option<&Value>, sign_in: LinearSignIn) -> Result<(), BoardError> {
        let account = &self.linear.account;
        let viewer = LinearViewer::read(viewer)?;
        let credential = LinearCredential {
            user_name: viewer.user_name,
            organization_url_key: viewer.organization_url_key,
            saved_at: to_iso_string(account.clock.now_ms()).unwrap_or_default(),
            sign_in,
        };
        account.save(&credential).await
    }

    /// Signs in through the browser. It goes on when nobody waits for it any more, as in the original, so
    /// only [`cancel_sign_in`](Self::cancel_sign_in) stops it.
    ///
    /// # Errors
    ///
    /// With anything but Linear's own answer, such as no connection.
    pub async fn sign_in(&self) -> Result<LinearConnectResult, BoardError> {
        let options = sign_in_options(self.linear.account.clone(), self.browser.clone())?;
        let (connection, signing_in) = (self.clone(), self.sign_ins.run(options));
        to_the_end(async move { connection.finish(signing_in.await).await }).await
    }

    pub(super) async fn finish(
        &self,
        result: Result<LoopbackSignInResult<LinearTokens>, BoardError>,
    ) -> Result<LinearConnectResult, BoardError> {
        let saved = async {
            let tokens = match result? {
                LoopbackSignInResult::Done(tokens) => tokens,
                LoopbackSignInResult::Failed(error) => return Ok(not_connected(error)),
                LoopbackSignInResult::Cancelled => {
                    return Ok(LinearConnectResult {
                        ok: false,
                        error: None,
                        cancelled: Some(true),
                    });
                }
            };
            let account = &self.linear.account;
            let refresh_token = tokens.refresh_token.clone();
            let sign_in = LinearSignIn::Oauth(tokens);
            let viewer = match account.validate(&sign_in).await {
                Ok(viewer) => viewer,
                Err(error) => {
                    if let Err(error) = revoke_token(&*account.http, &refresh_token).await {
                        tracing::warn!(
                            error = error.name(),
                            "[linear/ipc] revoke after a failed sign-in failed"
                        );
                    }
                    return Err(error);
                }
            };
            // The original takes no sign-in back from here on, also when it belongs to nobody.
            self.save(viewer.as_ref(), sign_in)
                .await
                .map(|()| CONNECTED)
        };
        match saved.await {
            Err(error) => answer_for_user(error).map(not_connected),
            connected => connected,
        }
    }

    /// Opens the page of the waiting sign-in again.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    pub async fn reopen_sign_in(&self) -> Result<(), BoardError> {
        self.sign_ins
            .reopen(LoopbackProvider::Linear)
            .await
            .map(|_| ())
    }

    /// Stops the waiting sign-in.
    pub fn cancel_sign_in(&self) {
        self.sign_ins.cancel(LoopbackProvider::Linear);
    }

    /// The teams the user can pick from.
    ///
    /// # Errors
    ///
    /// With anything but Linear's own answer, such as no connection.
    pub async fn list_teams(&self) -> Result<LinearListTeamsResult, BoardError> {
        let organization = self
            .linear
            .credential()
            .await
            .map(|credential| credential.organization_url_key)
            .unwrap_or_default();
        match self.linear.list_teams().await {
            Ok(teams) => Ok(LinearListTeamsResult {
                teams: teams
                    .into_iter()
                    .map(|team| LinearTeamSummary {
                        url: team_url(&organization, &team.key),
                        id: team.id,
                        key: team.key,
                        name: team.name,
                    })
                    .collect(),
                error: None,
            }),
            Err(error) => answer_for_user(error).map(|error| LinearListTeamsResult {
                teams: Vec::new(),
                error: Some(error),
            }),
        }
    }
}
