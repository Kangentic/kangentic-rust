//! What the connect dialog asks: `ipc-handlers.ts`.

use std::sync::Arc;

use kangentic_i18n::t;
use kangentic_shared_types::{
    Is, Secret, TrelloAuthStatus, TrelloConnectInput, TrelloConnectKind, TrelloConnectResult,
    TrelloConnectResultField, TrelloListBoardsResult, TrelloOpenApprovalInput, TrelloSignInResult,
};

use super::api::{API_KEY, authorize_url};
use super::client::{API_KEY_FIELD, TrelloClient};
use super::oauth::sign_in_options;
use crate::error::{BoardError, ServiceError};
use crate::js::{is_space, trim};
use crate::outside::Browser;
use crate::shared::in_order::to_the_end;
use crate::shared::loopback_sign_in::{LoopbackProvider, LoopbackSignInResult, LoopbackSignIns};

/// Connects the app to Trello. Its clones are the same connection.
#[derive(Clone)]
pub struct TrelloConnection {
    trello: Arc<TrelloClient>,
    sign_ins: LoopbackSignIns,
    browser: Arc<dyn Browser>,
}

const fn not_connected(field: TrelloConnectResultField, error: String) -> TrelloConnectResult {
    TrelloConnectResult {
        ok: false,
        field: Some(field),
        error: Some(error),
    }
}

fn has_spaces() -> String {
    t!(
        "A key or token has no spaces. Copy it again from Trello.",
        context: "Trello connect error"
    )
}

/// `resolveApiKey`: the key to use, or what is wrong with the one the user pasted.
fn resolve_api_key(kind: TrelloConnectKind, pasted: Option<&Secret>) -> Result<Secret, String> {
    if kind == TrelloConnectKind::KangenticKey {
        return Ok(Secret(API_KEY.to_owned()));
    }
    let api_key = trim(pasted.map_or("", |key| key.0.as_str()));
    if api_key.is_empty() {
        return Err(t!("Paste your API key.", context: "Trello connect error"));
    }
    if api_key.contains(is_space) {
        return Err(has_spaces());
    }
    Ok(Secret(api_key.to_owned()))
}

impl TrelloConnection {
    /// A connection over the app's one client and its one list of sign-ins.
    #[must_use]
    pub const fn new(
        trello: Arc<TrelloClient>,
        sign_ins: LoopbackSignIns,
        browser: Arc<dyn Browser>,
    ) -> Self {
        Self {
            trello,
            sign_ins,
            browser,
        }
    }

    /// Whether the user is signed in, and with whose key.
    pub async fn auth_status(&self) -> TrelloAuthStatus {
        let credential = self.trello.credential().await;
        TrelloAuthStatus {
            connected: credential.is_some(),
            kind: credential.map(|credential| credential.kind),
            sign_in_available: true,
        }
    }

    /// Checks a pasted key and token with Trello, and saves them.
    ///
    /// # Errors
    ///
    /// With anything but Trello's own answer, such as no connection.
    pub async fn connect(
        &self,
        input: &TrelloConnectInput,
    ) -> Result<TrelloConnectResult, BoardError> {
        let api_key = match resolve_api_key(input.kind, input.api_key.as_ref()) {
            Ok(api_key) => api_key,
            Err(error) => return Ok(not_connected(TrelloConnectResultField::ApiKey, error)),
        };
        let token = trim(&input.token.0);
        if token.is_empty() {
            let error = t!("Paste the token Trello shows.", context: "Trello connect error");
            return Ok(not_connected(TrelloConnectResultField::Token, error));
        }
        if token.contains(is_space) {
            return Ok(not_connected(TrelloConnectResultField::Token, has_spaces()));
        }
        let token = Secret(token.to_owned());
        let saved = async {
            self.trello.validate(&api_key, &token).await?;
            self.trello
                .save_credential(input.kind, api_key, token)
                .await
        };
        let error = match saved.await {
            Ok(()) => {
                return Ok(TrelloConnectResult {
                    ok: true,
                    field: None,
                    error: None,
                });
            }
            Err(error @ (BoardError::Service(_) | BoardError::Refusal(_))) => error,
            Err(error) => return Err(error),
        };
        let blames_key = error
            .service()
            .is_some_and(|error| error.code.as_deref() == Some(API_KEY_FIELD));
        // The app's own key is not the user's to put right.
        let field = if blames_key && input.kind == TrelloConnectKind::OwnKey {
            TrelloConnectResultField::ApiKey
        } else {
            TrelloConnectResultField::Token
        };
        Ok(not_connected(field, error.to_string()))
    }

