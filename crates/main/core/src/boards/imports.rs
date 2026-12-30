//! The boards that issues come from, and the sign-ins to them.
//!
//! `gh` and `az` count as not installed outside the test container. `import_scripts.rs` knows the shell for a project's
//! own script and opens the browser for a sign-in.

use std::sync::Arc;

use kangentic_boards_asana::{AsanaAdapter, AsanaClient, AsanaConnection};
use kangentic_boards_azure_devops::AzureDevOpsAdapter;
use kangentic_boards_bitbucket::{BitbucketAdapter, BitbucketConnection};
use kangentic_boards_gitlab::{GitLabAdapter, GitLabConnection};
use kangentic_boards_import_script::ScriptsHere;
use kangentic_boards_jira::{JiraAccounts, JiraAdapter, JiraConnection};
use kangentic_boards_linear::{LinearClient, LinearConnection};
use kangentic_boards_registry::board_registry::BoardRegistry;
use kangentic_boards_registry::boards::{OtherBoards, OwnBoards, board_registry, own_url_parsers};
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::loopback_sign_in::LoopbackSignIns;
use kangentic_boards_shared::shared::source_store::SourceUrlParsers;
use kangentic_boards_trello::{TrelloClient, TrelloConnection};
use kangentic_ipc_handlers::register_all::messages::BoardConnections;
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::ExternalSource;
use kangentic_startup::files::OwnFiles;

use super::import_scripts::UsersBrowser;
use crate::git::ServiceClients;
use crate::remote::hosts::HostsLater;

/// Every board, how the links to them are read, and the sign-ins.
pub struct Imports {
    pub boards: Arc<BoardRegistry>,
    pub parsers: Arc<SourceUrlParsers>,
    pub connections: BoardConnections,
}

impl Imports {
    /// It shares the clients and the sign-ins of the pull requests. A folder of notes has to be in the test projects.
    pub fn new(
        clients: &ServiceClients,
        guard: &RunGuard,
        hosts: &HostsLater,
        browser: UsersBrowser,
        scripts: ScriptsHere,
    ) -> Result<Self, BoardError> {
        let services = &clients.services;
        let (linear, trello) = (
            Arc::new(LinearClient::new(services)),
            Arc::new(TrelloClient::new(services)),
        );
        let asana = AsanaClient::new(services);
        let jira = JiraAccounts::new(services);
        let (sign_ins, browser) = (LoopbackSignIns::default(), Arc::new(browser));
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
            scripts: Arc::new(scripts),
            script_hosts: Arc::new(hosts.clone()),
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
            (
                ExternalSource::AzureDevops,
                kangentic_boards_azure_devops::URL_PARSER,
            ),
            (ExternalSource::Asana, kangentic_boards_asana::URL_PARSER),
            (ExternalSource::Jira, kangentic_boards_jira::URL_PARSER),
            (ExternalSource::Gitlab, kangentic_boards_gitlab::URL_PARSER),
            (
                ExternalSource::Bitbucket,
                kangentic_boards_bitbucket::URL_PARSER,
            ),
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
