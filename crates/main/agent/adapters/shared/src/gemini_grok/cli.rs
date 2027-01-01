//! Short runs of a CLI, for what it says about itself.

use std::time::Duration;

use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_target::{CliRunError, CliTarget, ExecCliOptions};
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::utils::quote_cmd_executable;

const TIMEOUT: Duration = Duration::from_secs(5);

/// What a CLI prints for these arguments, where it is. On Windows a shell runs it, because the CLI may be a script,
/// so the arguments have to be words no shell changes.
pub async fn cli_output(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
    arguments: &[&str],
    max_buffer: Option<usize>,
) -> Result<String, CliRunError> {
    let owned: Vec<String> = arguments
        .iter()
        .map(|argument| (*argument).to_owned())
        .collect();
    if let Some(target) = target {
        let options = ExecCliOptions {
            cwd: None,
            timeout: TIMEOUT,
            max_buffer,
            env: None,
        };
        let run = detection
            .targets
            .exec_cli_for_target(target, &owned, options);
        return Ok(run.await?.stdout);
    }
    let options = ExecOptions {
        timeout: Some(TIMEOUT),
        max_buffer,
        windows_hide: detection.platform.is_windows(),
        ..ExecOptions::default()
    };
    let output = if detection.platform.is_windows() {
        let command = format!("{} {}", quote_cmd_executable(cli_path), arguments.join(" "));
        detection.off_main.exec_async(&command, options).await
    } else {
        detection
            .off_main
            .exec_file_async(cli_path, &owned, options)
            .await
    };
    Ok(output?.stdout)
}
