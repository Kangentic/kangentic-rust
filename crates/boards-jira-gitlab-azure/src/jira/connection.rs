//! What the connect dialog asks: `ipc-handlers.ts`.

use std::sync::Arc;

use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::outside::Browser;
use kangentic_boards_github_linear::shared::loopback_sign_in::{
    LoopbackProvider, LoopbackSignInResult, LoopbackSignIns,
};
use kangentic_boards_github_linear::shared::network_error::network_code;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    Is, JiraAuthStatus, JiraConnectErrorCode, JiraConnectInput, JiraConnectMethod, JiraConnectResult,
    JiraDeployment, JiraDetectSiteResult, JiraSignInInput, JiraSignInResult, Secret,
};
use serde_json::Value;

use super::accounts::{JiraAccounts, JiraCredential};
use super::adapter::auth_status;
use super::client::{JiraClient, as_http_error, fetch_cloud_id};
use super::oauth::{IsNetworkFailure, sign_in_options};
use super::site;
use crate::answer::{field, filled};
use crate::js::to_iso_string;
use crate::service::server_label;

/// Connects the app to a Jira.
pub struct JiraConnection {
    accounts: JiraAccounts,
    sign_ins: LoopbackSignIns,
    browser: Arc<dyn Browser>,
    is_network_failure: IsNetworkFailure,
}

const fn failed(
    code: JiraConnectErrorCode,
    site: Option<String>,
    detail: Option<String>,
) -> JiraConnectResult {
    JiraConnectResult::Failed {
        ok: Is,
        code,
        site,
        detail,
    }
}

impl JiraConnection {
    /// A connection over the app's sign-ins and its one list of those that wait for a browser.
    #[must_use]
    pub const fn new(
        accounts: JiraAccounts,
        sign_ins: LoopbackSignIns,
        browser: Arc<dyn Browser>,
        is_network_failure: IsNetworkFailure,
    ) -> Self {
        Self {
            accounts,
            sign_ins,
            browser,
            is_network_failure,
        }
    }

    /// Whether the user is signed in to the Jira that a link, a search or a saved source names.
    ///
    /// # Errors
    ///
    /// When it is a link that names nothing in a Jira.
    pub async fn auth_status(&self, target: Option<&str>) -> Result<JiraAuthStatus, BoardError> {
        auth_status(&self.accounts, target).await
    }

    /// Which Jira the user typed, and whether it is Atlassian's own.
    ///
    /// # Errors
    ///
    /// When it is not an address.
    pub async fn detect_site(&self, site_or_url: &str) -> Result<JiraDetectSiteResult, BoardError> {
        let site = site::normalize(site_or_url)?;
        let deployment = site::detect_deployment(&*self.accounts.http, &site).await?;
        Ok(JiraDetectSiteResult { site, deployment })
    }

