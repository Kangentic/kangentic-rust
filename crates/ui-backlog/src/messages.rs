//! What these screens ask the core.

use kangentic_core_link::Request;
use kangentic_shared_types::{
    AsanaAuthStatus, AsanaSetPatInput, AsanaSetPatResult, BitbucketAuthStatus, BitbucketConnectResult,
    BitbucketConnectTokenInput, BitbucketDetectServerResult, GitLabAuthStatus, GitLabConnectResult,
    GitLabConnectTokenInput, GitLabDetectServerResult, JiraAuthStatus, JiraConnectInput, JiraConnectResult,
    JiraDetectSiteResult, JiraSignInInput, JiraSignInResult, LinearAuthStatus, ResolveIssueLinkResult,
    TrelloAuthStatus, TrelloConnectInput, TrelloConnectResult, TrelloListBoardsResult,
    TrelloOpenApprovalInput, TrelloSignInResult, ipc,
};
use serde::{Deserialize, Serialize};

/// Declares requests: the method of the original, its parameters, its channel and its answer.
macro_rules! requests {
    ($(
        $(#[$meta:meta])*
        $name:ident { $($(#[$field_meta:meta])* $field:ident: $type:ty),* $(,)? } = $channel:ident => $answer:ty;
    )+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($(#[$field_meta])* pub $field: $type,)* }

        impl Request for $name {
            const NAME: &'static str = ipc::$channel;
            type Answer = $answer;
        }
    )+};
}

requests! {
    /// `tasks.resolveIssueLink`: the issue a pasted link or `#n` names.
    ResolveIssueLink {
        text: String,
        project_id: Option<String>,
        task_id: Option<String>,
    } = TASK_RESOLVE_ISSUE_LINK => ResolveIssueLinkResult;

    /// `backlog.asana.authStatus`
    AskAsanaAuthStatus {} = BOARDS_ASANA_AUTH_STATUS => AsanaAuthStatus;
    /// `backlog.asana.setPat`
    SetAsanaPat { input: AsanaSetPatInput } = BOARDS_ASANA_SET_PAT => AsanaSetPatResult;

    /// `backlog.jira.authStatus`: whether a sign-in is saved for the site a link, typed JQL or a saved source names.
    AskJiraAuthStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    } = BOARDS_JIRA_AUTH_STATUS => JiraAuthStatus;
    /// `backlog.jira.detectSite`: the address of a site, and whether it is Jira Cloud.
    DetectJiraSite { site_or_url: String } = BOARDS_JIRA_DETECT_SITE => JiraDetectSiteResult;
    /// `backlog.jira.connect`: checks a token or a password, and saves it when Jira takes it.
    ConnectJira { input: JiraConnectInput } = BOARDS_JIRA_CONNECT => JiraConnectResult;
    /// `backlog.jira.signIn`: answers once the browser is done.
    SignInToJira { input: JiraSignInInput } = BOARDS_JIRA_SIGN_IN => JiraSignInResult;
    /// `backlog.jira.reopenSignIn`
    ReopenJiraSignIn {} = BOARDS_JIRA_REOPEN_SIGN_IN => ();
    /// `backlog.jira.cancelSignIn`
    CancelJiraSignIn {} = BOARDS_JIRA_CANCEL_SIGN_IN => ();

    /// `backlog.linear.authStatus`
    AskLinearAuthStatus {} = BOARDS_LINEAR_AUTH_STATUS => LinearAuthStatus;
    /// `backlog.linear.reopenSignIn`
    ReopenLinearSignIn {} = BOARDS_LINEAR_REOPEN_SIGN_IN => ();
    /// `backlog.linear.cancelSignIn`
    CancelLinearSignIn {} = BOARDS_LINEAR_CANCEL_SIGN_IN => ();

    /// `backlog.trello.authStatus`
    AskTrelloAuthStatus {} = BOARDS_TRELLO_AUTH_STATUS => TrelloAuthStatus;
    /// `backlog.trello.connect`: checks a key and a token, and saves them when Trello takes them.
    ConnectTrello { input: TrelloConnectInput } = BOARDS_TRELLO_CONNECT => TrelloConnectResult;
    /// `backlog.trello.openApproval`: opens the page that shows the token for a key.
    OpenTrelloApproval { input: TrelloOpenApprovalInput } = BOARDS_TRELLO_OPEN_APPROVAL => ();
    /// `backlog.trello.signIn`: answers once the browser is done.
    SignInToTrello {} = BOARDS_TRELLO_SIGN_IN => TrelloSignInResult;
    /// `backlog.trello.listBoards`
    ListTrelloBoards {} = BOARDS_TRELLO_LIST_BOARDS => TrelloListBoardsResult;
    /// `backlog.trello.reopenSignIn`
    ReopenTrelloSignIn {} = BOARDS_TRELLO_REOPEN_SIGN_IN => ();
    /// `backlog.trello.cancelSignIn`
    CancelTrelloSignIn {} = BOARDS_TRELLO_CANCEL_SIGN_IN => ();

    /// `backlog.gitlab.authStatus`: whether a sign-in is saved for the server a link or a saved source names.
    AskGitLabAuthStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    } = BOARDS_GITLAB_AUTH_STATUS => GitLabAuthStatus;
    /// `backlog.gitlab.detectServer`: the address of a server, and whether it runs GitLab.
    DetectGitLabServer { site_or_url: String } = BOARDS_GITLAB_DETECT_SERVER => GitLabDetectServerResult;
    /// `backlog.gitlab.connectToken`: checks a token, and saves it when GitLab takes it.
    ConnectGitLabToken { input: GitLabConnectTokenInput } = BOARDS_GITLAB_CONNECT_TOKEN => GitLabConnectResult;
    /// `backlog.gitlab.signIn`: answers once the browser is done.
    SignInToGitLab { site: String } = BOARDS_GITLAB_SIGN_IN => GitLabConnectResult;
    /// `backlog.gitlab.reopenSignIn`
    ReopenGitLabSignIn {} = BOARDS_GITLAB_REOPEN_SIGN_IN => ();
    /// `backlog.gitlab.cancelSignIn`
    CancelGitLabSignIn {} = BOARDS_GITLAB_CANCEL_SIGN_IN => ();

    /// `backlog.bitbucket.authStatus`: whether a sign-in is saved for the server a link or a saved source names.
    AskBitbucketAuthStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    } = BOARDS_BITBUCKET_AUTH_STATUS => BitbucketAuthStatus;
    /// `backlog.bitbucket.detectServer`: the address of a server, and whether it runs Bitbucket.
    DetectBitbucketServer {
        site_or_url: String,
    } = BOARDS_BITBUCKET_DETECT_SERVER => BitbucketDetectServerResult;
    /// `backlog.bitbucket.connectToken`: checks a token, and saves it when Bitbucket takes it.
    ConnectBitbucketToken {
        input: BitbucketConnectTokenInput,
    } = BOARDS_BITBUCKET_CONNECT_TOKEN => BitbucketConnectResult;
    /// `backlog.bitbucket.signIn`: answers once the browser is done.
    SignInToBitbucket {} = BOARDS_BITBUCKET_SIGN_IN => BitbucketConnectResult;
    /// `backlog.bitbucket.reopenSignIn`
    ReopenBitbucketSignIn {} = BOARDS_BITBUCKET_REOPEN_SIGN_IN => ();
    /// `backlog.bitbucket.cancelSignIn`
    CancelBitbucketSignIn {} = BOARDS_BITBUCKET_CANCEL_SIGN_IN => ();
}
