//! Finds the `node` that only the profile of the user's Git Bash knows, for the sessions of Windows.
//!
//! A session gets the environment of the app, which on Windows reads no shell profile. The original looks because
//! its hooks run in node. Those no longer need it, but the folder is on the PATH of every session and of every
//! search for a CLI after that, which a user of 0.74.0 can rely on.
//!
//! The original changes the PATH of its own process. A Rust program cannot do that safely once it has threads, so
//! [`HookNode`] keeps the folder and adds it to each environment: [`HookNode::read_environment`] is what the app
//! hands to all that would read its environment.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::cli::which::ProgramLookup;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over, variable};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions};
use serde::Serialize;
use tokio::sync::SetOnce;

use crate::bounded::bounded_wait;
use crate::disk::blocking;
use crate::js;
use crate::launch::{
    append_path_folder, git_for_windows_bin_candidates, path_key_of, windows_path_folders,
};

/// How long the login shell may take. A profile that sets up node versions is slow the first time.
pub const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(10);

const START_MARKER: &str = "___KANGENTIC_NODE_BEGIN___";
const END_MARKER: &str = "___KANGENTIC_NODE_END___";

/// Prints the path as Windows writes it, between the markers, because a profile may print too.
const LOGIN_SHELL_COMMAND: &str = concat!(
    "printf '%s' '___KANGENTIC_NODE_BEGIN___'; ",
    "node_file=$(type -P node) && cygpath -w \"$node_file\"; ",
    "printf '%s' '___KANGENTIC_NODE_END___'"
);

/// Where a session finds `node`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookNodeState {
    /// On the app's own PATH.
    Yes,
    /// In the folder the login shell named.
    LoginShell,
    No,
    /// Nobody looked, or the search still runs.
    Unknown,
}

#[derive(Debug, Clone)]
struct Found {
    state: HookNodeState,
    folder: Option<String>,
}

impl From<HookNodeState> for Found {
    fn from(state: HookNodeState) -> Self {
        Self {
            state,
            folder: None,
        }
    }
}

/// The search, which runs once. The app has one.
pub struct HookNode {
    off_main: Arc<OffMain>,
    files: Arc<dyn Files>,
    find_on_path: ProgramLookup,
    environment: ReadEnvironment,
    platform: Platform,
    has_started: AtomicBool,
    found: SetOnce<Found>,
}

impl fmt::Debug for HookNode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HookNode")
            .field("found", &self.found.get())
            .finish_non_exhaustive()
    }
}

/// What the login shell printed between the markers.
#[must_use]
pub fn node_path_from_login_shell_output(output: &str) -> Option<&str> {
    let (_, after) = output.split_once(START_MARKER)?;
    let (found, _) = after.split_once(END_MARKER)?;
    Some(js::trim(found)).filter(|found| !found.is_empty())
}

/// Adds a folder at the end of the environment's PATH, unless it is there.
fn append_to_path(environment: &mut Environment, folder: &str) {
    let key = path_key_of(environment).to_owned();
    let path = environment.get(&key).map_or("", String::as_str);
    let folder_key = folder.to_lowercase();
    let is_there = windows_path_folders(path)
        .iter()
        .any(|existing| existing.to_lowercase() == folder_key);
    if !is_there {
        let path = append_path_folder(path, folder);
        environment.insert(key, path);
    }
}

impl HookNode {
    /// `find_on_path` and `environment` are the app's own, without what this finds.
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        files: Arc<dyn Files>,
        find_on_path: ProgramLookup,
        environment: ReadEnvironment,
        platform: Platform,
    ) -> Self {
        Self {
            off_main,
            files,
            find_on_path,
            environment,
            platform,
            has_started: AtomicBool::new(false),
            found: SetOnce::new(),
        }
    }

    /// Starts the search, the first time. Has to be called inside a tokio runtime.
    pub fn start(self: &Arc<Self>) {
        if self.has_started.swap(true, Ordering::Relaxed) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let found = this.look().await;
            // Only this task sets it.
            let _ = this.found.set(found);
        });
    }

    /// The answer, or `Unknown` while there is none.
    #[must_use]
    pub fn state(&self) -> HookNodeState {
        self.found
            .get()
            .map_or(HookNodeState::Unknown, |found| found.state)
    }

    /// Starts the search and waits for its answer, at most this long. A launch waits here before it builds the
    /// environment of its session.
    pub async fn wait(self: &Arc<Self>, timeout: Duration) -> HookNodeState {
        self.start();
        bounded_wait(self.found.wait(), timeout).await;
        self.state()
    }

    /// Adds the folder that was found to an environment.
    pub fn extend(&self, environment: &mut Environment) {
        if let Some(folder) = self.found.get().and_then(|found| found.folder.as_deref()) {
            append_to_path(environment, folder);
        }
    }

    /// The app's environment, from now on with the folder that was found.
    #[must_use]
    pub fn read_environment(self: &Arc<Self>) -> ReadEnvironment {
        let this = Arc::clone(self);
        Arc::new(move || {
            let mut environment = (this.environment)();
            this.extend(&mut environment);
            environment
        })
    }

    async fn look(&self) -> Found {
        if !(self.find_on_path)("node".to_owned()).await.is_empty() {
            return HookNodeState::Yes.into();
        }
        let environment = (self.environment)();
        let is_off = variable(&environment, "KANGENTIC_SHELL_ENV", self.platform) == Some("off");
        // The app takes the PATH of the login shell over when it starts on macOS and Linux.
        if !self.platform.is_windows() || is_off {
            return HookNodeState::No.into();
        }
        match self.folder_of_login_shell(environment).await {
            Ok(Some(folder)) => {
                tracing::info!("[hook-node] added the node Git Bash's login profile finds to PATH");
                Found {
                    state: HookNodeState::LoginShell,
                    folder: Some(folder),
                }
            }
            Ok(None) => {
                tracing::info!("[hook-node] no node on PATH or in Git Bash's login profile");
                HookNodeState::No.into()
            }
            Err(_) => {
                tracing::info!("[hook-node] Git Bash's login shell did not answer");
                HookNodeState::No.into()
            }
        }
    }

    async fn folder_of_login_shell(
        &self,
        environment: Environment,
    ) -> Result<Option<String>, ExecError> {
        let windows = Platform::Windows;
        let options = ExecOptions {
            env: Some(child_process_env_over(
                &environment,
                [("TERM", Some("dumb"))],
            )),
            timeout: Some(LOGIN_SHELL_TIMEOUT),
            windows_hide: true,
            ..ExecOptions::default()
        };
        let bash = blocking(&self.files, move |files| {
            let path = environment
                .get(path_key_of(&environment))
                .map_or("", String::as_str);
            let folders = windows_path_folders(path);
            let folders =
                git_for_windows_bin_candidates(&environment, &folders, |path| files.exists(path));
            let mut candidates = folders
                .iter()
                .map(|folder| windows.join(&[folder, "bash.exe"]));
            candidates.find(|bash| files.exists(bash))
        });
        let Some(bash) = bash.await else {
            return Ok(None);
        };
        let arguments = ["-ilc", LOGIN_SHELL_COMMAND].map(str::to_owned);
        let output = self
            .off_main
            .exec_file_async(&bash, &arguments, options)
            .await?;
        let Some(node) = node_path_from_login_shell_output(&output.stdout) else {
            return Ok(None);
        };
        let folder = windows.dirname(node);
        let is_whole = windows.is_absolute(node);
        let node = node.to_owned();
        let is_there = is_whole && blocking(&self.files, move |files| files.exists(&node)).await;
        Ok(is_there.then_some(folder))
    }
}