    /// `connectJiraSite`: checks a pasted token or password with the Jira, and saves it.
    ///
    /// # Errors
    ///
    /// When it cannot be saved, or Jira's answer has no user in it.
    pub async fn connect(&self, input: &JiraConnectInput) -> Result<JiraConnectResult, BoardError> {
        let invalid = || failed(JiraConnectErrorCode::Invalid, None, None);
        let given = |text: &Option<String>| trim(text.as_deref().unwrap_or_default()).to_owned();
        let secret = trim(&input.secret.0);
        let (email, username) = (given(&input.email), given(&input.username));
        let (email, username) = match input.method {
            JiraConnectMethod::ApiToken if !email.is_empty() => (Some(email), None),
            JiraConnectMethod::Password if !username.is_empty() => (None, Some(username)),
            // It names the account of a token when Jira does not.
            JiraConnectMethod::Pat => (None, None),
            _ => return Ok(invalid()),
        };
        if secret.is_empty() {
            return Ok(invalid());
        }
        let site = match site::normalize(&input.site) {
            Ok(site) => site,
            Err(error) if error.is_refusal() => return Ok(invalid()),
            Err(error) => return Err(error),
        };
        let label = server_label(&site).to_owned();
        let deployment = site::detect_deployment(&*self.accounts.http, &site).await?;
        let credential = JiraCredential {
            site,
            deployment,
            method: input.method,
            account: email.clone().unwrap_or_else(|| given(&input.username)),
            email,
            username,
            secret: Secret(secret.to_owned()),
            refresh_token: None,
            expires_at: None,
            cloud_id: None,
            via_gateway: None,
            saved_at: to_iso_string(self.accounts.clock.now_ms()).unwrap_or_default(),
        };
        let client = JiraClient::new(self.accounts.clone(), credential.clone());
        let error = match client.myself().await {
            Ok(myself) => {
                let account = filled(field(&myself, "emailAddress")?)
                    .or_else(|| filled(&myself["name"]))
                    .or_else(|| filled(&myself["displayName"]));
                let account = account.unwrap_or(&credential.account).to_owned();
                return self.save(credential, label, account).await;
            }
            Err(error) => error,
        };
        let failed = |code, detail| Ok(failed(code, Some(label.clone()), detail));
        if let Some(code) = network_code(&error) {
            return failed(JiraConnectErrorCode::Unreachable, Some(code.to_owned()));
        }
        let Some(status) = as_http_error(&error).map(|error| error.status) else {
            return Err(error);
        };
        let is_refused = matches!(status, 401 | 403);
        if input.method == JiraConnectMethod::Password {
            let refusal = client.refusal();
            if refusal.login_reason.as_deref() == Some("AUTHENTICATION_DENIED") {
                return failed(JiraConnectErrorCode::Captcha, None);
            }
            if is_refused && refusal.body.to_ascii_lowercase().contains("basic auth") {
                return failed(JiraConnectErrorCode::PasswordOff, None);
            }
        }
        if deployment == JiraDeployment::Cloud
            && input.method == JiraConnectMethod::ApiToken
            && matches!(status, 401 | 404)
            && let Some((credential, myself)) = self.try_gateway(&credential).await
        {
            let account = filled(field(&myself, "emailAddress")?).unwrap_or(&credential.account);
            let account = account.to_owned();
            return self.save(credential, label, account).await;
        }
        if is_refused {
            return failed(JiraConnectErrorCode::Rejected, None);
        }
        let detail = (status >= 300).then(|| status.to_string());
        failed(JiraConnectErrorCode::Unreachable, detail)
    }

    async fn save(
        &self,
        credential: JiraCredential,
        site: String,
        account: String,
    ) -> Result<JiraConnectResult, BoardError> {
        let credential = JiraCredential {
            account: account.clone(),
            ..credential
        };
        self.accounts.save(credential).await?;
        Ok(JiraConnectResult::Ok {
            ok: Is,
            site,
            account,
        })
    }

    /// `tryGateway`: a token with scopes only works through Atlassian's gateway.
    async fn try_gateway(&self, credential: &JiraCredential) -> Option<(JiraCredential, Value)> {
        let cloud_id = fetch_cloud_id(&*self.accounts.http, &credential.site)
            .await
            .ok()??;
        let credential = JiraCredential {
            cloud_id: Some(cloud_id),
            via_gateway: Some(true),
            ..credential.clone()
        };
        let client = JiraClient::new(self.accounts.clone(), credential.clone());
        let myself = client.myself().await.ok()?;
        Some((credential, myself))
    }

    /// `signInJiraSite`: signs in through the browser.
    ///
    /// # Errors
    ///
    /// When it is not an address, or the sign-in cannot be saved.
    pub async fn sign_in(&self, input: &JiraSignInInput) -> Result<JiraSignInResult, BoardError> {
        let site = site::normalize(&input.site)?;
        let options = sign_in_options(
            self.accounts.clone(),
            site,
            self.browser.clone(),
            self.is_network_failure,
        )?;
        self.finish(self.sign_ins.run(options).await?).await
    }

    pub(super) async fn finish(
        &self,
        result: LoopbackSignInResult<JiraCredential>,
    ) -> Result<JiraSignInResult, BoardError> {
        Ok(match result {
            LoopbackSignInResult::Done(credential) => {
                let (site, account) = (
                    server_label(&credential.site).to_owned(),
                    credential.account.clone(),
                );
                self.accounts.save(credential).await?;
                JiraSignInResult::Ok {
                    ok: Is,
                    site,
                    account,
                }
            }
            LoopbackSignInResult::Cancelled => JiraSignInResult::Cancelled {
                ok: Is,
                cancelled: Is,
            },
            LoopbackSignInResult::Failed(error) => JiraSignInResult::Failed {
                ok: Is,
                cancelled: Is,
                error,
            },
        })
    }

    /// Opens the page of the waiting sign-in again.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    pub async fn reopen_sign_in(&self) -> Result<(), BoardError> {
        self.sign_ins.reopen(LoopbackProvider::Jira).await.map(|_| ())
    }

    /// Stops the waiting sign-in.
    pub fn cancel_sign_in(&self) {
        self.sign_ins.cancel(LoopbackProvider::Jira);
    }
}
