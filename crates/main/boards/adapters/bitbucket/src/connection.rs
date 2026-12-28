//! What the connect dialog asks: `ipc-handlers.ts`.

use std::sync::{Arc, LazyLock};

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::Browser;
use kangentic_boards_shared::shared::loopback_sign_in::{
    LoopbackProvider, LoopbackSignInResult, LoopbackSignIns,
};
use kangentic_boards_shared::shared::network_error::network_code;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    BitbucketAuthStatus, BitbucketConnectErrorCode, BitbucketConnectResult,
    BitbucketConnectTokenInput, BitbucketDeployment, BitbucketDetectServerResult,
    BitbucketDetectServerResultFailedCode, Is, Secret,
};
use regex::Regex;

use super::accounts::{
    BITBUCKET, BitbucketAccounts, BitbucketCredential, BitbucketMethod, BitbucketTokens,
};
use super::adapter::{auth_status, deployment_of, probe};
use super::client::BitbucketClient;
use super::oauth::sign_in_options;
use super::source::{CLOUD_SITE, is_cloud, origin_of};
use crate::js::{pattern, to_iso_string};
use crate::service::{server_label, to_web_url};
use crate::site_accounts::Probe;

/// Connects the app to a Bitbucket.
pub struct BitbucketConnection {
    accounts: BitbucketAccounts,
    sign_ins: LoopbackSignIns,
    browser: Arc<dyn Browser>,
}

/// `normalizeBitbucketBase`: the address of a server, from any link on it.
pub(super) fn server_base(text: &str) -> Option<String> {
    static PAGE: LazyLock<Regex> =
        LazyLock::new(|| pattern("/(?i-u:projects|users|plugins|rest|dashboard|scm)(?:/.*)?$"));
    let url = to_web_url(text)?;
    let origin = origin_of(&url);
    if is_cloud(&origin) {
        return Some(origin);
    }
    let path = PAGE.replace(url.path(), "");
    Some(format!("{origin}{}", path.trim_end_matches('/')))
}

const fn failed(
    code: BitbucketConnectErrorCode,
    site: Option<String>,
    message: Option<String>,
    detail: Option<String>,
) -> BitbucketConnectResult {
    BitbucketConnectResult::Failed {
        ok: Is,
        code,
        message,
        site,
        detail,
    }
}

impl BitbucketConnection {
    /// A connection over the app's sign-ins and its one list of those that wait for a browser.
    #[must_use]
    pub const fn new(
        accounts: BitbucketAccounts,
        sign_ins: LoopbackSignIns,
        browser: Arc<dyn Browser>,
    ) -> Self {
        Self {
            accounts,
            sign_ins,
            browser,
        }
    }

    /// Whether the user is signed in to the Bitbucket that a link or a saved source names.
    ///
    /// # Errors
    ///
    /// When it is not a link to a Bitbucket.
    pub async fn auth_status(
        &self,
        target: Option<&str>,
    ) -> Result<BitbucketAuthStatus, BoardError> {
        auth_status(&self.accounts, target).await
    }

    /// `detectBitbucketServer`: which Bitbucket the user typed.
    ///
    /// # Errors
    ///
    /// When it cannot be asked for a reason other than the network.
    pub async fn detect_server(
        &self,
        site_or_url: &str,
    ) -> Result<BitbucketDetectServerResult, BoardError> {
        use BitbucketDetectServerResultFailedCode as Code;

        let failed = |code, site, detail| BitbucketDetectServerResult::Failed {
            ok: Is,
            code,
            site,
            detail,
        };
        let Some(base) = server_base(site_or_url) else {
            return Ok(failed(Code::Invalid, None, None));
        };
        let label = Some(server_label(&base).to_owned());
        Ok(match probe(&self.accounts, &base).await? {
            Probe::Served => BitbucketDetectServerResult::Ok {
                ok: Is,
                deployment: deployment_of(&base),
                // The browser only signs in to bitbucket.org.
                sign_in_available: is_cloud(&base),
                site: base,
            },
            Probe::Other => failed(Code::NotBitbucket, label, None),
            Probe::Unreachable(reason) => failed(Code::Unreachable, label, Some(reason)),
        })
    }

