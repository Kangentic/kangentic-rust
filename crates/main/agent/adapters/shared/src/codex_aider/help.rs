//! Asking a CLI for its `--help`.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliRunError, CliTarget, CliTargets, ExecCliOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::utils::quote_cmd_executable;

const HELP_MAX_BUFFER: usize = 1024 * 1024;

/// Runs a CLI for its help: in its distro when it is in one, through the shell on Windows, and as a program
/// elsewhere.
#[derive(Clone)]
pub struct HelpRuns {
    pub off_main: Arc<OffMain>,
    pub targets: Arc<CliTargets>,
    pub platform: Platform,
    pub timeout: Duration,
}

impl HelpRuns {
    /// What `<cli_path> [subcommand] --help` prints. `subcommand` holds plain words the adapter writes itself.
    pub async fn read(
        &self,
        cli_path: &str,
        target: Option<&CliTarget>,
        subcommand: &[&str],
    ) -> Result<String, CliRunError> {
        let args = help_args(subcommand);
        if let Some(target) = target {
            let options = ExecCliOptions {
                timeout: self.timeout,
                max_buffer: Some(HELP_MAX_BUFFER),
                ..ExecCliOptions::default()
            };
            let output = self
                .targets
                .exec_cli_for_target(target, &args, options)
                .await?;
            return Ok(output.stdout);
        }
        let options = ExecOptions {
            timeout: Some(self.timeout),
            max_buffer: Some(HELP_MAX_BUFFER),
            windows_hide: self.platform.is_windows(),
            ..ExecOptions::default()
        };
        let output = if self.platform.is_windows() {
            let line = format!("{} {}", quote_cmd_executable(cli_path), args.join(" "));
            self.off_main.exec_async(&line, options).await
        } else {
            self.off_main
                .exec_file_async(cli_path, &args, options)
                .await
        };
        Ok(output?.stdout)
    }
}

pub fn help_args(subcommand: &[&str]) -> Vec<String> {
    let words = subcommand.iter().chain(&["--help"]);
    words.map(|word| (*word).to_owned()).collect()
}
