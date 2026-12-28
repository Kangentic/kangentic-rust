//! The system's shells, and what the app has the system open or start.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::{ChildEvent, ChildStdio, SpawnOptions};
use kangentic_agent_common::shared::child_env::child_process_env;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_automations::adapters::FindSpawnHelper;
use kangentic_ipc_helpers::open_path::PathOpener;
use kangentic_pty_lifecycle::spawn::shell_launch::{ShellLaunchTarget, resolve_shell_launch};
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::browser::{EXTERNAL_OPEN_SCHEMES, is_allowed_external_url};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, ShellExecResult, ShellGetAvailableResultItem};

use crate::app::Failure;

/// `shellResolver`
pub trait Shells {
    /// `getAvailableShells`
    fn available(&self) -> LocalBoxFuture<'static, Vec<ShellGetAvailableResultItem>>;

    /// `getDefaultShell`
    fn default_shell(&self) -> LocalBoxFuture<'static, String>;
}

impl Shells for Rc<ShellResolver> {
    fn available(&self) -> LocalBoxFuture<'static, Vec<ShellGetAvailableResultItem>> {
        let resolver = self.clone();
        Box::pin(async move {
            let shells = resolver.available_shells().await.into_iter();
            let shells = shells.map(|shell| ShellGetAvailableResultItem {
                name: shell.name,
                path: shell.path,
            });
            shells.collect()
        })
    }

    fn default_shell(&self) -> LocalBoxFuture<'static, String> {
        let resolver = self.clone();
        Box::pin(async move { ShellResolver::default_shell(&resolver).await })
    }
}

/// `shell.openExternal`: opens a link in the program the user has for it.
pub trait ExternalLinks {
    fn open(&self, url: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// The messages about the system's own programs.
#[derive(Clone)]
pub struct ShellMessages {
    /// `app.getVersion()`
    pub app_version: String,
    pub shells: Rc<dyn Shells>,
    pub opener: PathOpener,
    pub links: Rc<dyn ExternalLinks>,
    pub files: Arc<dyn Files>,
    pub off_main: Arc<OffMain>,
    pub find_helper: FindSpawnHelper,
    pub platform: Platform,
}

/// A page sent no command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("shell:exec requires a non-empty command string")]
pub struct NoCommandError;

impl ShellMessages {
    /// `IPC.APP_GET_VERSION`
    #[must_use]
    pub fn version(&self) -> &str {
        &self.app_version
    }

    /// `IPC.SHELL_GET_AVAILABLE`
    pub async fn available(&self) -> Vec<ShellGetAvailableResultItem> {
        self.shells.available().await
    }

    /// `IPC.SHELL_GET_DEFAULT`
    pub async fn default_shell(&self) -> String {
        self.shells.default_shell().await
    }

    /// `IPC.SHELL_OPEN_PATH`: an empty text when it opened, and otherwise why it did not.
    pub async fn open_path(&self, path: &str) -> String {
        self.opener
            .open(&self.platform.normalize(path), None, None)
            .await
    }

    /// `IPC.SHELL_OPEN_EXTERNAL`. `None` for a link the app never opens.
    #[must_use]
    pub fn open_external(&self, url: &str) -> Option<LocalBoxFuture<'static, Result<(), Failure>>> {
        if !is_allowed_external_url(url, &EXTERNAL_OPEN_SCHEMES) {
            tracing::warn!("[SHELL_OPEN_EXTERNAL] Blocked disallowed URL: {url}");
            return None;
        }
        Some(self.links.open(url))
    }

    /// `IPC.SHELL_SHOW_ITEM_IN_FOLDER`
    pub fn show_item_in_folder(&self, path: &str) {
        self.opener
            .shell
            .show_item_in_folder(&self.platform.normalize(path));
    }

    /// `IPC.SHELL_EXEC`: starts a command of the user's own, which goes on when the app quits. It has no `pid` when
    /// it did not start.
    ///
    /// # Errors
    /// Without a command, and for a folder that is not there.
    pub async fn exec(&self, command: &str, cwd: &str) -> Result<ShellExecResult, Failure> {
        if js::trim(command).is_empty() {
            return Err(NoCommandError.into());
        }
        if cwd.is_empty() || !self.files.exists(cwd) {
            let refusal = format!("shell:exec requires a valid cwd directory (got \"{cwd}\")");
            return Err(RefusalError::new(refusal).into());
        }
        tracing::info!("[shell:exec] command=\"{command}\" cwd=\"{cwd}\"");
        let find_helper = || (self.find_helper)();
        let launch = resolve_shell_launch(
            ShellLaunchTarget::Command(command),
            self.platform,
            find_helper,
        );
        let options = SpawnOptions {
            cwd: Some(cwd.to_owned()),
            env: child_process_env([]),
            shell: launch.shell,
            detached: true,
            stdio: ChildStdio::Ignore,
            windows_hide: false,
            outlives_app: true,
            user_command: true,
            ..SpawnOptions::default()
        };
        let mut child = self
            .off_main
            .spawn_off_main(&launch.file, &launch.args, &options)
            .child;
        while let Some(event) = child.events.recv().await {
            match event {
                ChildEvent::Spawned => {
                    let pid = child.handle.pid().map(Number::from);
                    return Ok(ShellExecResult { pid });
                }
                ChildEvent::Failed(error) => {
                    tracing::warn!("[shell:exec] could not start: {error}");
                    break;
                }
                _ => {}
            }
        }
        Ok(ShellExecResult::default())
    }
}

impl fmt::Debug for ShellMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ShellMessages")
            .finish_non_exhaustive()
    }
}