    /// `connectBitbucketToken`: checks a pasted token with the Bitbucket, and saves it.
    ///
    /// # Errors
    ///
    /// When it cannot be saved.
    pub async fn connect_token(
        &self,
        input: &BitbucketConnectTokenInput,
    ) -> Result<BitbucketConnectResult, BoardError> {
        use BitbucketDetectServerResultFailedCode as Code;

        let token = trim(&input.token.0);
        if token.is_empty() {
            return Ok(failed(BitbucketConnectErrorCode::Invalid, None, None, None));
        }
        let (site, deployment) = match self.detect_server(&input.site).await? {
            BitbucketDetectServerResult::Ok {
                site, deployment, ..
            } => (site, deployment),
            BitbucketDetectServerResult::Failed {
                code, site, detail, ..
            } => {
                let code = match code {
                    Code::NotBitbucket => BitbucketConnectErrorCode::NotBitbucket,
                    Code::Unreachable => BitbucketConnectErrorCode::Unreachable,
                    Code::Invalid => BitbucketConnectErrorCode::Invalid,
                };
                return Ok(failed(code, site, None, detail));
            }
        };
        let (method, email) = match deployment {
            BitbucketDeployment::Cloud => {
                let email = trim(input.email.as_deref().unwrap_or_default());
                if email.is_empty() {
                    let site = Some(server_label(&site).to_owned());
                    return Ok(failed(BitbucketConnectErrorCode::Invalid, site, None, None));
                }
                (BitbucketMethod::ApiToken, Some(email.to_owned()))
            }
            BitbucketDeployment::Datacenter => (BitbucketMethod::HttpToken, None),
        };
        self.verify_and_save(BitbucketCredential {
            site,
            method,
            secret: Secret(token.to_owned()),
            email,
            refresh_token: None,
            expires_at: None,
            account: String::new(),
            saved_at: String::new(),
        })
        .await
    }

    /// `signInToBitbucket`: signs in through the browser.
    ///
    /// # Errors
    ///
    /// When the browser's answer makes no sense, or the sign-in cannot be saved.
    pub async fn sign_in(&self) -> Result<BitbucketConnectResult, BoardError> {
        let options = sign_in_options(self.accounts.clock.clone(), self.browser.clone())?;
        self.finish(self.sign_ins.run(options).await?).await
    }

    pub(super) async fn finish(
        &self,
        result: LoopbackSignInResult<BitbucketTokens>,
    ) -> Result<BitbucketConnectResult, BoardError> {
        let tokens = match result {
            LoopbackSignInResult::Done(tokens) => tokens,
            LoopbackSignInResult::Cancelled => {
                return Ok(failed(
                    BitbucketConnectErrorCode::Cancelled,
                    None,
                    None,
                    None,
                ));
            }
            LoopbackSignInResult::Failed(message) => {
                let code = BitbucketConnectErrorCode::SignInFailed;
                return Ok(failed(code, None, Some(message), None));
            }
        };
        self.verify_and_save(BitbucketCredential {
            site: CLOUD_SITE.to_owned(),
            method: BitbucketMethod::Oauth,
            secret: tokens.access_token,
            email: None,
            refresh_token: Some(tokens.refresh_token),
            expires_at: Some(tokens.expires_at),
            account: String::new(),
            saved_at: String::new(),
        })
        .await
    }

    /// `verifyAndSave`: asks who the sign-in is, and saves it with the answer.
    async fn verify_and_save(
        &self,
        credential: BitbucketCredential,
    ) -> Result<BitbucketConnectResult, BoardError> {
        use BitbucketConnectErrorCode as Code;

        let site = server_label(&credential.site).to_owned();
        let client = BitbucketClient::new(&self.accounts, &credential);
        let account = match client.current_user().await {
            Ok(account) => account,
            Err(error) => {
                if let Some(code) = network_code(&error) {
                    return Ok(failed(
                        Code::Unreachable,
                        Some(site),
                        None,
                        Some(code.to_owned()),
                    ));
                }
                if error.is_refusal() {
                    return Ok(failed(Code::NotBitbucket, Some(site), None, None));
                }
                let Some(refusal) = BITBUCKET.refusal(&error) else {
                    return Err(error);
                };
                return Ok(if matches!(refusal.status, 401 | 403) {
                    failed(Code::Rejected, Some(site), refusal.code.clone(), None)
                } else {
                    let status = refusal.status.to_string();
                    failed(Code::Unreachable, Some(site), None, Some(status))
                });
            }
        };
        let credential = BitbucketCredential {
            account: account.clone(),
            saved_at: to_iso_string(self.accounts.clock.now_ms()).unwrap_or_default(),
            ..credential
        };
        self.accounts.save(credential).await?;
        Ok(BitbucketConnectResult::Ok {
            ok: Is,
            site,
            account,
        })
    }

    /// Opens the page of the waiting sign-in again.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    pub async fn reopen_sign_in(&self) -> Result<(), BoardError> {
        self.sign_ins
            .reopen(LoopbackProvider::Bitbucket)
            .await
            .map(|_| ())
    }

    /// Stops the waiting sign-in.
    pub fn cancel_sign_in(&self) {
        self.sign_ins.cancel(LoopbackProvider::Bitbucket);
    }
}
