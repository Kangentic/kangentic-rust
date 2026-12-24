//! What a CLI prints about itself.

use std::time::Duration;

use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli_target::{CliTarget, ExecCliOptions};
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::utils::quote_cmd_executable;

const HELP_TIMEOUT: Duration = Duration::from_secs(5);
const HELP_MAX_BUFFER: usize = 1024 * 1024;

/// `readHelpText(cliPath, target)` of Copilot and Kimi. Empty when the CLI did not answer.
pub(crate) async fn help_text(
    detection: &DetectionServices,
    cli_path: &str,
    target: Option<&CliTarget>,
) -> String {
    let arguments = ["--help".to_owned()];
    if let Some(target) = target {
        let options = ExecCliOptions {
            cwd: None,
            timeout: HELP_TIMEOUT,
            max_buffer: Some(HELP_MAX_BUFFER),
            env: None,
        };
        let run = detection.targets.exec_cli_for_target(target, &arguments, options);
        return run.await.map(|output| output.stdout).unwrap_or_default();
    }
    let is_windows = detection.platform.is_windows();
    let options = ExecOptions {
        cwd: None,
        env: None,
        timeout: Some(HELP_TIMEOUT),
        max_buffer: Some(HELP_MAX_BUFFER),
        windows_hide: is_windows,
    };
    let output = if is_windows {
        let command = format!("{} --help", quote_cmd_executable(cli_path));
        detection.off_main.exec_async(&command, options).await
    } else {
        let run = detection.off_main.exec_file_async(cli_path, &arguments, options);
        run.await
    };
    output.map(|output| output.stdout).unwrap_or_default()
}
