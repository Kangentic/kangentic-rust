//! `src/main/remote/remote-launch.ts`: whether a start goes to a host, and what it needs to know there.
//!
//! The original keeps the one resolver in a module variable. Here who starts something has it.

use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, CliTargets, SshCliPlace, SshRoot, cli_path_for_target,
    is_under_local_root, local_path_to_host,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::HostInfo;
use kangentic_shared_types::{ProjectRemote, SpawnRemote};

use crate::error::{HostError, Result};
use crate::files::host_files::{FilesOfPlace, HostFiles};
use crate::sessions::host_agent_probe::{HostAgentProbe, HostAgentStatus};

#[cfg(test)]
mod tests;

pub const REMOTE_AGENT_UNSUPPORTED_ERROR_NAME: &str = "RemoteAgentUnsupportedError";
pub const REMOTE_AGENT_MISSING_ERROR_NAME: &str = "RemoteAgentMissingError";
pub const REMOTE_FOLDER_OUTSIDE_PROJECT_ERROR_NAME: &str = "RemoteFolderOutsideProjectError";
pub const REMOTE_HOST_REMOVED_ERROR_NAME: &str = "RemoteHostRemovedError";
pub const REMOTE_PROGRAM_UPDATING_ERROR_NAME: &str = "RemoteProgramUpdatingError";

fn agent_unsupported(display_name: &str) -> HostError {
    HostError::refusal_named(
        REMOTE_AGENT_UNSUPPORTED_ERROR_NAME,
        format!(
            "{display_name} cannot run on a remote host yet. Choose another agent for this project, or run this task on this computer."
        ),
    )
}

fn agent_missing(display_name: &str, cli_name: &str, host_name: &str) -> HostError {
    HostError::user_configuration_named(
        REMOTE_AGENT_MISSING_ERROR_NAME,
        format!(
            "{display_name} ({cli_name}) was not found on {host_name}. Install it there, or choose another agent for this project."
        ),
    )
}

fn folder_outside_project(folder: &str, project_folder: &str) -> HostError {
    HostError::named(
        REMOTE_FOLDER_OUTSIDE_PROJECT_ERROR_NAME,
        format!(
            "{folder} is not inside the remote project's folder ({project_folder}), so the host cannot open it."
        ),
    )
}

fn host_removed(host_name: &str) -> HostError {
    HostError::user_configuration_named(
        REMOTE_HOST_REMOVED_ERROR_NAME,
        format!(
            "{host_name} was removed from Kangentic, so nothing can start in this project. Add the host again to bring it back."
        ),
    )
}

fn program_updating(host_name: &str) -> HostError {
    HostError::user_configuration_named(
        REMOTE_PROGRAM_UPDATING_ERROR_NAME,
        format!(
            "Kangentic is updating its program on {host_name}. Start it again in a few seconds."
        ),
    )
}

/// The parts of an `AgentAdapter` a start on a host asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchAgent<'a> {
    pub display_name: &'a str,
    /// The name of its CLI on a host. `None` for an agent that does not run on one.
    pub remote_cli_name: Option<&'a str>,
}

/// What a resolver asks about projects and hosts.
pub trait LaunchHosts: Send + Sync {
    /// Like the two about a host below, it fails when the look fails, and the start then fails with it.
    fn remote_of_project_path(&self, project_path: &str) -> Result<Option<ProjectRemote>>;
    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo>>;
    fn files(&self, host_id: &str) -> Arc<dyn HostFiles>;
    /// This computer's folder that stands in for the host's home.
    fn home_mirror(&self, host_id: &str) -> String;
    fn probe_agent(&self, host_id: &str, cli_name: &str) -> Later<HostAgentProbe>;
    fn host_name(&self, host_id: &str) -> Result<Option<String>>;
    fn is_host_removed(&self, host_id: &str) -> Result<bool>;
    fn is_host_updating(&self, host_id: &str) -> bool;
}

/// A start that goes to a host.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteLaunch {
    /// Its CLI is the agent's name there, which the host's shell finds.
    pub target: CliTarget,
    pub remote: SpawnRemote,
}

/// `RemoteLaunchResolver`
#[derive(Clone)]
pub struct RemoteLaunchResolver {
    pub hosts: Arc<dyn LaunchHosts>,
    pub platform: Platform,
}

