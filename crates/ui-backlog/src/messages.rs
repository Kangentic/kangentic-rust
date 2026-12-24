//! What these screens ask the core.

use kangentic_core_link::Request;
use kangentic_shared_types::{
    AsanaAuthStatus, BitbucketAuthStatus, GitLabAuthStatus, JiraAuthStatus, LinearAuthStatus,
    ResolveIssueLinkResult, TrelloAuthStatus, ipc,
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

    /// `backlog.jira.authStatus`: whether a sign-in is saved for the site a link, typed JQL or a saved source names.
    AskJiraAuthStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    } = BOARDS_JIRA_AUTH_STATUS => JiraAuthStatus;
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
    /// `backlog.trello.reopenSignIn`
    ReopenTrelloSignIn {} = BOARDS_TRELLO_REOPEN_SIGN_IN => ();
    /// `backlog.trello.cancelSignIn`
    CancelTrelloSignIn {} = BOARDS_TRELLO_CANCEL_SIGN_IN => ();

    /// `backlog.gitlab.authStatus`: whether a sign-in is saved for the server a link or a saved source names.
    AskGitLabAuthStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    } = BOARDS_GITLAB_AUTH_STATUS => GitLabAuthStatus;

    /// `backlog.bitbucket.authStatus`: whether a sign-in is saved for the server a link or a saved source names.
    AskBitbucketAuthStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    } = BOARDS_BITBUCKET_AUTH_STATUS => BitbucketAuthStatus;
}
