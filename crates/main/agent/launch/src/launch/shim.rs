//! Starts an agent whose CLI npm installed on Windows, without losing the lines of its prompt.
//!
//! npm installs a CLI as a `.cmd`, which cmd.exe runs, and cmd.exe ends a command at the first line end. The
//! agent would see `<task>` and nothing else. npm writes two more scripts beside it, one for PowerShell and
//! one for `sh`, and both hand on every line. So each shell gets its own, and a prompt that has to go through
//! the `.cmd` is made one line.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::cli::npm_shim_target::is_windows_batch_shim;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::utils::{is_powershell_shell, is_unix_like_shell, sanitize_for_pty};
use serde::Serialize;
use tokio::sync::OnceCell;

use crate::disk::blocking;
use crate::js::{self, Pattern};

const POLICY_TIMEOUT: Duration = Duration::from_secs(5);

/// The ending of a file name, with its dot.
static EXTENSION: Pattern = Pattern::new(r"\.[^.\/\\]+$");

fn extension(path: &str) -> &str {
    EXTENSION
        .find(path)
        .map_or("", |found| &path[found.start()..])
}

/// The path with another ending, which is another of npm's scripts for the same CLI.
#[must_use]
pub fn shim_sibling(path: &str, ending: &str) -> String {
    format!("{}{ending}", &path[..path.len() - extension(path).len()])
}

/// One key for a CLI and npm's other scripts for it, so that what an adapter keeps under the path it found is
/// found again under the path a launch used.
#[must_use]
pub fn shim_family_key(path: &str, platform: Platform) -> String {
    let is_script =
        [".cmd", ".bat", ".ps1"].contains(&extension(path).to_ascii_lowercase().as_str());
    let family = if is_script {
        shim_sibling(path, "")
    } else {
        path.to_owned()
    };
    if platform.is_windows() {
        family.to_lowercase()
    } else {
        family
    }
}

/// The path to start a CLI by without a shell, from the one a session was started with. Neither of npm's other
/// scripts starts outside its shell, so the `.cmd` beside it is the one.
pub fn headless_cli_path(
    files: &(impl Files + ?Sized),
    platform: Platform,
    launch_path: &str,
) -> String {
    let ending = extension(launch_path).to_lowercase();
    if platform.is_windows() && (ending.is_empty() || ending == ".ps1") {
        for ending in [".cmd", ".bat"] {
            let batch = shim_sibling(launch_path, ending);
            if files.exists(&batch) {
                return batch;
            }
        }
    }
    launch_path.to_owned()
}

/// Whether PowerShell runs a script that is not signed under this policy.
#[must_use]
pub fn execution_policy_allows_scripts(policy: Option<&str>) -> bool {
    policy.is_some_and(|policy| {
        let policy = js::trim(policy).to_lowercase();
        ["remotesigned", "unrestricted", "bypass"].contains(&policy.as_str())
    })
}

/// Asks a PowerShell for its policy, or gives `None` when it does not say. `environment` is the app's own.
///
/// It is asked without `PSModulePath`. With the one PowerShell 7 hands on, Windows PowerShell loads a module
/// that is not its own and fails.
pub async fn probe_execution_policy(
    off_main: &OffMain,
    shell: &str,
    mut environment: Environment,
) -> Option<String> {
    environment.retain(|name, _| !name.eq_ignore_ascii_case("PSModulePath"));
    let arguments = [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Get-ExecutionPolicy",
    ]
    .map(str::to_owned);
    let options = ExecOptions {
        env: Some(environment),
        timeout: Some(POLICY_TIMEOUT),
        windows_hide: true,
        ..ExecOptions::default()
    };
    let output = off_main
        .exec_file_async(shell, &arguments, options)
        .await
        .ok()?;
    let policy = js::trim(&output.stdout);
    (!policy.is_empty()).then(|| policy.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShimLaunchStrategy {
    /// The CLI is no `.cmd`, or the shell needs nothing else.
    Unchanged,
    /// PowerShell runs npm's `.ps1`.
    Ps1Sibling,
    /// Git Bash runs npm's script for `sh`.
    ShSibling,
    /// The `.cmd` stays, and the prompt is one line.
    FlattenedPrompt,
}

/// What to start, and the prompt to start it with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShimLaunch {
    pub agent_path: String,
    pub prompt: Option<String>,
    pub strategy: ShimLaunchStrategy,
}

/// Settles how a CLI is started. The app has one, because it asks each shell for its policy only once.
pub struct ShimLauncher {
    off_main: Arc<OffMain>,
    files: Arc<dyn Files>,
    environment: ReadEnvironment,
    platform: Platform,
    /// By shell. A shell that did not say is not asked again.
    policies: Mutex<HashMap<String, Arc<OnceCell<Option<String>>>>>,
    /// The shells and CLIs that were warned about.
    warned: Mutex<HashSet<(String, String)>>,
}

impl fmt::Debug for ShimLauncher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ShimLauncher")
            .field("policies", &self.policies)
            .finish_non_exhaustive()
    }
}

