//! `command-builder.ts`: the command that starts Grok, and the files it reads from the folder.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::CliTarget;
use kangentic_agent_common::agent::hook_utils::EVENTS_PATH_ENVIRONMENT_VARIABLE;
use kangentic_agent_common::agent::mcp_relay_env::{KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV};
use kangentic_agent_common::shared::paths::{is_unix_like_shell, quote_arg, quote_multiline_arg};
use kangentic_agent_launch::git_exclude::ensure_local_git_excludes;
use kangentic_agent_launch::hooks::{McpServerInput, kangentic_mcp_server, mcp_bridge_script_env};
use kangentic_shared_domain::js;

use super::hooks::write_grok_hooks_file;
use super::mcp_config::{GrokMcpBlock, grok_config_path, write_grok_mcp_config};
use crate::text::filled;
use crate::{AgentServices, SpawnCommandOptions};

/// Why there is no command to start Grok with: the script a Grok elsewhere reaches the app through could not be
/// written.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct GrokCommandError(#[from] io::Error);

/// Whether a launch writes files into the folder.
pub(super) fn wires_folder(options: &SpawnCommandOptions) -> bool {
    filled(options.events_output_path.as_deref()).is_some() || options.mcp_connection().is_some()
}

/// `buildGrokEnv(options)`: the folder's files name these variables, so the token is in no file.
pub(super) fn grok_environment(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Option<IndexMap<String, String>> {
    let platform = services.machine.platform;
    let events_path = filled(options.events_output_path.as_deref());
    let mut environment = IndexMap::new();
    if let Some(events_path) = events_path.filter(|_| options.place().is_none()) {
        environment.insert(
            EVENTS_PATH_ENVIRONMENT_VARIABLE.to_owned(),
            events_path.to_owned(),
        );
    }
    if let Some(connection) = options.mcp_connection() {
        environment.insert(KANGENTIC_MCP_URL_ENV.to_owned(), connection.url.to_owned());
        environment.insert(KANGENTIC_MCP_TOKEN_ENV.to_owned(), connection.token.to_owned());
        if let Some((place, events_path)) = options.place().zip(events_path) {
            let directory = platform.dirname(events_path);
            environment.extend(mcp_bridge_script_env(&directory, place, platform));
        }
    }
    (!environment.is_empty()).then_some(environment)
}

/// `buildGrokCommand(options)`
pub(super) fn build_grok_command(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Result<String, GrokCommandError> {
    let platform = services.machine.platform;
    seed_git_excludes(services, options);
    write_folder_files(services, options)?;

    let shell = options.shell.as_deref();
    let quoted = |word: &str| quote_arg(word, shell, platform);
    let program = options.cli_target.as_ref().map(CliTarget::linux_cli_path);
    let mut parts = vec![quoted(program.unwrap_or(&options.agent_path))];
    let session = filled(options.session_id.as_deref());
    let is_resume = options.resume && session.is_some();
    // Grok's leader would answer with the login it was started with.
    if options.has_account_folder && !options.non_interactive {
        parts.push("--no-leader".to_owned());
    }
    if let Some(session) = session {
        let flag = if is_resume { "--resume" } else { "-s" };
        parts.extend([flag.to_owned(), quoted(session)]);
    }
    parts.extend([
        "--permission-mode".to_owned(),
        options.permission_mode.as_str().to_owned(),
    ]);
    if options.mcp_connection().is_some() {
        parts.extend(["--allow".to_owned(), quoted("MCPTool(kangentic__*)")]);
    }
    for (flag, value) in [
        ("--model", &options.model),
        ("--reasoning-effort", &options.effort),
    ] {
        if let Some(value) = filled(value.as_deref().map(js::trim)) {
            parts.extend([flag.to_owned(), quoted(value)]);
        }
    }
    // A resumed session is typed its prompt.
    if let Some(prompt) = filled(options.prompt.as_deref()).filter(|_| !is_resume) {
        let keeps_double_quotes = filled(shell).map_or(!platform.is_windows(), is_unix_like_shell);
        let prompt = if keeps_double_quotes {
            prompt.to_owned()
        } else {
            prompt.replace('"', "'")
        };
        let prompt = quote_multiline_arg(&prompt, shell, platform);
        if options.non_interactive {
            parts.extend(["-p".to_owned(), prompt]);
            parts.extend(["--output-format", "plain"].map(str::to_owned));
        } else {
            parts.extend([quoted("--"), prompt]);
        }
    }
    Ok(parts.join(" "))
}

/// `seedGitExcludes(options)`: the user's own config file stays in sight of git.
fn seed_git_excludes(services: &AgentServices, options: &SpawnCommandOptions) {
    let machine = &services.machine;
    let (disk, platform) = (&*machine.disk, machine.platform);
    let mut patterns = Vec::new();
    if wires_folder(options) {
        patterns.push(".kangentic/");
    }
    if filled(options.events_output_path.as_deref()).is_some() {
        patterns.push(".grok/hooks/kangentic.json");
    }
    if options.mcp_connection().is_some() && !disk.exists(&grok_config_path(platform, &options.cwd)) {
        patterns.push(".grok/config.toml");
    }
    if !patterns.is_empty() {
        ensure_local_git_excludes(disk, platform, &options.cwd, &patterns);
    }
}

fn write_folder_files(services: &AgentServices, options: &SpawnCommandOptions) -> io::Result<()> {
    let machine = &services.machine;
    let (disk, platform) = (&*machine.disk, machine.platform);
    let session_directory =
        filled(options.events_output_path.as_deref()).map(|events_path| platform.dirname(events_path));
    let elsewhere = options.place().zip(session_directory.as_deref());
    if session_directory.is_some() {
        write_grok_hooks_file(disk, platform, &services.hook, &options.cwd, elsewhere);
    }
    let Some(connection) = options.mcp_connection() else {
        return Ok(());
    };
    // `mcpBlockKind(options)`
    let block = match elsewhere {
        None => GrokMcpBlock::Url,
        Some((place, directory)) => {
            let input = McpServerInput {
                url: connection.url,
                token: connection.token,
                place: Some(place),
                directory,
            };
            GrokMcpBlock::for_server(&kangentic_mcp_server(disk, platform, input)?)
        }
    };
    write_grok_mcp_config(disk, platform, &options.cwd, block);
    Ok(())
}
