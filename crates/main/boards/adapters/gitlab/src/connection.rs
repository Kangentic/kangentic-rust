//! What the connect dialog asks: `ipc-handlers.ts`.

use std::sync::Arc;

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::Browser;
use kangentic_boards_shared::shared::loopback_sign_in::{
    LoopbackProvider, LoopbackSignInResult, LoopbackSignIns,
};
use kangentic_boards_shared::shared::network_error::network_code;
use kangentic_boards_shared::shared::reports::{HandledReport, ReportLevel, Reporter};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    GitLabAuthStatus, GitLabConnectErrorCode, GitLabConnectResult, GitLabConnectTokenInput,
    GitLabDetectServerResult, GitLabDetectServerResultFailedCode, Is, Secret,
};

use super::accounts::is_expected_scopes_failure;
use super::accounts::{GITLAB, GitLabAccounts, GitLabCredential, GitLabMethod, GitLabTokens};
use super::adapter::auth_status;
use super::client::GitLabClient;
use super::instance::{Instance, check};
use super::oauth::sign_in_options;
use super::source::{GITLAB_COM, is_gitlab_com, origin_of};
use crate::answer::{field, text};
use crate::js::to_iso_string;
use crate::service::{server_label, to_web_url};

/// Connects the app to a GitLab.
pub struct GitLabConnection {
    accounts: GitLabAccounts,
    sign_ins: LoopbackSignIns,
    browser: Arc<dyn Browser>,
    reports: Arc<dyn Reporter>,
}

/// `normalizeServerBase`: the address of a server as the user typed it.
pub(super) fn server_base(text: &str) -> Option<String> {
    let url = to_web_url(text)?;
    Some(format!(
        "{}{}",
        origin_of(&url),
        url.path().trim_end_matches('/')
    ))
}

fn failed(code: GitLabConnectErrorCode) -> GitLabConnectResult {
    failed_at(code, None, None, None)
}

const fn failed_at(
    code: GitLabConnectErrorCode,
    site: Option<String>,
    message: Option<String>,
    detail: Option<String>,
) -> GitLabConnectResult {
    GitLabConnectResult::Failed {
        ok: Is,
        code,
        message,
        site,
        detail,
    }
}

impl GitLabConnection {
    /// A connection over the app's sign-ins and its one list of those that wait for a browser. `reports` is the
    /// reporter made for pull requests.
    #[must_use]
    pub const fn new(
        accounts: GitLabAccounts,
        sign_ins: LoopbackSignIns,
        browser: Arc<dyn Browser>,
        reports: Arc<dyn Reporter>,
    ) -> Self {
        Self {
            accounts,
            sign_ins,
            browser,
            reports,
        }
    }

    /// Whether the user is signed in to the GitLab that a link or a saved source names.
    ///
    /// # Errors
    ///
    /// When it is not a link to a GitLab.
    pub async fn auth_status(&self, target: Option<&str>) -> Result<GitLabAuthStatus, BoardError> {
        auth_status(&self.accounts, target).await
    }

    /// `detectGitLabServer`: which GitLab the user typed.
    ///
    /// # Errors
    ///
    /// When it cannot be asked for a reason other than the network.
    pub async fn detect_server(
        &self,
        site_or_url: &str,
    ) -> Result<GitLabDetectServerResult, BoardError> {
        let failed = |code, site, detail| GitLabDetectServerResult::Failed {
            ok: Is,
            code,
            site,
            detail,
        };
        let Some(base) = server_base(site_or_url) else {
            return Ok(failed(
                GitLabDetectServerResultFailedCode::Invalid,
                None,
                None,
            ));
        };
        let label = || Some(server_label(&base).to_owned());
        Ok(match check(&self.accounts, &base).await? {
            Instance::GitLab(site) => GitLabDetectServerResult::Ok {
                ok: Is,
                is_git_lab_com: is_gitlab_com(&site),
                // `isGitLabSignInAvailable`: the browser only signs in to gitlab.com.
                sign_in_available: is_gitlab_com(&site),
                site,
            },
            Instance::Other => failed(GitLabDetectServerResultFailedCode::NotGitlab, label(), None),
            Instance::Unreachable(reason) => failed(
                GitLabDetectServerResultFailedCode::Unreachable,
                label(),
                Some(reason),
            ),
        })
    }

    /// `connectGitLabToken`: checks a pasted token with the GitLab, and saves it.
    ///
    /// # Errors
    ///
    /// When it cannot be saved, or GitLab's answer has no user in it.
    pub async fn connect_token(
        &self,
        input: &GitLabConnectTokenInput,
    ) -> Result<GitLabConnectResult, BoardError> {
        let token = trim(&input.token.0);
        if token.is_empty() {
            return Ok(failed(GitLabConnectErrorCode::Invalid));
        }
        let site = match self.detect_server(&input.site).await? {
            GitLabDetectServerResult::Ok { site, .. } => site,
            GitLabDetectServerResult::Failed {
                code, site, detail, ..
            } => {
                let code = match code {
                    GitLabDetectServerResultFailedCode::NotGitlab => {
                        GitLabConnectErrorCode::NotGitlab
                    }
                    GitLabDetectServerResultFailedCode::Unreachable => {
                        GitLabConnectErrorCode::Unreachable
                    }
                    GitLabDetectServerResultFailedCode::Invalid => GitLabConnectErrorCode::Invalid,
                };
                return Ok(failed_at(code, site, None, detail));
            }
        };
        self.verify_and_save(GitLabCredential {
            site,
            method: GitLabMethod::Token,
            secret: Secret(token.to_owned()),
            refresh_token: None,
            expires_at: None,
            account: String::new(),
            saved_at: String::new(),
            scopes: None,
        })
        .await
    }

