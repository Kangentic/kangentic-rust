//! What these screens ask the core, each under a name that says whom it asks. The messages themselves are the
//! table of every message a window can send, in [`kangentic_window_api::messages`].

pub use kangentic_window_api::messages::backlog::{
    ImportCheckCli, ImportExecute, ImportGetCached, ImportReconcile, ImportSourcesAdd,
    ImportSourcesList, ImportSourcesRemove, ImportSourcesUpdate, RemapPriorities,
};
pub use kangentic_window_api::messages::backlog_asana::{
    AuthStatus as AskAsanaAuthStatus, SetPat as SetAsanaPat,
};
pub use kangentic_window_api::messages::backlog_attachments::{
    GetDataUrl as GetBacklogAttachmentDataUrl, List as ListBacklogAttachments,
    Open as OpenBacklogAttachment, Remove as RemoveBacklogAttachment,
};
pub use kangentic_window_api::messages::backlog_bitbucket::{
    AuthStatus as AskBitbucketAuthStatus, CancelSignIn as CancelBitbucketSignIn,
    ConnectToken as ConnectBitbucketToken, DetectServer as DetectBitbucketServer,
    ReopenSignIn as ReopenBitbucketSignIn, SignIn as SignInToBitbucket,
};
pub use kangentic_window_api::messages::backlog_gitlab::{
    AuthStatus as AskGitLabAuthStatus, CancelSignIn as CancelGitLabSignIn,
    ConnectToken as ConnectGitLabToken, DetectServer as DetectGitLabServer,
    ReopenSignIn as ReopenGitLabSignIn, SignIn as SignInToGitLab,
};
pub use kangentic_window_api::messages::backlog_jira::{
    AuthStatus as AskJiraAuthStatus, CancelSignIn as CancelJiraSignIn, Connect as ConnectJira,
    DetectSite as DetectJiraSite, ReopenSignIn as ReopenJiraSignIn, SignIn as SignInToJira,
};
pub use kangentic_window_api::messages::backlog_linear::{
    AuthStatus as AskLinearAuthStatus, CancelSignIn as CancelLinearSignIn,
    ReopenSignIn as ReopenLinearSignIn,
};
pub use kangentic_window_api::messages::backlog_trello::{
    AuthStatus as AskTrelloAuthStatus, CancelSignIn as CancelTrelloSignIn,
    Connect as ConnectTrello, ListBoards as ListTrelloBoards, OpenApproval as OpenTrelloApproval,
    ReopenSignIn as ReopenTrelloSignIn, SignIn as SignInToTrello,
};
pub use kangentic_window_api::messages::dialog::SelectFolder;
pub use kangentic_window_api::messages::shell::OpenPath;
pub use kangentic_window_api::messages::tasks::{ResolveIssueLink, ResolvePr};
