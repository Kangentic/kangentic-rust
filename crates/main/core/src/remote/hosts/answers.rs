//! The hosts, as the other parts of the core ask for them. Each of these only passes a question on.

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::request::register_project::RegistrationHosts;
use kangentic_boards_import_script::{self as scripts, HostCommands, HostFolder, ScriptHosts};
use kangentic_boards_shared::error::BoardError;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::TerminalHosts;
use kangentic_ipc_task_lifecycle::projects::project_create::RemoteProjects;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::sessions::remote_launch::{LaunchAgent, RemoteLaunch};
use kangentic_remote_link::protocol::messages::{
    HelperSessionRecord, HostCommandRequest, ReadFileResult,
};
use kangentic_shared_types::{
    Number, ProjectCreateInput, SpawnRemote, SshHost, SshHostConnectionState, SshRemoteFolderProbe,
};

use super::{HostsLater, no_hosting};

impl HostsLater {
    /// `remoteHosting.status.get(hostId)?.state`
    pub fn link_state(&self, host_id: &str) -> Option<SshHostConnectionState> {
        Some(self.get()?.status.get(host_id)?.state)
    }

    /// `resolveShellRemote`: where a plain shell of a project starts, or `None` for this computer.
    pub async fn shell_remote(
        &self,
        project_path: &str,
        cwd: &str,
    ) -> Result<Option<SpawnRemote>, HostError> {
        match self.get() {
            Some(hosting) => {
                hosting
                    .launches
                    .resolve_shell(Some(project_path), cwd)
                    .await
            }
            None if self.remote_of(project_path)?.is_some() => Err(no_hosting()),
            None => Ok(None),
        }
    }
}

impl TerminalHosts for HostsLater {
    fn is_connected(&self, host_id: &str) -> bool {
        self.link_state(host_id) == Some(SshHostConnectionState::Connected)
    }

    fn sessions(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, HostError>> {
        match self.get() {
            Some(hosting) => TerminalHosts::sessions(&*hosting, host_id),
            None => Box::pin(async { Err(no_hosting()) }),
        }
    }

    fn resolve_launch<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: LaunchAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<RemoteLaunch>, HostError>> {
        Box::pin(async move {
            match self.get() {
                Some(hosting) => {
                    hosting
                        .launches
                        .resolve(Some(project_path), cwd, agent)
                        .await
                }
                None => Err(no_hosting()),
            }
        })
    }
}

impl RemoteProjects for HostsLater {
    fn prepare<'a>(
        &'a self,
        requested: &'a ProjectCreateInput,
    ) -> LocalBoxFuture<'a, Result<ProjectCreateInput, Failure>> {
        Box::pin(async move {
            let admin = self.admin().ok_or_else(no_hosting)?;
            Ok(admin.prepare_remote_project(requested.clone()).await?)
        })
    }

    fn remove_shell_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(admin) = self.admin() {
                admin.remove_shell_folder(folder).await;
            }
        })
    }
}

fn tool_error(error: &HostError) -> ToolError {
    ToolError(caught(error))
}

impl RegistrationHosts for HostsLater {
    fn list(&self) -> Result<Vec<SshHost>, ToolError> {
        let hosting = self.get().ok_or_else(|| tool_error(&no_hosting()))?;
        hosting.rows.list().map_err(|error| tool_error(&error))
    }

    fn by_id(&self, host_id: &str) -> Result<Option<SshHost>, ToolError> {
        let hosting = self.get().ok_or_else(|| tool_error(&no_hosting()))?;
        hosting
            .rows
            .get_by_id(host_id)
            .map_err(|error| tool_error(&error))
    }

    fn probe<'a>(
        &'a self,
        host_id: &'a str,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<SshRemoteFolderProbe, ToolError>> {
        Box::pin(async move {
            let admin = self.admin().ok_or_else(|| tool_error(&no_hosting()))?;
            let probed = admin.probe_remote_folder(host_id, folder).await;
            probed.map_err(|error| tool_error(&error))
        })
    }

    fn read_file<'a>(
        &'a self,
        host_id: &'a str,
        path: &'a str,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<ReadFileResult, ToolError>> {
        Box::pin(async move {
            let hosting = self.get().ok_or_else(|| tool_error(&no_hosting()))?;
            #[expect(
                clippy::cast_precision_loss,
                reason = "a limit of a file is far below 2^53"
            )]
            let read = hosting
                .service
                .read_file(host_id, path, Some(max_bytes as f64));
            read.await.map_err(|error| tool_error(&error))
        })
    }
}

/// `hostAccessFor`, for a script that imports a board.
struct Scripts {
    hosts: HostsLater,
    host_id: String,
}

#[async_trait]
impl HostCommands for Scripts {
    async fn run(
        &self,
        command: scripts::HostCommand,
    ) -> Result<scripts::HostCommandResult, BoardError> {
        let failed = |error: HostError| BoardError::Other(error.to_string());
        let hosting = self.hosts.get().ok_or_else(|| failed(no_hosting()))?;
        #[expect(clippy::cast_precision_loss, reason = "a time limit is far below 2^53")]
        let timeout_ms = Number::new(command.time_limit.as_millis() as f64);
        let request = HostCommandRequest {
            file: command.program,
            args: command.arguments,
            cwd: Some(command.folder),
            env: None,
            stdin: None,
            stdin_close_after_reply_id: None,
            timeout_ms,
        };
        let ran = hosting
            .service
            .run_command(&self.host_id, request)
            .await
            .map_err(failed)?;
        Ok(scripts::HostCommandResult {
            code: ran.code,
            stdout: ran.stdout,
            stderr: Some(ran.stderr),
            timed_out: ran.timed_out,
            error: ran.error,
        })
    }
}

impl ScriptHosts for HostsLater {
    fn host_of(&self, project_path: &str) -> Option<HostFolder> {
        match self.remote_of(project_path) {
            Ok(remote) => remote.map(|remote| HostFolder {
                host_id: remote.host_id,
                folder: remote.path,
            }),
            Err(error) => {
                tracing::error!("[remote] the projects cannot be read: {error}");
                // A host that nobody can reach, so that the script does not run on this computer.
                Some(HostFolder {
                    host_id: String::new(),
                    folder: project_path.to_owned(),
                })
            }
        }
    }

    fn access(&self, host_id: &str) -> Option<Arc<dyn HostCommands>> {
        self.get()?;
        (!host_id.is_empty()).then(|| {
            Arc::new(Scripts {
                hosts: self.clone(),
                host_id: host_id.to_owned(),
            }) as Arc<dyn HostCommands>
        })
    }
}
