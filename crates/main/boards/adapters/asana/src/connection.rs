//! What the connect dialog asks: `ipc-handlers.ts`.

use kangentic_boards_shared::error::BoardError;
use kangentic_i18n::t;
use kangentic_shared_domain::js::{is_space, length, trim};
use kangentic_shared_types::{AsanaAuthStatus, AsanaSetPatInput, AsanaSetPatResult, Secret};

use super::client::{AsanaAccount, AsanaClient};
use crate::answer::nested;

const SHORTEST_TOKEN: usize = 30;

/// Connects the app to Asana.
pub struct AsanaConnection {
    account: AsanaAccount,
}

const fn refused(error: String) -> AsanaSetPatResult {
    AsanaSetPatResult {
        ok: false,
        error: Some(error),
        email: None,
    }
}

impl AsanaConnection {
    /// A connection to the same Asana and file as this client's. What the client remembers stays its own.
    #[must_use]
    pub fn new(client: &AsanaClient) -> Self {
        Self {
            account: client.account.clone(),
        }
    }

    /// Whether there is a saved token, and whose it is.
    pub async fn auth_status(&self) -> AsanaAuthStatus {
        let credential = self.account.load().await;
        AsanaAuthStatus {
            connected: credential.is_some(),
            email: credential
                .map(|credential| credential.user_email)
                .filter(|email| !email.is_empty()),
            message: None,
        }
    }

    /// Checks a pasted token with Asana, and saves it. Whatever fails is in the answer.
    pub async fn set_token(&self, input: &AsanaSetPatInput) -> AsanaSetPatResult {
        let token = trim(&input.token.0);
        if token.is_empty() {
            return refused(t!("Personal Access Token cannot be empty."));
        }
        if length(token) < SHORTEST_TOKEN || token.contains(is_space) {
            return refused(t!(
                "That does not look like an Asana Personal Access Token. Copy the full token from app.asana.com/0/my-apps."
            ));
        }
        let token = Secret(token.to_owned());
        let saved = async {
            let user = self.account.validate(&token).await?;
            let email = nested(&user, "data", "email")?.as_str().unwrap_or_default();
            self.account.save(token.clone(), email.to_owned()).await?;
            Ok::<_, BoardError>(email.to_owned())
        };
        match saved.await {
            Ok(email) => AsanaSetPatResult {
                ok: true,
                error: None,
                email: Some(email).filter(|email| !email.is_empty()),
            },
            Err(error) => refused(error.to_string()),
        }
    }

    /// Deletes the saved token.
    ///
    /// # Errors
    ///
    /// When the file cannot be deleted.
    pub async fn clear_credential(&self) -> Result<(), BoardError> {
        self.account.file.clear().await
    }
}
