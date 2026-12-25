//! The boards that issues come from, and the sign-ins to them.
//!
//! No program is started for them. `gh` and `az` count as not installed, an import script does not run, and no page is
//! opened in the user's browser.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_app_messages::register_all::messages::BoardConnections;
use kangentic_boards_github_linear::board_registry::BoardRegistry;
use kangentic_boards_github_linear::boards::{OtherBoards, OwnBoards, board_registry, own_url_parsers};
use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::import_script::{
    HostCommands, HostFolder, LocalScripts, ScriptEvent, ScriptHosts, ScriptInvocation, ScriptProcess,
};
use kangentic_boards_github_linear::linear::{LinearClient, LinearConnection};
use kangentic_boards_github_linear::outside::Browser;
use kangentic_boards_github_linear::shared::loopback_sign_in::LoopbackSignIns;
use kangentic_boards_github_linear::shared::source_store::SourceUrlParsers;
use kangentic_boards_github_linear::trello::{TrelloClient, TrelloConnection};
use kangentic_boards_jira_gitlab_azure::asana::{AsanaAdapter, AsanaClient, AsanaConnection};
use kangentic_boards_jira_gitlab_azure::azure_devops::AzureDevOpsAdapter;
use kangentic_boards_jira_gitlab_azure::bitbucket::{BitbucketAdapter, BitbucketConnection};
use kangentic_boards_jira_gitlab_azure::gitlab::{GitLabAdapter, GitLabConnection};
use kangentic_boards_jira_gitlab_azure::jira::{JiraAccounts, JiraAdapter, JiraConnection};
use kangentic_boards_jira_gitlab_azure::{asana, azure_devops, bitbucket, gitlab, jira};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::ExternalSource;

use super::git::ServiceClients;
use super::own_files::OwnFiles;

/// Every board, how the links to them are read, and the sign-ins.
pub struct Imports {
    pub boards: Arc<BoardRegistry>,
    pub parsers: Arc<SourceUrlParsers>,
    pub connections: BoardConnections,
}

impl Imports {
    /// It shares the clients and the sign-ins of the pull requests. A folder of notes has to be in the test projects.
    pub fn new(clients: &ServiceClients, guard: &RunGuard) -> Result<Self, BoardError> {
        let services = &clients.services;
        let (linear, trello) = (
            Arc::new(LinearClient::new(services)),
            Arc::new(TrelloClient::new(services)),
        );
        let asana = AsanaClient::new(services);
        let jira = JiraAccounts::new(services);
        let (sign_ins, browser) = (LoopbackSignIns::default(), Arc::new(NoPrograms));
        let connections = BoardConnections {
            asana: AsanaConnection::new(&asana),
            jira: JiraConnection::new(jira.clone(), sign_ins.clone(), browser.clone()),
            linear: LinearConnection::new(Arc::clone(&linear), sign_ins.clone(), browser.clone()),
            trello: TrelloConnection::new(Arc::clone(&trello), sign_ins.clone(), browser.clone()),
            gitlab: GitLabConnection::new(
                clients.gitlab.clone(),
                sign_ins.clone(),
                browser.clone(),
                clients.reports.clone(),
            ),
            bitbucket: BitbucketConnection::new(clients.bitbucket.clone(), sign_ins, browser),
        };
        let own = OwnBoards {
            github: Arc::clone(&clients.github),
            linear,
            trello,
            http: services.http.clone(),
            clock: services.clock.clone(),
            vaults: Arc::new(OwnFiles(guard.clone())),
            scripts: Arc::new(NoPrograms),
            script_hosts: Arc::new(NoPrograms),
        };
        let other = OtherBoards {
            azure_devops: Arc::new(AzureDevOpsAdapter::new(Arc::clone(&clients.azure_devops))),
            asana: Arc::new(AsanaAdapter::new(asana)),
            jira: Arc::new(JiraAdapter::new(jira)),
            gitlab: Arc::new(GitLabAdapter::new(clients.gitlab.clone())),
            bitbucket: Arc::new(BitbucketAdapter::new(clients.bitbucket.clone())),
        };
        // The port counts no use of anything.
        let boards = board_registry(own, other, Box::new(|_| {}))?;
        let mut parsers = own_url_parsers();
        for (source, parser) in [
            (ExternalSource::AzureDevops, azure_devops::URL_PARSER),
            (ExternalSource::Asana, asana::URL_PARSER),
            (ExternalSource::Jira, jira::URL_PARSER),
            (ExternalSource::Gitlab, gitlab::URL_PARSER),
            (ExternalSource::Bitbucket, bitbucket::URL_PARSER),
        ] {
            parsers.register(source, parser);
        }
        Ok(Self {
            boards: Arc::new(boards),
            parsers: Arc::new(parsers),
            connections,
        })
    }
}

/// See the module.
struct NoPrograms;

const NO_SCRIPTS: &str = "The core runs no import scripts yet";

#[async_trait]
impl Browser for NoPrograms {
    async fn open(&self, _url: &str) -> Result<(), BoardError> {
        Err(BoardError::refusal("The core opens no browser yet"))
    }
}

#[async_trait]
impl LocalScripts for NoPrograms {
    async fn shell(&self) -> Result<String, BoardError> {
        Err(BoardError::refusal(NO_SCRIPTS))
    }

    fn invocation(&self, shell: &str, script: &str) -> ScriptInvocation {
        ScriptInvocation {
            program: shell.to_owned(),
            arguments: vec![script.to_owned()],
            windows_verbatim_arguments: false,
        }
    }

    fn start(&self, _invocation: ScriptInvocation, _folder: &str) -> Box<dyn ScriptProcess> {
        Box::new(NotStarted)
    }
}

struct NotStarted;

#[async_trait]
impl ScriptProcess for NotStarted {
    async fn next(&mut self) -> ScriptEvent {
        ScriptEvent::Failed(NO_SCRIPTS.to_owned())
    }

    fn stop_tree(&mut self) {}
}

impl ScriptHosts for NoPrograms {
    fn host_of(&self, _project_path: &str) -> Option<HostFolder> {
        None
    }

    fn access(&self, _host_id: &str) -> Option<Arc<dyn HostCommands>> {
        None
    }
}