impl ShimLauncher {
    /// `environment` is [`HookNode::read_environment`](crate::hooks::HookNode::read_environment).
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        files: Arc<dyn Files>,
        environment: ReadEnvironment,
        platform: Platform,
    ) -> Self {
        Self {
            off_main,
            files,
            environment,
            platform,
            policies: Mutex::default(),
            warned: Mutex::default(),
        }
    }

    /// How the shell of a session starts this CLI. A resume has no prompt.
    pub async fn resolve(
        &self,
        agent_path: &str,
        shell: Option<&str>,
        prompt: Option<&str>,
    ) -> ShimLaunch {
        let launch = |agent_path: String, strategy| ShimLaunch {
            agent_path,
            prompt: prompt.map(str::to_owned),
            strategy,
        };
        let is_shim = self.platform.is_windows() && is_windows_batch_shim(agent_path);
        let Some(shell) = shell.filter(|_| is_shim) else {
            return launch(agent_path.to_owned(), ShimLaunchStrategy::Unchanged);
        };
        let reason = if is_powershell_shell(shell) {
            let script = shim_sibling(agent_path, ".ps1");
            if self.exists(&script).await {
                let policy = self.policy(shell).await;
                if execution_policy_allows_scripts(policy.as_deref()) {
                    return launch(script, ShimLaunchStrategy::Ps1Sibling);
                }
                blocked_policy_message(agent_path, &script, shell, policy.as_deref())
            } else {
                no_sibling_message(agent_path, &script)
            }
        } else if is_unix_like_shell(shell) && !shell.to_lowercase().starts_with("wsl") {
            let script = shim_sibling(agent_path, "");
            if self.is_shell_script(&script).await {
                return launch(script, ShimLaunchStrategy::ShSibling);
            }
            no_sibling_message(agent_path, &script)
        } else {
            // For cmd.exe the prompt is made one line where it is quoted. WSL cannot start a `.cmd` at all.
            return launch(agent_path.to_owned(), ShimLaunchStrategy::Unchanged);
        };
        if prompt.is_some() {
            self.warn_once(shell, agent_path, &reason);
        }
        ShimLaunch {
            agent_path: agent_path.to_owned(),
            prompt: prompt.map(sanitize_for_pty),
            strategy: ShimLaunchStrategy::FlattenedPrompt,
        }
    }

    async fn exists(&self, path: &str) -> bool {
        let path = path.to_owned();
        blocking(&self.files, move |files| files.exists(&path)).await
    }

    async fn is_shell_script(&self, path: &str) -> bool {
        let path = path.to_owned();
        blocking(&self.files, move |files| {
            files.exists(&path) && files.read_start(&path, 2).is_ok_and(|start| start == b"#!")
        })
        .await
    }

    async fn policy(&self, shell: &str) -> Option<String> {
        let policy = {
            let mut policies = self.policies.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(policies.entry(shell.to_owned()).or_default())
        };
        policy
            .get_or_init(|| probe_execution_policy(&self.off_main, shell, (self.environment)()))
            .await
            .clone()
    }

    fn warn_once(&self, shell: &str, agent_path: &str, reason: &str) {
        let key = (shell.to_owned(), agent_path.to_owned());
        let mut warned = self.warned.lock().unwrap_or_else(PoisonError::into_inner);
        if warned.insert(key) {
            tracing::warn!("{reason}");
        }
    }
}

fn no_sibling_message(agent_path: &str, script: &str) -> String {
    format!(
        "[shim-launch] {agent_path} is a cmd.exe batch shim with no {script} beside it. \
         cmd.exe cuts the command line at the first newline, so the task prompt is flattened to one \
         line for this session. An npm install writes the sibling shims automatically; otherwise point \
         Settings > Agent at the CLI's native executable to keep multi-line prompts."
    )
}

fn blocked_policy_message(
    agent_path: &str,
    script: &str,
    shell: &str,
    policy: Option<&str>,
) -> String {
    let policy = policy.unwrap_or("unknown");
    format!(
        "[shim-launch] {script} exists but {shell} reports execution policy \
         \"{policy}\", which blocks .ps1 scripts, so the agent launches through {agent_path} \
         via cmd.exe and the task prompt is flattened to one line. Fix: run \
         \"Set-ExecutionPolicy RemoteSigned -Scope CurrentUser\" in that PowerShell, then restart \
         Kangentic (the policy is probed once per shell per run)."
    )
}
