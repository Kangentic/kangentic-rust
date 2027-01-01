//! `cli-run.ts`: runs the Claude CLI once, to its end.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliRunError, CliTargets, ExecCliOptions, ReadEnvironment,
};
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecError, ExecFailureKind, ExecOptions, ExecRunFailure, exec_run_failure_of,
};
use kangentic_shared_domain::utils::quote_cmd_executable;

const OUTPUT_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Why a run gave no output.
#[derive(Debug, thiserror::Error)]
pub enum ClaudeCliError {
    #[error("runClaudeCli takes plain arguments only")]
    NotPlain,
    /// The distro would answer for its own login under the account's name.
    #[error("runClaudeCli cannot set an account home for a CLI in WSL")]
    AccountHomeInWsl,
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Elsewhere(#[from] CliRunError),
    #[error(transparent)]
    Here(#[from] ExecError),
}

impl ClaudeCliError {
    const fn of_the_run(&self) -> Option<&ExecError> {
        match self {
            Self::Here(error) | Self::Elsewhere(CliRunError::Exec(error)) => Some(error),
            _ => None,
        }
    }

    /// `execRunFailureOf(error)`
    #[must_use]
    pub fn run_failure(&self) -> ExecRunFailure {
        let other = ExecRunFailure {
            kind: ExecFailureKind::Other,
            exit_code: None,
        };
        self.of_the_run().map_or(other, exec_run_failure_of)
    }

    /// What a run that failed had printed. A run that was ended for its time gave no answer, whatever it printed.
    #[must_use]
    pub fn printed(&self) -> &str {
        match self.of_the_run() {
            Some(ExecError::Failed(failure)) if !failure.killed => &failure.stdout,
            _ => "",
        }
    }
}

/// Runs the Claude CLI. The app has one.
pub struct ClaudeCli {
    off_main: Arc<OffMain>,
    targets: Arc<CliTargets>,
    platform: Platform,
    environment: ReadEnvironment,
}

impl fmt::Debug for ClaudeCli {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("ClaudeCli").finish_non_exhaustive()
    }
}

/// One argument that a shell takes without quotes: a word, a flag, a short id, or the name of a slash command.
fn is_plain(argument: &str) -> bool {
    let rest = argument.strip_prefix('/').unwrap_or(argument);
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "_.:=-".contains(letter);
    !rest.is_empty() && rest.chars().all(is_plain)
}

impl ClaudeCli {
    /// `environment` reads the one of this process, which a run with an account's home starts from.
    #[must_use]
    pub fn new(
        off_main: Arc<OffMain>,
        targets: Arc<CliTargets>,
        platform: Platform,
        environment: ReadEnvironment,
    ) -> Self {
        Self {
            off_main,
            targets,
            platform,
            environment,
        }
    }

    /// What the CLI writes. A Claude in a WSL distro runs there. On Windows a `.cmd` needs a shell, so every argument
    /// has to be a plain word. `extra_env` holds an account's home.
    ///
    /// # Errors
    /// For an argument that is no plain word, an account's home for a CLI in WSL, and a run that fails or takes
    /// longer than `timeout`.
    pub async fn run(
        &self,
        cli_path: &str,
        arguments: &[&str],
        timeout: Duration,
        extra_env: Option<&Environment>,
    ) -> Result<String, ClaudeCliError> {
        if !arguments.iter().all(|argument| is_plain(argument)) {
            return Err(ClaudeCliError::NotPlain);
        }
        let owned: Vec<String> = arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect();
        if let Some(target) = self
            .targets
            .resolve_cli_target(Some(cli_path), true)
            .await?
        {
            if extra_env.is_some_and(|extra| !extra.is_empty()) {
                return Err(ClaudeCliError::AccountHomeInWsl);
            }
            let options = ExecCliOptions {
                timeout,
                max_buffer: Some(OUTPUT_LIMIT_BYTES),
                ..ExecCliOptions::default()
            };
            let output = self.targets.exec_cli_for_target(&target, &owned, options);
            return Ok(output.await?.stdout);
        }
        let is_windows = self.platform.is_windows();
        let options = ExecOptions {
            env: extra_env.map(|extra| {
                let extra = extra
                    .iter()
                    .map(|(name, value)| (name.as_str(), Some(value.as_str())));
                child_process_env_over(&(self.environment)(), extra)
            }),
            timeout: Some(timeout),
            max_buffer: Some(OUTPUT_LIMIT_BYTES),
            windows_hide: is_windows,
            ..ExecOptions::default()
        };
        let output = if is_windows {
            let line = format!("{} {}", quote_cmd_executable(cli_path), arguments.join(" "));
            self.off_main.exec_async(&line, options).await?
        } else {
            self.off_main
                .exec_file_async(cli_path, &owned, options)
                .await?
        };
        Ok(output.stdout)
    }
}
