//! What an import needs of this computer: the shell the user chose, for a project's own script, and the user's browser
//! for a sign-in.

use async_trait::async_trait;
use kangentic_boards_import_script::UsersShell;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::Browser;

use crate::pty::live_sessions::SessionsAfar;
use crate::window::window_link::WindowLink;
use crate::window_messages::WindowCall;

/// The browser the user has, opened by the window's program.
pub struct UsersBrowser(pub WindowLink);

#[async_trait]
impl Browser for UsersBrowser {
    async fn open(&self, url: &str) -> Result<(), BoardError> {
        let opened = self.0.ask::<()>(WindowCall::OpenLink(url.to_owned()));
        opened
            .await
            .map_err(|error| BoardError::Other(error.to_string()))
    }
}

#[async_trait]
impl UsersShell for SessionsAfar {
    async fn shell(&self) -> Result<String, BoardError> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        self.0.tell(move |manager| {
            let shell = manager.shell();
            tokio::task::spawn_local(async move {
                // Nobody waits any more when this fails.
                let _ = answer.send(shell.await);
            });
        });
        answered
            .await
            .map_err(|error| BoardError::Other(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_sign_in_page_that_no_window_can_open_is_an_error() {
        let panes = std::sync::Arc::new(kangentic_browser_pane::UnavailablePanes);
        let browser = UsersBrowser(WindowLink::new(panes).0);
        let refused = browser.open("https://example.com/").await.unwrap_err();
        assert_eq!(refused.to_string(), "no window is open");
    }
}
