//! The command that starts Copilot, and the files it is told to read.

use std::io;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, cli_path_for_target};
use kangentic_agent_common::agent::hooks::hook_utils::HookCommandError;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::prepare_wsl_hook_transport;
use kangentic_agent_common::agent::prompt::directive_builders::DirectiveError;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_agent_launch::hooks::{
    KangenticMcpServer, McpServerInput, background_shell_hint_command_for, kangentic_mcp_server,
    wsl_background_shell_hint_command_for,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::PermissionMode;
use serde_json::{Value, json};

use super::hooks::{
    COPILOT_HOOK_SHELL, CopilotSessionHooks, copilot_background_command_spec,
    write_copilot_session_config,
};
use super::session_state::{SESSION_CONFIG_DIR_NAME, seed_resumed_session_state};
use crate::text::{filled, prompt_argument};
use crate::{AgentServices, SpawnCommandOptions};

/// The name of the app's MCP server in Copilot.
pub(super) const MCP_SERVER: &str = "kangentic";

/// Why there is no command for a session.
#[derive(Debug, thiserror::Error)]
pub enum CopilotCommandError {
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Hook(#[from] HookCommandError),
    #[error(transparent)]
    Directive(#[from] DirectiveError),
}

/// `mapPermissionMode(mode, nonInteractive)`. Assisted approvals of an interactive session are a setting.
const fn permission_flags(mode: PermissionMode, non_interactive: bool) -> &'static [&'static str] {
    match mode {
        PermissionMode::Plan => &["--plan"],
        PermissionMode::DontAsk => &["--plan", "--no-ask-user"],
        PermissionMode::AcceptEdits => &["--allow-tool=write"],
        PermissionMode::Auto if non_interactive => &["--assisted-approval"],
        PermissionMode::Default | PermissionMode::Auto => &[],
        PermissionMode::BypassPermissions => &["--yolo"],
    }
}

/// Whether the mode would ask before each call of the app's own tools.
const fn asks_for_kangentic_tools(mode: PermissionMode) -> bool {
    matches!(
        mode,
        PermissionMode::Default | PermissionMode::AcceptEdits | PermissionMode::Auto
    )
}

/// The app's MCP server as an entry of Copilot's config.
pub(super) fn mcp_config(server: &KangenticMcpServer) -> Value {
    let entry = match server {
        KangenticMcpServer::Http { url, token } => {
            json!({ "type": "http", "url": url, "headers": { "X-Kangentic-Token": token } })
        }
        KangenticMcpServer::Stdio {
            launch,
            token_env,
            token,
        } => json!({
            "type": "stdio",
            "command": launch.command,
            "args": launch.args,
            "env": { token_env: token },
            "tools": ["*"],
        }),
    };
    json!({ "mcpServers": { MCP_SERVER: entry } })
}

/// `buildCopilotCommand(options)`. Writes the config folder of the session and its MCP file as well.
pub(super) fn build_copilot_command(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Result<String, CopilotCommandError> {
    let platform = services.machine.platform;
    let shell = options.shell.as_deref();
    let quoted = |argument: &str| quote_arg(argument, shell, platform);
    let session_id = filled(options.session_id.as_deref());

    let there = options.cli_target.as_ref().map(CliTarget::linux_cli_path);
    let config_directory = write_session_files(services, options)?;
    let mut parts = vec![quoted(there.unwrap_or(&options.agent_path))];
    if let Some(session_id) = session_id {
        parts.extend(["--session-id".to_owned(), quoted(session_id)]);
    }
    if let Some(directory) = config_directory {
        let directory = cli_path_for_target(&directory, options.place(), platform);
        parts.extend(["--config-dir".to_owned(), quoted(&directory)]);
    }
    let flags = permission_flags(options.permission_mode, options.non_interactive);
    parts.extend(flags.iter().map(|flag| (*flag).to_owned()));
    if let Some(path) = write_mcp_config(services, options)? {
        let path = cli_path_for_target(&path, options.place(), platform);
        parts.extend([
            "--additional-mcp-config".to_owned(),
            quoted(&format!("@{path}")),
        ]);
        if asks_for_kangentic_tools(options.permission_mode) {
            parts.extend(["--allow-tool", MCP_SERVER].map(str::to_owned));
        }
    }
    for (flag, value) in [
        ("--model", &options.model),
        ("--reasoning-effort", &options.effort),
    ] {
        if let Some(value) = filled(value.as_deref().map(js::trim)) {
            parts.extend([flag.to_owned(), quoted(value)]);
        }
    }
    let prompt = filled(options.prompt.as_deref());
    let prompt = prompt.map(|prompt| prompt_argument(prompt, shell, platform));
    if options.non_interactive {
        parts.push("-p".to_owned());
        parts.extend(prompt);
    } else if let Some(prompt) = prompt.filter(|_| !options.resume) {
        parts.extend(["-i".to_owned(), prompt]);
    }
    Ok(parts.join(" "))
}

/// The config folder of the launch, once it is written. `None` for a launch that reports no events.
fn write_session_files(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Result<Option<String>, CopilotCommandError> {
    let Some(events_path) = filled(options.events_output_path.as_deref()) else {
        return Ok(None);
    };
    let machine = &services.machine;
    let (disk, platform) = (&*machine.disk, machine.platform);
    let session_directory = platform.dirname(events_path);
    let config_directory = platform.join(&[&session_directory, SESSION_CONFIG_DIR_NAME]);
    let place = options.place();
    let spec = copilot_background_command_spec();
    let is_offered = services.offers_mark_background_service(options);
    let transport = match place {
        Some(place) => Some((
            place,
            prepare_wsl_hook_transport(disk, &session_directory, platform)?,
        )),
        None => None,
    };
    let elsewhere = transport.as_ref().map(|(place, paths)| (*place, paths));
    let background_shell_hint_command = match elsewhere {
        Some((place, paths)) => {
            wsl_background_shell_hint_command_for(is_offered, &spec, paths, place, platform)
        }
        None => background_shell_hint_command_for(
            is_offered,
            &spec,
            COPILOT_HOOK_SHELL,
            &services.hook,
        )?,
    };
    let hooks = CopilotSessionHooks {
        hook: &services.hook,
        events_output_path: events_path,
        status_output_path: options.status_output_path.as_deref(),
        elsewhere,
        background_shell_hint_command,
        capture_prompt_text: options.capture_prompt_text,
        assisted_approvals: options.permission_mode == PermissionMode::Auto,
    };
    write_copilot_session_config(machine, &config_directory, &hooks)?;
    if let Some(session_id) = filled(options.session_id.as_deref())
        && options.resume
        && !place.is_some_and(CliPlace::is_ssh)
    {
        let sessions_directory = platform.dirname(&session_directory);
        seed_resumed_session_state(
            machine,
            &config_directory,
            session_id,
            &sessions_directory,
            place,
        );
    }
    Ok(Some(config_directory))
}

/// `buildMcpConfigArgs(options)`: writes the file, and answers with its path. Kept from the original: it takes a
/// missing `mcpServerEnabled` as off, where the other adapters take it as on.
fn write_mcp_config(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Result<Option<String>, io::Error> {
    let Some(connection) = options
        .mcp_connection()
        .filter(|_| options.mcp_server_enabled == Some(true))
    else {
        return Ok(None);
    };
    let (disk, platform) = (&*services.machine.disk, services.machine.platform);
    let events_path = filled(options.events_output_path.as_deref());
    let directory = platform.dirname(events_path.unwrap_or(&options.cwd));
    let input = McpServerInput {
        url: connection.url,
        token: connection.token,
        // Without a session folder there is no transport to hand on.
        place: options.place().filter(|_| events_path.is_some()),
        directory: &directory,
    };
    let server = kangentic_mcp_server(disk, platform, input)?;
    let path = platform.join(&[&directory, "copilot-mcp.json"]);
    disk.create_directories(&directory)?;
    disk.write(&path, js::stringify_pretty(&mcp_config(&server)).as_bytes())?;
    Ok(Some(path))
}

fn split_command_arguments(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current: Option<String> = None;
    let mut quote = None;
    let mut characters = command.chars().peekable();
    while let Some(character) = characters.next() {
        if let Some(end) = quote {
            if character == end {
                quote = None;
            } else {
                current.get_or_insert_default().push(character);
            }
            continue;
        }
        match character {
            '"' | '\'' => {
                quote = Some(character);
                current.get_or_insert_default();
            }
            '\\' if characters.peek().is_some_and(|next| *next != ' ') => {
                current.get_or_insert_default().extend(characters.next());
            }
            space if js::is_space(space) => tokens.extend(current.take()),
            other => current.get_or_insert_default().push(other),
        }
    }
    tokens.extend(current);
    tokens
}

/// `copilotModelFlagValue(command)`: the model a command names, before its prompt.
#[must_use]
pub fn copilot_model_flag_value(command: &str) -> Option<String> {
    let mut tokens = split_command_arguments(command).into_iter();
    let value = loop {
        let token = tokens.next()?;
        if token == "-p" || token == "-i" {
            return None;
        }
        if token == "--model" {
            break tokens.next()?;
        }
        if let Some(value) = token.strip_prefix("--model=") {
            break value.to_owned();
        }
    };
    filled(Some(js::trim(&value))).map(str::to_owned)
}