impl RemoteLaunchResolver {
    /// The project's path and where it is, or `None` for one of this computer. Fails while the host takes no
    /// starts.
    fn remote_for<'a>(
        &self,
        project_path: Option<&'a str>,
    ) -> Result<Option<(&'a str, ProjectRemote)>> {
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let Some(remote) = self.hosts.remote_of_project_path(project_path)? else {
            return Ok(None);
        };
        let name = self.hosts.host_name(&remote.host_id)?;
        if self.hosts.is_host_removed(&remote.host_id)? {
            return Err(host_removed(name.as_deref().unwrap_or("The host")));
        }
        if self.hosts.is_host_updating(&remote.host_id) {
            return Err(program_updating(name.as_deref().unwrap_or("the host")));
        }
        Ok(Some((project_path, remote)))
    }

    /// `resolveShell({ projectPath, cwd })`: where a plain shell starts, or `None` for this computer.
    pub async fn resolve_shell(
        &self,
        project_path: Option<&str>,
        cwd: &str,
    ) -> Result<Option<SpawnRemote>> {
        let Some((project_path, remote)) = self.remote_for(project_path)? else {
            return Ok(None);
        };
        let roots = [SshRoot {
            local: project_path.to_owned(),
            host: remote.path.clone(),
        }];
        let resolved = self.platform.resolve(&[cwd]);
        if !is_under_local_root(&resolved, &roots, self.platform) {
            return Err(folder_outside_project(cwd, &remote.path));
        }
        let info = self.hosts.host_info(&remote.host_id).await?;
        Ok(Some(SpawnRemote {
            cwd: local_path_to_host(&resolved, &roots, self.platform),
            shell_name: info.shell_name,
            host_id: remote.host_id,
        }))
    }

    /// `resolve({ projectPath, cwd, adapter })`: where an agent starts, or `None` for this computer.
    pub async fn resolve(
        &self,
        project_path: Option<&str>,
        cwd: &str,
        agent: LaunchAgent<'_>,
    ) -> Result<Option<RemoteLaunch>> {
        let Some((project_path, remote)) = self.remote_for(project_path)? else {
            return Ok(None);
        };
        let Some(cli_name) = agent.remote_cli_name.filter(|name| !name.is_empty()) else {
            return Err(agent_unsupported(agent.display_name));
        };
        let probe = self.hosts.probe_agent(&remote.host_id, cli_name).await;
        if probe.status == HostAgentStatus::Missing {
            let host_name = self.hosts.host_name(&remote.host_id)?;
            let host_name = host_name.as_deref().unwrap_or("the host");
            return Err(agent_missing(agent.display_name, cli_name, host_name));
        }
        let info = self.hosts.host_info(&remote.host_id).await?;
        let place = SshCliPlace {
            host_id: remote.host_id.clone(),
            home: info.home,
            shell_name: info.shell_name.clone(),
            local_home: self.hosts.home_mirror(&remote.host_id),
            roots: vec![SshRoot {
                local: project_path.to_owned(),
                host: remote.path.clone(),
            }],
            linux_cli_path: Some(cli_name.to_owned()),
            files: Some(FilesOfPlace::of(self.hosts.files(&remote.host_id))),
        };
        let resolved = self.platform.resolve(&[cwd]);
        if !is_under_local_root(&resolved, &place.roots, self.platform) {
            return Err(folder_outside_project(cwd, &remote.path));
        }
        let target = CliTarget::new(CliPlace::Ssh(place), cli_name);
        Ok(Some(RemoteLaunch {
            remote: SpawnRemote {
                cwd: cli_path_for_target(&resolved, Some(target.place()), self.platform),
                shell_name: info.shell_name,
                host_id: remote.host_id,
            },
            target,
        }))
    }
}

/// `SpawnCli`: the CLI a start runs, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnCli {
    pub cli_path: String,
    pub cli_target: Option<CliTarget>,
    pub remote_launch: Option<RemoteLaunch>,
    /// `None` for a CLI on a host.
    pub version: Option<String>,
}

/// Finds an agent's CLI on this computer.
pub trait LocalCli: Send + Sync {
    /// `adapter.detect(cliPathOverride)`
    fn detect(&self, cli_path_override: Option<&str>) -> Later<Result<AgentInfo>>;
    /// `resolveCliTarget(cliPath, adapter.supportsWslCli)`
    fn target_of<'a>(&'a self, cli_path: &'a str) -> BoxFuture<'a, Result<Option<CliTarget>>>;
}

/// `resolveCliTarget`, for a [`LocalCli`].
#[must_use]
pub fn target_of_cli<'a>(
    targets: &'a CliTargets,
    cli_path: &'a str,
    adapter_supports_wsl: bool,
) -> BoxFuture<'a, Result<Option<CliTarget>>> {
    let resolved = targets.resolve_cli_target(Some(cli_path), adapter_supports_wsl);
    resolved
        .map(|target| target.map_err(|error| HostError::new(error.to_string())))
        .boxed()
}

/// What [`resolve_spawn_cli`] starts from.
#[derive(Debug, Clone, Copy)]
pub struct SpawnCliInput<'a> {
    pub project_path: Option<&'a str>,
    pub cwd: &'a str,
    pub agent: LaunchAgent<'a>,
    pub cli_path_override: Option<&'a str>,
    /// Never on this computer.
    pub require_remote: bool,
}

/// `resolveSpawnCli(input)`: the host's CLI for a project on a host, and this computer's for any other.
/// `None` when it is not here. `resolver` is `None` until the hosts are set up.
pub async fn resolve_spawn_cli(
    resolver: Option<&RemoteLaunchResolver>,
    local: &dyn LocalCli,
    input: SpawnCliInput<'_>,
) -> Result<Option<SpawnCli>> {
    let remote_launch = match resolver {
        Some(resolver) => {
            resolver
                .resolve(input.project_path, input.cwd, input.agent)
                .await?
        }
        None => None,
    };
    if let Some(launch) = remote_launch {
        return Ok(Some(SpawnCli {
            cli_path: launch.target.linux_cli_path().to_owned(),
            cli_target: Some(launch.target.clone()),
            remote_launch: Some(launch),
            version: None,
        }));
    }
    if input.require_remote {
        return Err(HostError::refusal(
            "The project host is not available. Reconnect it and try again.",
        ));
    }
    let detection = local.detect(input.cli_path_override).await?;
    let path = detection
        .path
        .filter(|path| detection.found && !path.is_empty());
    let Some(cli_path) = path else {
        return Ok(None);
    };
    let cli_target = local.target_of(&cli_path).await?;
    Ok(Some(SpawnCli {
        cli_path,
        cli_target,
        remote_launch: None,
        version: detection.version,
    }))
}
