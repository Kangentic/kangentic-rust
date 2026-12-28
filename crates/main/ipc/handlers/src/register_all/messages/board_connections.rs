//! The messages that connect the app to a service whose boards it imports: the `ipc-handlers.ts` of each. The original
//! has them registered by `registerBacklogHandlers`.

use std::fmt;

use kangentic_artifact_viewer::bridge::messages;
use kangentic_boards_asana::AsanaConnection;
use kangentic_boards_bitbucket::BitbucketConnection;
use kangentic_boards_gitlab::GitLabConnection;
use kangentic_boards_jira::JiraConnection;
use kangentic_boards_linear::LinearConnection;
use kangentic_boards_trello::TrelloConnection;

use super::{Answers, Has, later, now};
use crate::app::Failure;

/// The app's connection to each service.
pub struct BoardConnections {
    pub asana: AsanaConnection,
    pub jira: JiraConnection,
    pub linear: LinearConnection,
    pub trello: TrelloConnection,
    pub gitlab: GitLabConnection,
    pub bitbucket: BitbucketConnection,
}

impl fmt::Debug for BoardConnections {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BoardConnections")
            .finish_non_exhaustive()
    }
}

pub fn board_connections(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    asana(to, part);
    jira(to, part);
    linear(to, part);
    trello(to, part);
    gitlab(to, part);
    bitbucket(to, part);
}

fn asana(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    use messages::backlog_asana::*;

    later(to, part, |part, _, _: AuthStatus| async move {
        Ok(part.asana.auth_status().await)
    });
    later(to, part, |part, _, asked: SetPat| async move {
        Ok(part.asana.set_token(&asked.input).await)
    });
    later(to, part, |part, _, _: ClearCredential| async move {
        part.asana.clear_credential().await.map_err(Failure::from)
    });
}

fn jira(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    use messages::backlog_jira::*;

    later(to, part, |part, _, asked: AuthStatus| async move {
        part.jira
            .auth_status(asked.target.as_deref())
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: DetectSite| async move {
        part.jira
            .detect_site(&asked.site_or_url)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: Connect| async move {
        part.jira.connect(&asked.input).await.map_err(Failure::from)
    });
    later(to, part, |part, _, asked: SignIn| async move {
        part.jira.sign_in(&asked.input).await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: ReopenSignIn| async move {
        part.jira.reopen_sign_in().await.map_err(Failure::from)
    });
    now(to, part, |part, _, _: CancelSignIn| {
        part.jira.cancel_sign_in();
        Ok(())
    });
}

fn linear(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    use messages::backlog_linear::*;

    later(to, part, |part, _, _: AuthStatus| async move {
        Ok(part.linear.auth_status().await)
    });
    later(to, part, |part, _, asked: SetApiKey| async move {
        part.linear
            .set_api_key(&asked.input)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, _: SignIn| async move {
        part.linear.sign_in().await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: ReopenSignIn| async move {
        part.linear.reopen_sign_in().await.map_err(Failure::from)
    });
    now(to, part, |part, _, _: CancelSignIn| {
        part.linear.cancel_sign_in();
        Ok(())
    });
    later(to, part, |part, _, _: ListTeams| async move {
        part.linear.list_teams().await.map_err(Failure::from)
    });
}

fn trello(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    use messages::backlog_trello::*;

    later(to, part, |part, _, _: AuthStatus| async move {
        Ok(part.trello.auth_status().await)
    });
    later(to, part, |part, _, asked: Connect| async move {
        part.trello
            .connect(&asked.input)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: OpenApproval| async move {
        part.trello
            .open_approval(&asked.input)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, _: SignIn| async move {
        part.trello.sign_in().await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: ReopenSignIn| async move {
        part.trello.reopen_sign_in().await.map_err(Failure::from)
    });
    now(to, part, |part, _, _: CancelSignIn| {
        part.trello.cancel_sign_in();
        Ok(())
    });
    later(to, part, |part, _, _: ListBoards| async move {
        part.trello.list_boards().await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: ClearCredential| async move {
        part.trello.clear_credential().await.map_err(Failure::from)
    });
}

fn gitlab(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    use messages::backlog_gitlab::*;

    later(to, part, |part, _, asked: AuthStatus| async move {
        part.gitlab
            .auth_status(asked.target.as_deref())
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: DetectServer| async move {
        part.gitlab
            .detect_server(&asked.site_or_url)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: ConnectToken| async move {
        part.gitlab
            .connect_token(&asked.input)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: SignIn| async move {
        part.gitlab
            .sign_in(&asked.site)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, _: ReopenSignIn| async move {
        part.gitlab.reopen_sign_in().await.map_err(Failure::from)
    });
    now(to, part, |part, _, _: CancelSignIn| {
        part.gitlab.cancel_sign_in();
        Ok(())
    });
}

fn bitbucket(to: &mut impl Answers, part: &impl Has<BoardConnections>) {
    use messages::backlog_bitbucket::*;

    later(to, part, |part, _, asked: AuthStatus| async move {
        part.bitbucket
            .auth_status(asked.target.as_deref())
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: DetectServer| async move {
        part.bitbucket
            .detect_server(&asked.site_or_url)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, asked: ConnectToken| async move {
        part.bitbucket
            .connect_token(&asked.input)
            .await
            .map_err(Failure::from)
    });
    later(to, part, |part, _, _: SignIn| async move {
        part.bitbucket.sign_in().await.map_err(Failure::from)
    });
    later(to, part, |part, _, _: ReopenSignIn| async move {
        part.bitbucket.reopen_sign_in().await.map_err(Failure::from)
    });
    now(to, part, |part, _, _: CancelSignIn| {
        part.bitbucket.cancel_sign_in();
        Ok(())
    });
}
