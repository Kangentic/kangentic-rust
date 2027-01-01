//! Short runs of a CLI, for what it says about itself.

use std::time::Duration;

use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_target::{CliRunError, CliTarget, ExecCliOptions};
use kangentic_agent_common::utility_process::off_main_exec::{ExecOptions, ExecOutput};
use kangentic_shared_domain::utils::quote_cmd_executable;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const HELP_MAX_BUFFER: usize = 1024 * 1024;

/// Runs a CLI where it is. On Windows a shell does it, because the CLI may be a script, so the arguments have to be
/// words no shell changes.
pub async fn run_cli(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
    arguments: &[&str],
    options: ExecOptions,
) -> Result<ExecOutput, CliRunError> {
    let owned: Vec<String> = arguments
        .iter()
        .map(|argument| (*argument).to_owned())
        .collect();
    if let Some(target) = target {
        let options = ExecCliOptions {
            cwd: options.cwd,
            timeout: options.timeout.unwrap_or_default(),
            max_buffer: options.max_buffer,
            env: None,
        };
        return detection
            .targets
            .exec_cli_for_target(target, &owned, options)
            .await;
    }
    let output = if detection.platform.is_windows() {
        let command = format!("{} {}", quote_cmd_executable(cli_path), arguments.join(" "));
        detection.off_main.exec_async(&command, options).await
    } else {
        detection
            .off_main
            .exec_file_async(cli_path, &owned, options)
            .await
    };
    Ok(output?)
}

/// `readHelpText(cliPath, target)` of Copilot and Kimi. Empty when the CLI did not answer.
pub async fn help_text(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
) -> String {
    let options = ExecOptions {
        timeout: Some(HELP_TIMEOUT),
        max_buffer: Some(HELP_MAX_BUFFER),
        windows_hide: detection.platform.is_windows(),
        ..ExecOptions::default()
    };
    let output = run_cli(detection, cli_path, target, &["--help"], options).await;
    output.map(|output| output.stdout).unwrap_or_default()
}
