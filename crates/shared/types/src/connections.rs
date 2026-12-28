//! Connections to trackers and Git hosts.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Is, Secret};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsanaAuthStatus {
    /// True when a Personal Access Token is saved and validated.
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

string_enum! {
    pub enum JiraAuthStatusReason {
        None = "none",
        AmbiguousSite = "ambiguous-site",
    }
}

/// Whether Kangentic holds a Jira sign-in for the site a pasted link, typed JQL or saved source
/// names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraAuthStatus {
    pub connected: bool,
    /// Who the saved sign-in belongs to (an email or username), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Why it is not connected: `none` (nothing saved), `ambiguous-site` (the target names no site
    /// and several are connected, so a link is needed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<JiraAuthStatusReason>,
    /// The site the target resolved to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// What Connect can fill in again after a rejected token: never a secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefill: Option<BoardConnectPrefill>,
    /// False when this build carries no Atlassian OAuth client id, so Cloud offers only the API
    /// token.
    pub sign_in_available: bool,
}

/// The non-secret fields a provider's Connect dialog fills in again when it is reopened for a
/// sign-in that stopped working: the site, the method last used, and the email or username.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BoardConnectPrefill {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsanaSetPatInput {
    pub token: Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsanaSetPatResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

string_enum! {
    pub enum LinearAuthStatusKind {
        ApiKey = "api_key",
        Oauth = "oauth",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinearAuthStatus {
    /// True when a Linear credential (API key or browser sign-in) is saved.
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<LinearAuthStatusKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    /// False when this build carries no OAuth client id, so only the API key is offered.
    pub sign_in_available: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinearSetApiKeyInput {
    pub api_key: Secret,
}

/// The answer to a Connect: saved, cancelled, or Linear's own message for why not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearConnectResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearTeamSummary {
    pub id: String,
    /// The issue-id prefix (ENG in ENG-214), and the saved source's repository.
    pub key: String,
    pub name: String,
    /// The team URL a picked team is saved with; the Linear URL parser reads the key from it.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearListTeamsResult {
    pub teams: Vec<LinearTeamSummary>,
    /// Linear's message when the list could not load (a revoked key, an expired sign-in).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

string_enum! {
    /// Which Jira a site runs.
    pub enum JiraDeployment {
        Cloud = "cloud",
        Datacenter = "datacenter",
    }
}

string_enum! {
    /// How Kangentic signs in to a Jira site: an Atlassian API token with an email or Sign in with
    /// Atlassian (`oauth`) on Cloud, or a personal access token or a username and password on Data
    /// Center.
    pub enum JiraConnectMethod {
        ApiToken = "api-token",
        Pat = "pat",
        Password = "password",
        Oauth = "oauth",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JiraSignInInput {
    /// The site the sign-in must be able to open: a host, or any URL on it.
    pub site: String,
}

/// The answer to Sign in with Atlassian: saved for the site, cancelled (the user left the waiting
/// screen), or the reason it failed, Atlassian's own text when it gave one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JiraSignInResult {
    Ok {
        ok: Is<true>,
        site: String,
        account: String,
    },
    Cancelled {
        ok: Is<false>,
        cancelled: Is<true>,
    },
    Failed {
        ok: Is<false>,
        cancelled: Is<false>,
        error: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JiraDetectSiteResult {
    /// The site's base URL, normalized (`https://acme.atlassian.net`, a Data Center base with its
    /// context path).
    pub site: String,
    pub deployment: JiraDeployment,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JiraConnectInput {
    /// A host, or any URL on the site.
    pub site: String,
    pub method: JiraConnectMethod,
    /// Cloud API token only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Data Center password only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The API token, personal access token or password.
    pub secret: Secret,
}

string_enum! {
    /// Why a Connect failed.
    pub enum JiraConnectErrorCode {
        Rejected = "rejected",
        Unreachable = "unreachable",
        Captcha = "captcha",
        PasswordOff = "password-off",
        Invalid = "invalid",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JiraConnectResult {
    Ok {
        ok: Is<true>,
        site: String,
        account: String,
    },
    Failed {
        ok: Is<false>,
        code: JiraConnectErrorCode,
        /// The site, for the lines that name it.
        #[serde(skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        /// The network's own reason for `unreachable` (an errno such as ENOTFOUND).
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

string_enum! {
    /// How a Trello token was made: approved for Kangentic's own API key ("Sign in with Trello"),
    /// or for a key from a Trello app the user made.
    pub enum TrelloConnectKind {
        KangenticKey = "kangentic-key",
        OwnKey = "own-key",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrelloAuthStatus {
    /// True when a Trello API key and token are saved.
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<TrelloConnectKind>,
    /// False when this build carries no Kangentic API key, so only the user's own key is offered.
    pub sign_in_available: bool,
}

/// A pasted Trello token to check and save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrelloConnectInput {
    pub kind: TrelloConnectKind,
    /// The user's own key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    pub token: Secret,
}

string_enum! {
    pub enum TrelloConnectResultField {
        ApiKey = "apiKey",
        Token = "token",
    }
}

/// The answer to a Connect: saved, or Trello's own text and the field it blames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrelloConnectResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<TrelloConnectResultField>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The answer to Sign in with Trello on Kangentic's key: saved, cancelled (the user left the
/// waiting screen), or why it failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TrelloSignInResult {
    Ok {
        ok: Is<true>,
    },
    Cancelled {
        ok: Is<false>,
        cancelled: Is<true>,
    },
    Failed {
        ok: Is<false>,
        cancelled: Is<false>,
        error: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrelloOpenApprovalInput {
    pub kind: TrelloConnectKind,
    /// The user's own key, for `own-key`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrelloBoardSummary {
    pub id: String,
    /// The id in the board's URL, and the saved source's repository.
    pub short_link: String,
    pub name: String,
    /// The board URL a picked board is saved with; the Trello URL parser reads the short link from
    /// it.
    pub url: String,
    /// The board's Workspace, or null for one the token cannot read.
    #[serde(deserialize_with = "required")]
    pub workspace_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrelloListBoardsResult {
    pub boards: Vec<TrelloBoardSummary>,
    /// Trello's own text when the list could not load (a revoked token).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

string_enum! {
    pub enum GitLabAuthStatusReason {
        None = "none",
    }
}

/// Whether Kangentic holds a GitLab sign-in for the server a pasted link or a saved source names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLabAuthStatus {
    pub connected: bool,
    /// The server's base URL the target resolved to (`https://gitlab.com`, a self-managed base with
    /// any path prefix).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// Who the saved sign-in belongs to (a GitLab username), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// True when GitLab granted the saved sign-in less than the `api` scope (a `read_api` token
    /// from before Kangentic asked for `api`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    /// What Connect fills in: the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefill: Option<BoardConnectPrefill>,
    /// `none`: nothing saved for that server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<GitLabAuthStatusReason>,
}

string_enum! {
    pub enum GitLabDetectServerResultFailedCode {
        NotGitlab = "not-gitlab",
        Unreachable = "unreachable",
        Invalid = "invalid",
    }
}

/// The server the Connect dialog's Server field names, checked against GitLab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum GitLabDetectServerResult {
    Ok {
        ok: Is<true>,
        /// The server's base URL, normalized.
        site: String,
        /// True for gitlab.com, whose sign-in Kangentic registers itself.
        is_git_lab_com: bool,
        /// True when this build can sign in through the browser on this server.
        sign_in_available: bool,
    },
    Failed {
        ok: Is<false>,
        /// `not-gitlab`: the server answers, but not as GitLab.
        code: GitLabDetectServerResultFailedCode,
        #[serde(skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        /// The network's own reason for `unreachable` (an errno such as ENOTFOUND).
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitLabConnectTokenInput {
    /// A host, a base URL, or any link on the server.
    pub site: String,
    pub token: Secret,
}

string_enum! {
    /// Why a Connect failed.
    pub enum GitLabConnectErrorCode {
        Rejected = "rejected",
        Unreachable = "unreachable",
        NotGitlab = "not-gitlab",
        Invalid = "invalid",
        SignInFailed = "sign-in-failed",
        Cancelled = "cancelled",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GitLabConnectResult {
    Ok {
        ok: Is<true>,
        site: String,
        account: String,
    },
    Failed {
        ok: Is<false>,
        code: GitLabConnectErrorCode,
        /// GitLab's own message, shown as sent (`401 Unauthorized`).
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        /// The server, for the lines that name it.
        #[serde(skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        /// The network's own reason for `unreachable`.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

string_enum! {
    /// Which Bitbucket a server runs: bitbucket.org, or Data Center on the customer's own server.
    pub enum BitbucketDeployment {
        Cloud = "cloud",
        Datacenter = "datacenter",
    }
}

string_enum! {
    pub enum BitbucketAuthStatusReason {
        None = "none",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BitbucketAuthStatus {
    pub connected: bool,
    /// The server's base URL the target resolved to (`https://bitbucket.org`, a Data Center base
    /// with any context path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deployment: Option<BitbucketDeployment>,
    /// Who the saved sign-in belongs to, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// What Connect fills in: the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefill: Option<BoardConnectPrefill>,
    /// `none`: nothing saved for that server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<BitbucketAuthStatusReason>,
}

string_enum! {
    pub enum BitbucketDetectServerResultFailedCode {
        NotBitbucket = "not-bitbucket",
        Unreachable = "unreachable",
        Invalid = "invalid",
    }
}

/// The server the Connect dialog's Server field names, checked against Bitbucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum BitbucketDetectServerResult {
    Ok {
        ok: Is<true>,
        /// The server's base URL, normalized.
        site: String,
        deployment: BitbucketDeployment,
        /// True when this build can sign in through the browser on this server (bitbucket.org with
        /// a client id).
        sign_in_available: bool,
    },
    Failed {
        ok: Is<false>,
        /// `not-bitbucket`: the server answers, but not as Bitbucket.
        code: BitbucketDetectServerResultFailedCode,
        #[serde(skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        /// The network's own reason for `unreachable` (an errno such as ENOTFOUND).
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BitbucketConnectTokenInput {
    /// A host, a base URL, or any link on the server.
    pub site: String,
    pub token: Secret,
    /// Bitbucket Cloud only: the Atlassian account email an API token is sent with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

string_enum! {
    /// Why a Connect failed.
    pub enum BitbucketConnectErrorCode {
        Rejected = "rejected",
        Unreachable = "unreachable",
        NotBitbucket = "not-bitbucket",
        Invalid = "invalid",
        SignInFailed = "sign-in-failed",
        Cancelled = "cancelled",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BitbucketConnectResult {
    Ok {
        ok: Is<true>,
        site: String,
        account: String,
    },
    Failed {
        ok: Is<false>,
        code: BitbucketConnectErrorCode,
        /// Bitbucket's own message, shown as sent.
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        /// The server, for the lines that name it.
        #[serde(skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        /// The network's own reason for `unreachable`.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}
