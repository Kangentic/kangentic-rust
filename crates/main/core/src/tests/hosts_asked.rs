//! A project on a host, in a core that reaches none. Nothing may take it for a project of this computer.

use std::fmt::Display;

use kangentic_agent_mcp_http::request::register_project::RegistrationHosts as _;
use kangentic_boards_import_script::{HostFolder, ScriptHosts as _};
use kangentic_config::config::{HostTeamFile, HostTeamFiles as _, HostTeamRead, HostTeamWrite};
use kangentic_git_worktrees::git::remote_worktree::WorktreeOwner;
use kangentic_git_worktrees::worktree_manager::{CreationOptions, WorktreeGitConfig};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::TerminalHosts as _;
use kangentic_ipc_task_lifecycle::projects::project_create::RemoteProjects as _;
use kangentic_remote_hosts::sessions::remote_launch::LaunchAgent;
use kangentic_remote_hosts::ssh::ssh_host_admin::HostRows as _;
use kangentic_shared_types::ProjectCreateInput;

use super::*;
use crate::remote::hosts::HostsLater;
use crate::remote::hosts::rows::HostTable;
use crate::shared::AppProjects;

/// The open project is on the host `h` from here on.
async fn puts_on_host(desktop: &Desktop) -> HostsLater {
    let puts = desktop.desk.ask(|desk: &Desk| {
        let global = desk.databases.global()?;
        let sql = "INSERT INTO ssh_hosts (id, name, destination, created_at)
                   VALUES ('h', 'Box', 'dev@box', 't');
                   UPDATE projects SET remote_host_id = 'h', remote_path = '/srv/work';";
        global.execute_batch(sql).unwrap();
        Ok(desk.hosts.clone())
    });
    puts.await.unwrap()
}

fn is_refused<T, E: Display>(answer: std::result::Result<T, E>) {
    let error = answer.err().map(|error| error.to_string());
    let expected = "this project's host is not available";
    assert_eq!(error.as_deref(), Some(expected));
}

// runs-here: no host is asked, and the only process is git, in a temp folder
#[tokio::test]
async fn a_worktree_on_a_host_is_never_looked_for_on_this_computer() {
    let desktop = start();
    let task = desktop.create("On a host", "To Do").await;
    let project = desktop.project_path().await;
    let here = desktop.desk.ask(|desk: &Desk| Ok(desk.hosts.clone()));
    let here = here.await.unwrap();
    assert!(here.worktrees()(&project).is_none());
    assert_eq!(here.shell_remote(&project, &project).await, Ok(None));

    let hosts = puts_on_host(&desktop).await;
    let there = hosts.worktrees()(&project).unwrap();
    let owner = WorktreeOwner {
        id: task.id.clone(),
        branch: None,
    };
    let config = WorktreeGitConfig {
        worktrees_enabled: true,
        default_base_branch: "main".to_owned(),
    };
    let options = CreationOptions::default();
    is_refused(there.ensure_worktree(&task, &config, options).await);
    is_refused(there.worktree_ownership(&project, &owner).await);
    is_refused(there.pending_changes(&project, Some(&owner)).await);
    is_refused(there.remove_worktree(&project, &owner).await);
    assert!(Path::new(&project).is_dir());
}

// runs-here: no host is asked, and the only process is git, in a temp folder
#[tokio::test]
async fn nothing_of_a_project_on_a_host_starts_on_this_computer() {
    let desktop = start();
    let project = desktop.project_path().await;
    let hosts = puts_on_host(&desktop).await;

    is_refused(hosts.shell_remote(&project, &project).await);
    let agent = LaunchAgent {
        display_name: "An agent",
        remote_cli_name: Some("agent"),
    };
    is_refused(hosts.resolve_launch(&project, &project, agent).await);
    assert!(!hosts.is_connected("h"));
    is_refused(hosts.sessions("h").await);

    // A script that imports a board runs where the project is.
    let folder = HostFolder {
        host_id: "h".to_owned(),
        folder: "/srv/work".to_owned(),
    };
    assert_eq!(hosts.host_of(&project), Some(folder));
    assert!(hosts.access("h").is_none());
    assert!(kangentic_boards_import_script::ScriptHosts::access(&hosts, "h").is_none());

    // An agent that adds a project on the host hears why it cannot.
    is_refused(hosts.list());
    is_refused(hosts.by_id("h"));
    is_refused(hosts.probe("h", "/srv/other").await);
    is_refused(hosts.read_file("h", "/srv/other/kangentic.json", 10).await);
    let input =
        json!({ "name": "Other", "path": "", "remote": { "hostId": "h", "path": "/srv/other" } });
    let input: ProjectCreateInput = serde_json::from_value(input).unwrap();
    is_refused(hosts.prepare(&input).await);
}

