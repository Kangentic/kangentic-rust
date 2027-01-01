//! `src/main/remote/host-paths.ts`: a project's paths as its agents see them.
//!
//! The app knows a project on a host by a folder of this computer that stands in for it. What an agent reads
//! has to name the host's own path.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, SshRoot, host_path_to_local, is_under_host_root, is_under_local_root,
    local_path_to_host, mirror_path_to_host, place_of_record,
};
use kangentic_shared_types::{ProjectRemote, ValueLocation};

use crate::error::Result;

/// Where the agents of a project work, and how its paths read there.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentPaths {
    /// `None` for a project on this computer.
    pub host_id: Option<String>,
    /// The folder on this computer that stands in for the project.
    pub shell_folder: String,
    /// The project's folder where its agents work.
    pub project_folder: String,
    pub roots: Vec<SshRoot>,
    platform: Platform,
}

impl AgentPaths {
    #[must_use]
    pub fn for_project(
        project_path: &str,
        remote: Option<&ProjectRemote>,
        platform: Platform,
    ) -> Self {
        let root = |remote: &ProjectRemote| SshRoot {
            local: project_path.to_owned(),
            host: remote.path.clone(),
        };
        Self {
            host_id: remote.map(|remote| remote.host_id.clone()),
            shell_folder: project_path.to_owned(),
            project_folder: remote
                .map_or(project_path, |remote| &remote.path)
                .to_owned(),
            roots: remote.map(root).into_iter().collect(),
            platform,
        }
    }

    #[must_use]
    pub const fn location(&self) -> ValueLocation {
        match self.host_id {
            Some(_) => ValueLocation::Host,
            None => ValueLocation::Local,
        }
    }

    /// A path outside the project stays as it is.
    #[must_use]
    pub fn to_agent(&self, local_path: &str) -> String {
        if local_path.is_empty() || !is_under_local_root(local_path, &self.roots, self.platform) {
            return local_path.to_owned();
        }
        local_path_to_host(local_path, &self.roots, self.platform)
    }

    #[must_use]
    pub fn from_agent(&self, agent_path: &str) -> String {
        if agent_path.is_empty() || !is_under_host_root(agent_path, &self.roots) {
            return agent_path.to_owned();
        }
        host_path_to_local(agent_path, &self.roots, self.platform)
    }

    #[must_use]
    pub fn is_host_path(&self, candidate: &str) -> bool {
        is_under_host_root(candidate, &self.roots)
    }

    /// The host's path of a file in the copy of its home folder, by the `cli_target` of a session's record.
    #[must_use]
    pub fn mirror_to_agent(&self, local_path: &str, cli_target: Option<&str>) -> Option<String> {
        self.host_id.as_ref()?;
        match place_of_record(cli_target)? {
            CliPlace::Ssh(place) => mirror_path_to_host(local_path, &place, self.platform),
            CliPlace::Wsl(_) => None,
        }
    }

    #[must_use]
    pub fn session_file_to_agent(&self, local_path: &str, cli_target: Option<&str>) -> String {
        self.mirror_to_agent(local_path, cli_target)
            .unwrap_or_else(|| self.to_agent(local_path))
    }
}

/// The host of the project at a path of this computer, if it is on one. A failed look says so, because a
/// project on a host that passed for a local one would run in the empty folder that stands in for it.
pub type RemoteProjectLookup = Arc<dyn Fn(&str) -> Result<Option<ProjectRemote>> + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    #[test]
    fn a_path_that_is_no_remote_project_is_on_this_computer() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "agent-paths-by-path") {
            let hosts = crate::files::host_transfer::ProjectHosts::for_tests(None);
            let host_ids: Vec<_> = case
                .argument::<Vec<String>>(0)
                .iter()
                .map(|path| hosts.paths_of(path).unwrap().host_id)
                .collect();
            case.assert_returns(&host_ids);
        }
    }

    #[test]
    fn reads_each_path_as_the_original_does() {
        for (fixture, platform) in [
            ("agent-paths-win32", Platform::Windows),
            ("agent-paths-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let remote: Option<ProjectRemote> = case.argument(1);
                let paths =
                    AgentPaths::for_project(&case.argument::<String>(0), remote.as_ref(), platform);
                let record: Option<String> = case.argument(3);
                let record = record.as_deref();
                let each: Vec<_> = case
                    .argument::<Vec<String>>(2)
                    .iter()
                    .map(|path| {
                        json!([
                            paths.to_agent(path),
                            paths.from_agent(path),
                            paths.is_host_path(path),
                            paths.mirror_to_agent(path, record),
                            paths.session_file_to_agent(path, record)
                        ])
                    })
                    .collect();
                case.assert_returns(&json!({
                    "location": paths.location(), "hostId": paths.host_id, "shellFolder": paths.shell_folder,
                    "projectFolder": paths.project_folder, "roots": paths.roots, "each": each,
                }));
            }
        }
    }
}
