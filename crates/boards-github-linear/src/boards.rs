//! Every board the app imports from, in the order the original adds them: `boards/index.ts` and the end of
//! `board-registry.ts`.

use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_shared_types::ExternalSource;

use crate::board_registry::{BoardRegistry, FeatureUsed};
use crate::error::BoardError;
use crate::github::{GitHubClient, GitHubIssuesAdapter, GitHubProjectsAdapter};
use crate::import_script::{ImportScriptAdapter, LocalScripts, ScriptHosts};
use crate::linear::{LinearAdapter, LinearClient};
use crate::obsidian::{ObsidianAdapter, VaultFiles};
use crate::outside::{Clock, Http};
use crate::shared::adapter::BoardAdapter;
use crate::shared::source_store::SourceUrlParsers;
use crate::trello::{TrelloAdapter, TrelloClient};
use crate::{github, import_script, linear, obsidian, trello};

/// What the boards in this crate need.
pub struct OwnBoards {
    /// Shared by both GitHub sources, and by pull requests.
    pub github: Arc<GitHubClient>,
    /// The Linear sign-in.
    pub linear: Arc<LinearClient>,
    /// The Trello sign-in.
    pub trello: Arc<TrelloClient>,
    /// The network, for the pictures in a note.
    pub http: Arc<dyn Http>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// The folders of Obsidian.
    pub vaults: Arc<dyn VaultFiles>,
    /// Import scripts on this computer.
    pub scripts: Arc<dyn LocalScripts>,
    /// Import scripts of projects on a host.
    pub script_hosts: Arc<dyn ScriptHosts>,
    /// The computer's own time zone.
    pub zone: TimeZone,
}

/// The boards of `boards-jira-gitlab-azure`.
pub struct OtherBoards {
    /// Azure DevOps.
    pub azure_devops: Arc<dyn BoardAdapter>,
    /// Asana.
    pub asana: Arc<dyn BoardAdapter>,
    /// Jira.
    pub jira: Arc<dyn BoardAdapter>,
    /// GitLab.
    pub gitlab: Arc<dyn BoardAdapter>,
    /// Bitbucket.
    pub bitbucket: Arc<dyn BoardAdapter>,
}

/// `boardRegistry`, with every board.
///
/// # Errors
///
/// When two of them are for the same service.
pub fn board_registry(
    own: OwnBoards,
    other: OtherBoards,
    feature_used: FeatureUsed,
) -> Result<BoardRegistry, BoardError> {
    let (http, clock, vaults) = (own.http, own.clock, own.vaults);
    let notes = ObsidianAdapter::notes(http.clone(), clock.clone(), vaults.clone());
    let checklist = ObsidianAdapter::checklist(http, clock.clone(), vaults);
    let script = ImportScriptAdapter::new(own.scripts, own.script_hosts, clock, own.zone);
    let adapters: [Arc<dyn BoardAdapter>; 12] = [
        Arc::new(GitHubIssuesAdapter::new(own.github.clone())),
        Arc::new(GitHubProjectsAdapter::new(own.github)),
        other.azure_devops,
        other.asana,
        other.jira,
        Arc::new(LinearAdapter::new(own.linear)),
        Arc::new(TrelloAdapter::new(own.trello)),
        Arc::new(notes),
        Arc::new(checklist),
        other.gitlab,
        other.bitbucket,
        Arc::new(script),
    ];
    let mut registry = BoardRegistry::new(feature_used);
    for adapter in adapters {
        registry.register(adapter)?;
    }
    Ok(registry)
}

/// How the links of the boards in this crate are read. The other boards add theirs.
#[must_use]
pub fn own_url_parsers() -> SourceUrlParsers {
    let mut parsers = SourceUrlParsers::default();
    for (source, parser) in [
        (ExternalSource::GithubIssues, github::ISSUES_URL_PARSER),
        (ExternalSource::GithubProjects, github::PROJECTS_URL_PARSER),
        (ExternalSource::Linear, linear::URL_PARSER),
        (ExternalSource::Trello, trello::URL_PARSER),
        (ExternalSource::ObsidianNotes, obsidian::URL_PARSER),
        (ExternalSource::ObsidianChecklist, obsidian::URL_PARSER),
        (ExternalSource::Script, import_script::URL_PARSER),
    ] {
        parsers.register(source, parser);
    }
    parsers
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;

    use super::*;
    use crate::board_registry::tests::NamedAdapter;
    use crate::github::GitHubParts;
    use crate::import_script::tests::FakeScripts;
    use crate::obsidian::SystemVaultFiles;
    use crate::testing::{FakeCommands, FakeHttp, FixedClock, RecordedReports, ServiceRig};

    fn every_board() -> BoardRegistry {
        let outside = ServiceRig::at(0, FakeHttp::default());
        let clock = Arc::new(FixedClock(0));
        let github = GitHubParts {
            commands: Arc::new(FakeCommands::default()),
            http: outside.http.clone(),
            clock: clock.clone(),
            reports: Arc::new(RecordedReports::default()),
        };
        let own = OwnBoards {
            github: Arc::new(GitHubClient::new(github)),
            linear: Arc::new(LinearClient::new(&outside.parts())),
            trello: Arc::new(TrelloClient::new(&outside.parts())),
            http: outside.http.clone(),
            clock,
            vaults: Arc::new(SystemVaultFiles),
            scripts: Arc::new(FakeScripts::default()),
            script_hosts: Arc::new(FakeScripts::default()),
            zone: TimeZone::UTC,
        };
        let other = OtherBoards {
            azure_devops: Arc::new(NamedAdapter::new(ExternalSource::AzureDevops)),
            asana: Arc::new(NamedAdapter::new(ExternalSource::Asana)),
            jira: Arc::new(NamedAdapter::new(ExternalSource::Jira)),
            gitlab: Arc::new(NamedAdapter::new(ExternalSource::Gitlab)),
            bitbucket: Arc::new(NamedAdapter::new(ExternalSource::Bitbucket)),
        };
        board_registry(own, other, Box::new(|_| {})).unwrap()
    }

    #[test]
    fn has_the_boards_of_the_original_in_its_order() {
        let registry = every_board();
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-order") {
            let ids: Vec<_> = registry.list().iter().map(|board| board.id()).collect();
            case.assert_returns(&ids);
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-names") {
            // Refuses a board that is not stable.
            let board = registry.require_stable(case.argument(0)).unwrap();
            case.assert_returns(&[board.display_name(), board.icon(), "stable"]);
        }
    }

    #[test]
    fn reads_the_links_of_each_of_its_boards() {
        let parsers = own_url_parsers();
        let covered = parsers.parse(
            ExternalSource::GithubIssues,
            "https://github.com/owner/repo/issues",
        );
        assert_eq!(covered.unwrap(), "owner/repo");
        for board in every_board().list() {
            let is_unsupported = parsers
                .parse(board.id(), "")
                .is_err_and(|error| error.to_string().starts_with("Unsupported source type"));
            assert_eq!(is_unsupported, board.display_name() == "Sample", "{}", board.id());
        }
    }
}
