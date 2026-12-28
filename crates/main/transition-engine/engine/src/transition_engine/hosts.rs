//! The hosts of a start, on the app's own side of them.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::agent::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget, CliTargets};
use kangentic_agent_launch::launch::RemoteFileDeclaration;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::error::{ErrorKind, HostError};
use kangentic_remote_hosts::host_attachments::with_attachments_on_host;
use kangentic_remote_hosts::host_file_sync::{HostFileSync, HostFileSyncs};
use kangentic_remote_hosts::host_script::{HostScriptRunner, host_script_runner};
use kangentic_remote_hosts::host_transfer::ProjectHosts;
use kangentic_remote_hosts::remote_launch::{
    self, LocalCli, RemoteLaunch, RemoteLaunchResolver, SpawnCliInput, resolve_spawn_cli,
    target_of_cli,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_content::error_reporting::user_configuration_error::UserConfigurationError;
use tokio_util::sync::CancellationToken;

use super::outside::{LaunchAgent, PulledFiles, StartCli, StartHosts};

/// The app's [`StartHosts`].
pub struct ProjectStartHosts {
    /// `None` until the hosts are set up.
    pub resolver: Option<RemoteLaunchResolver>,
    pub hosts: ProjectHosts,
    pub files: HostFileSyncs,
    pub disk: Arc<dyn Disk>,
    pub cli_targets: Arc<CliTargets>,
}

fn facts(error: &RemoteError, syscall: Option<String>, is_user_configuration: bool) -> Facts {
    Facts {
        error: CaughtError {
            name: Some(error.name.clone()),
            message: error.message.clone(),
            code: error.code.clone().map(ErrorCode::Text),
            errno: error.errno,
            syscall,
            ..CaughtError::default()
        },
        is_user_configuration,
        ..Facts::default()
    }
}

/// A failure of a host, as the start that met it fails.
fn caught(error: HostError) -> Caught {
    let cause = error.error.cause.as_deref().map(|cause| {
        let is_refusal =
            [RefusalError::NAME, UserConfigurationError::NAME].contains(&cause.name.as_str());
        Caught::new(facts(cause, None, is_refusal), None)
    });
    let is_refusal = error.kind != ErrorKind::Plain;
    Caught::new(facts(&error.error, error.syscall, is_refusal), cause)
}

/// What the agent found on this computer. The agent itself stays on the main thread.
struct Detected<'a> {
    info: AgentInfo,
    targets: &'a CliTargets,
    supports_wsl: bool,
}

impl LocalCli for Detected<'_> {
    fn detect(&self, _: Option<&str>) -> Later<Result<AgentInfo, HostError>> {
        let info = self.info.clone();
        Box::pin(async { Ok(info) })
    }

    fn target_of<'a>(
        &'a self,
        cli_path: &'a str,
    ) -> BoxFuture<'a, Result<Option<CliTarget>, HostError>> {
        target_of_cli(self.targets, cli_path, self.supports_wsl)
    }
}

struct Pulled {
    sync: HostFileSync,
    files: HostFileSyncs,
}

impl PulledFiles for Pulled {
    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>> {
        Box::pin(async move {
            // The start lets go of what it holds when this fails.
            let pushed = self
                .files
                .push_for_spawn(Some(&self.sync), session_id, || ());
            pushed.await.map_err(caught)
        })
    }

    fn abandon(&self) {
        self.sync.abandon();
    }
}

impl ProjectStartHosts {
    async fn remote_launch(
        &self,
        project_path: Option<&str>,
        cwd: &str,
        agent: &dyn LaunchAgent,
    ) -> Result<Option<RemoteLaunch>, Caught> {
        match &self.resolver {
            Some(resolver) => {
                let launch = resolver.resolve(project_path, cwd, asked_of(agent));
                launch.await.map_err(caught)
            }
            None => Ok(None),
        }
    }
}

fn asked_of(agent: &dyn LaunchAgent) -> remote_launch::LaunchAgent<'_> {
    remote_launch::LaunchAgent {
        display_name: agent.display_name(),
        remote_cli_name: agent.remote_cli_name(),
    }
}

impl StartHosts for ProjectStartHosts {
    fn find_cli<'a>(
        &'a self,
        project_path: Option<&'a str>,
        cwd: &'a str,
        agent: &'a dyn LaunchAgent,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Caught>> {
        Box::pin(async move {
            if let Some(launch) = self.remote_launch(project_path, cwd, agent).await? {
                return Ok(Some(StartCli {
                    cli_path: launch.target.linux_cli_path().to_owned(),
                    cli_target: Some(launch.target),
                    remote: Some(launch.remote),
                    version: None,
                }));
            }
            let local = Detected {
                info: agent.detect(cli_path_override).await?,
                targets: &self.cli_targets,
                supports_wsl: agent.supports_wsl_cli(),
            };
            let input = SpawnCliInput {
                project_path,
                cwd,
                agent: asked_of(agent),
                cli_path_override,
                require_remote: false,
            };
            let found = resolve_spawn_cli(None, &local, input)
                .await
                .map_err(caught)?;
            Ok(found.map(|cli| StartCli {
                cli_path: cli.cli_path,
                cli_target: cli.cli_target,
                remote: None,
                version: cli.version,
            }))
        })
    }

    fn runs_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        cwd: &'a str,
        agent: &'a dyn LaunchAgent,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        Box::pin(async move {
            let launch = self.remote_launch(project_path, cwd, agent).await?;
            Ok(launch.is_some())
        })
    }

    fn attachments_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        local_paths: &'a [String],
        attachments_text: Option<String>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        Box::pin(async move {
            let called_off = || {
                signal
                    .is_cancelled()
                    .then(|| HostError::named("AbortError", "This operation was aborted"))
            };
            let text = with_attachments_on_host(
                &self.hosts,
                &self.disk,
                project_path,
                local_paths,
                attachments_text,
                Some(&called_off),
            );
            text.await.map_err(caught)
        })
    }

    fn pull_files<'a>(
        &'a self,
        files: Option<&'a RemoteFileDeclaration>,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> LocalBoxFuture<'a, Result<Option<Rc<dyn PulledFiles>>, Caught>> {
        Box::pin(async move {
            let sync = self
                .files
                .pull_for(files, cwd, place)
                .await
                .map_err(caught)?;
            Ok(sync.map(|sync| {
                let files = self.files.clone();
                Rc::new(Pulled { sync, files }) as Rc<dyn PulledFiles>
            }))
        })
    }

    fn script_runner(
        &self,
        project_path: Option<&str>,
        local_folder: &str,
    ) -> Result<Option<HostScriptRunner>, Caught> {
        host_script_runner(&self.hosts, project_path, local_folder).map_err(caught)
    }
}
