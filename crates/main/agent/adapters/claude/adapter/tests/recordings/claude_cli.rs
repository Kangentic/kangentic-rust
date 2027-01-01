//! A made-up Claude CLI.

use std::sync::Arc;

use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::HostExecRequest;

use crate::outside::{Answer, Outside, Runs};

/// A Claude CLI whose runs `answer` answers.
pub fn claude_cli(
    platform: Platform,
    environment: Environment,
    answer: impl Fn(&HostExecRequest) -> Answer + Send + Sync + 'static,
) -> (ClaudeCli, Runs) {
    let outside = Outside::answering(platform, answer);
    let environment = Arc::new(move || environment.clone());
    let cli = ClaudeCli::new(outside.off_main, outside.targets, platform, environment);
    (cli, outside.runs)
}