    /// `signInToGitLab`: signs in through the browser.
    ///
    /// # Errors
    ///
    /// When GitLab does not take what the browser brought, or the sign-in cannot be saved.
    pub async fn sign_in(&self, site: &str) -> Result<GitLabConnectResult, BoardError> {
        let base = server_base(site).unwrap_or_default();
        if !is_gitlab_com(&base) {
            let site = Some(server_label(&base).to_owned());
            return Ok(failed_at(GitLabConnectErrorCode::Invalid, site, None, None));
        }
        let options = sign_in_options(self.accounts.clone(), self.browser.clone())?;
        self.finish(self.sign_ins.run(options).await?).await
    }

    pub(super) async fn finish(
        &self,
        result: LoopbackSignInResult<GitLabTokens>,
    ) -> Result<GitLabConnectResult, BoardError> {
        let tokens = match result {
            LoopbackSignInResult::Done(tokens) => tokens,
            LoopbackSignInResult::Cancelled => {
                return Ok(failed(GitLabConnectErrorCode::Cancelled));
            }
            LoopbackSignInResult::Failed(message) => {
                let code = GitLabConnectErrorCode::SignInFailed;
                return Ok(failed_at(code, None, Some(message), None));
            }
        };
        self.verify_and_save(GitLabCredential {
            site: GITLAB_COM.to_owned(),
            method: GitLabMethod::Oauth,
            secret: tokens.access_token,
            refresh_token: Some(tokens.refresh_token),
            expires_at: Some(tokens.expires_at),
            account: String::new(),
            saved_at: String::new(),
            scopes: tokens.scopes,
        })
        .await
    }

    /// `verifyAndSave`: asks who the sign-in is, and saves it with the answer.
    async fn verify_and_save(
        &self,
        credential: GitLabCredential,
    ) -> Result<GitLabConnectResult, BoardError> {
        let site = server_label(&credential.site).to_owned();
        let client = GitLabClient::new(&self.accounts, &credential);
        let user = match client.current_user().await {
            Ok(user) => user,
            Err(error) => {
                let unreachable = GitLabConnectErrorCode::Unreachable;
                if let Some(code) = network_code(&error) {
                    return Ok(failed_at(
                        unreachable,
                        Some(site),
                        None,
                        Some(code.to_owned()),
                    ));
                }
                let Some(refusal) = GITLAB.refusal(&error) else {
                    return Err(error);
                };
                return Ok(if matches!(refusal.status, 401 | 403) {
                    let said = refusal.code.clone();
                    failed_at(GitLabConnectErrorCode::Rejected, Some(site), said, None)
                } else {
                    failed_at(
                        unreachable,
                        Some(site),
                        None,
                        Some(refusal.status.to_string()),
                    )
                });
            }
        };
        let account = text(field(&user, "username")?);
        let scopes = match credential.scopes {
            Some(scopes) => Some(scopes),
            None => self.scopes_of(&client, credential.method).await,
        };
        let credential = GitLabCredential {
            account: account.clone(),
            saved_at: to_iso_string(self.accounts.clock.now_ms()).unwrap_or_default(),
            scopes,
            ..credential
        };
        self.accounts.save(credential).await?;
        Ok(GitLabConnectResult::Ok {
            ok: Is,
            site,
            account,
        })
    }

    /// `scopesOf`: what the sign-in may do. It is kept without when GitLab does not say.
    async fn scopes_of(&self, client: &GitLabClient, method: GitLabMethod) -> Option<Vec<String>> {
        client.token_scopes(method).await.unwrap_or_else(|error| {
            if !is_expected_scopes_failure(&error) {
                let report = HandledReport {
                    tags: vec![
                        ("provider", "gitlab".to_owned()),
                        ("stage", "connect_scopes".to_owned()),
                    ],
                    detail_tags: Vec::new(),
                    level: ReportLevel::Error,
                };
                self.reports.report(&error, report);
            }
            tracing::warn!(
                error = error.name(),
                "[gitlab/connect] token scopes unavailable"
            );
            None
        })
    }

    /// Opens the page of the waiting sign-in again.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    pub async fn reopen_sign_in(&self) -> Result<(), BoardError> {
        self.sign_ins
            .reopen(LoopbackProvider::Gitlab)
            .await
            .map(|_| ())
    }

    /// Stops the waiting sign-in.
    pub fn cancel_sign_in(&self) {
        self.sign_ins.cancel(LoopbackProvider::Gitlab);
    }
}