/// Nobody can tell where a project is then, so nothing of it may run here.
// runs-here: no host is asked, and the only process is git, in a temp folder
#[tokio::test]
async fn projects_that_cannot_be_read_are_not_taken_for_those_of_this_computer() {
    let desktop = start();
    let project = desktop.project_path().await;
    let lost = |desk: &Desk| {
        let sql = "ALTER TABLE projects RENAME TO elsewhere";
        desk.databases.global()?.execute_batch(sql).unwrap();
        Ok(desk.hosts.clone())
    };
    let hosts = desktop.desk.ask(lost).await.unwrap();
    let nowhere = hosts.host_of(&project).unwrap().host_id;
    assert!(kangentic_boards_import_script::ScriptHosts::access(&hosts, &nowhere).is_none());
    let there = hosts.worktrees()(&project).unwrap();
    assert!(there.pending_changes(&project, None).await.is_err());
}

/// To take a file that nobody could read for one that is not there would write an empty board over the team's.
// runs-here: no host is asked, and the only process is git, in a temp folder
#[tokio::test]
async fn the_teams_file_on_a_host_that_nobody_reaches_is_not_missing() {
    let desktop = start();
    let project = desktop.project_path().await;
    let hosts = puts_on_host(&desktop).await;
    let place = hosts.place_of(Path::new(&project)).unwrap().unwrap();
    let expected = HostTeamFile {
        host_id: "h".to_owned(),
        file: "/srv/work/kangentic.json".to_owned(),
    };
    assert_eq!(place, expected);
    assert_eq!(hosts.read(&place).await, HostTeamRead::Unreachable(None));
    let written = hosts.write(&place, "{}".to_owned(), None).await;
    assert_eq!(written, HostTeamWrite::Failed(None));
}

// runs-here: no host is asked, and the only process is git, in a temp folder
#[tokio::test]
async fn a_host_keeps_what_the_user_changed_until_it_is_deleted() {
    let desktop = start();
    let table = |desk: &Desk| Ok(HostTable(AppProjects::new(desk)));
    let table = desktop.desk.ask(table).await.unwrap();
    let host = table.create("Box", "dev@box").unwrap();
    assert_eq!((&*host.name, &*host.destination), ("Box", "dev@box"));
    table.rename(&host.id, "Server").unwrap();
    table.set_destination(&host.id, "dev@server").unwrap();
    table.set_key(&host.id, Some("/keys/server"), true).unwrap();
    let kept = table.get_by_id(&host.id).unwrap().unwrap();
    assert_eq!(
        (kept.name.as_str(), kept.destination.as_str()),
        ("Server", "dev@server")
    );
    assert_eq!(kept.key_path.as_deref(), Some("/keys/server"));
    assert!(kept.key_created);
    assert_eq!(table.list().unwrap(), [kept]);

    // A removed one can come back with its projects.
    table.mark_removed(&host.id).unwrap();
    assert_eq!(table.list().unwrap(), []);
    let removed = table.list_removed().unwrap();
    assert_eq!(removed.len(), 1);
    let back = table.restore(&host.id, "Again").unwrap().unwrap();
    assert_eq!((back.id, back.name), (host.id.clone(), "Again".to_owned()));
    assert_eq!(table.list_removed().unwrap(), []);
    table.delete(&host.id).unwrap();
    assert_eq!(table.get_by_id(&host.id).unwrap(), None);
}

/// The projects of a host that is taken for one that is not there would have nowhere to run.
// runs-here: no host is asked, and the only process is git, in a temp folder
#[tokio::test]
async fn a_table_of_hosts_that_cannot_be_read_is_an_error_and_not_empty() {
    let desktop = start();
    let lost = |desk: &Desk| {
        let sql = "ALTER TABLE ssh_hosts RENAME TO elsewhere";
        desk.databases.global()?.execute_batch(sql).unwrap();
        Ok(HostTable(AppProjects::new(desk)))
    };
    let table = desktop.desk.ask(lost).await.unwrap();
    let errors = [table.list().unwrap_err(), table.get_by_id("h").unwrap_err()];
    for error in errors {
        let error = error.to_string();
        assert!(error.contains("no such table: ssh_hosts"), "{error}");
    }
}
