//! Where the agents of a project work, for the search and the list of worktrees.

use kangentic_agent_common::Platform;
use kangentic_git_worktrees::state::worktree_list::AgentPaths;
use kangentic_remote_hosts::files::host_paths;
use kangentic_shared_types::{ProjectRemote, ValueLocation};

/// A project's paths as its agents see them, for a crate that has a trait for them.
pub struct PathsOfAgents(host_paths::AgentPaths);

impl PathsOfAgents {
    pub fn new(path: &str, remote: Option<&ProjectRemote>, platform: Platform) -> Self {
        Self(host_paths::AgentPaths::for_project(path, remote, platform))
    }
}

impl AgentPaths for PathsOfAgents {
    fn location(&self) -> ValueLocation {
        self.0.location()
    }

    fn shell_folder(&self) -> &str {
        &self.0.shell_folder
    }

    fn project_folder(&self) -> &str {
        &self.0.project_folder
    }

    fn is_host_path(&self, candidate: &str) -> bool {
        self.0.is_host_path(candidate)
    }

    fn local_of_agent(&self, agent_path: &str) -> String {
        self.0.from_agent(agent_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_an_agent_names_on_a_host_is_found_on_this_computer() {
        let remote = ProjectRemote {
            host_id: "h".to_owned(),
            path: "/srv/app".to_owned(),
        };
        let here = "/home/dev/app";
        let on_host = PathsOfAgents::new(here, Some(&remote), Platform::Linux);
        let local = PathsOfAgents::new(here, None, Platform::Linux);
        let (inside, outside) = ("/srv/app/src/a.rs", "/srv/apple/a.rs");
        assert!(on_host.is_host_path(inside) && !on_host.is_host_path(outside));
        assert_eq!(on_host.local_of_agent(inside), "/home/dev/app/src/a.rs");
        assert_eq!(on_host.local_of_agent(outside), outside);
        assert!(!local.is_host_path(inside));
        assert_eq!(local.local_of_agent(inside), inside);

        let place = |paths: &PathsOfAgents| {
            let folders = [paths.shell_folder(), paths.project_folder()].map(str::to_owned);
            (paths.location(), folders)
        };
        let folders = |shell: &str, project: &str| [shell.to_owned(), project.to_owned()];
        let there = (ValueLocation::Host, folders(here, "/srv/app"));
        assert_eq!(place(&on_host), there);
        assert_eq!(place(&local), (ValueLocation::Local, folders(here, here)));
    }
}