    /// Opens the page that shows a token to copy.
    ///
    /// # Errors
    ///
    /// When the key is not usable, or there is no browser.
    pub async fn open_approval(&self, input: &TrelloOpenApprovalInput) -> Result<(), BoardError> {
        let api_key =
            resolve_api_key(input.kind, input.api_key.as_ref()).map_err(BoardError::Refusal)?;
        self.browser.open(&authorize_url(&api_key.0, None)?).await
    }

    /// `signInTrello`: signs in through the browser, with the app's own key. It goes on when nobody waits
    /// for it any more, as in the original, so only [`cancel_sign_in`](Self::cancel_sign_in) stops it.
    ///
    /// # Errors
    ///
    /// With anything but Trello's own answer, such as no connection.
    pub async fn sign_in(&self) -> Result<TrelloSignInResult, BoardError> {
        let options = sign_in_options(self.trello.clone(), self.browser.clone())?;
        let (connection, signing_in) = (self.clone(), self.sign_ins.run(options));
        to_the_end(async move { connection.finish(signing_in.await?).await }).await
    }

    pub(super) async fn finish(
        &self,
        result: LoopbackSignInResult<Secret>,
    ) -> Result<TrelloSignInResult, BoardError> {
        let token = match result {
            LoopbackSignInResult::Done(token) => token,
            LoopbackSignInResult::Cancelled => {
                return Ok(TrelloSignInResult::Cancelled {
                    ok: Is,
                    cancelled: Is,
                });
            }
            LoopbackSignInResult::Failed(error) => {
                return Ok(TrelloSignInResult::Failed {
                    ok: Is,
                    cancelled: Is,
                    error,
                });
            }
        };
        let api_key = Secret(API_KEY.to_owned());
        self.trello
            .save_credential(TrelloConnectKind::KangenticKey, api_key, token)
            .await?;
        Ok(TrelloSignInResult::Ok { ok: Is })
    }

    /// Opens the page of the waiting sign-in again.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    pub async fn reopen_sign_in(&self) -> Result<(), BoardError> {
        self.sign_ins
            .reopen(LoopbackProvider::Trello)
            .await
            .map(|_| ())
    }

    /// Stops the waiting sign-in.
    pub fn cancel_sign_in(&self) {
        self.sign_ins.cancel(LoopbackProvider::Trello);
    }

    /// The boards the user can pick from.
    ///
    /// # Errors
    ///
    /// With anything but a refused or missing sign-in.
    pub async fn list_boards(&self) -> Result<TrelloListBoardsResult, BoardError> {
        match self.trello.list_boards().await {
            Ok(boards) => Ok(TrelloListBoardsResult {
                boards,
                error: None,
            }),
            Err(
                error @ (BoardError::Refusal(_)
                | BoardError::Service(ServiceError { status: 401, .. })),
            ) => Ok(TrelloListBoardsResult {
                boards: Vec::new(),
                error: Some(error.to_string()),
            }),
            Err(error) => Err(error),
        }
    }

    /// Forgets the saved sign-in.
    ///
    /// # Errors
    ///
    /// When the file cannot be deleted.
    pub async fn clear_credential(&self) -> Result<(), BoardError> {
        self.trello.clear_credential().await
    }
}
