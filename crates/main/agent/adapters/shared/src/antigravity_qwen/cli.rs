//! A short run of an agent's CLI that asks it about itself.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliRunError, CliTarget, CliTargets, ExecCliOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecOptions, ExecOutput};
use kangentic_shared_domain::utils::quote_cmd_executable;

const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

/// Runs a CLI where it is installed.
#[derive(Clone)]
pub struct CliQuestions {
    pub off_main: Arc<OffMain>,
    pub targets: Arc<CliTargets>,
    pub platform: Platform,
}

impl CliQuestions {
    pub async fn ask(
        &self,
        cli_path: &str,
        args: &[&str],
        timeout: Duration,
        target: Option<&CliTarget>,
    ) -> Result<ExecOutput, CliRunError> {
        let owned: Vec<String> = args.iter().map(|&argument| argument.to_owned()).collect();
        if let Some(target) = target {
            let options = ExecCliOptions {
                timeout,
                max_buffer: Some(MAX_OUTPUT_BYTES),
                ..ExecCliOptions::default()
            };
            return self
                .targets
                .exec_cli_for_target(target, &owned, options)
                .await;
        }
        let options = ExecOptions {
            timeout: Some(timeout),
            max_buffer: Some(MAX_OUTPUT_BYTES),
            windows_hide: self.platform.is_windows(),
            ..ExecOptions::default()
        };
        let run = if self.platform.is_windows() {
            let command = format!("{} {}", quote_cmd_executable(cli_path), args.join(" "));
            self.off_main.exec_async(&command, options).await
        } else {
            self.off_main
                .exec_file_async(cli_path, &owned, options)
                .await
        };
        run.map_err(CliRunError::Exec)
    }
}
