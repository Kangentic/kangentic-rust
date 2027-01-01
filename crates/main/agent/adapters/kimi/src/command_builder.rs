//! The command that starts Kimi.

use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_shared_domain::js;
use kangentic_shared_types::PermissionMode;

use super::mcp_config::{KimiMcpError, kimi_kangentic_mcp_entry, write_kimi_project_mcp_config};
use crate::text::filled;
use crate::{AgentServices, SpawnCommandOptions};

/// `kimiPermissionFlags(mode)`
#[must_use]
pub const fn kimi_permission_flags(mode: PermissionMode) -> &'static [&'static str] {
    match mode {
        PermissionMode::Plan => &["--plan"],
        PermissionMode::Auto => &["--yolo"],
        PermissionMode::BypassPermissions => &["--auto"],
        PermissionMode::Default | PermissionMode::AcceptEdits | PermissionMode::DontAsk => &[],
    }
}

/// `buildKimiCommand(options)`, without its `--continue`, which no caller asks for. Writes the project's MCP file
/// as well.
pub(super) fn build_kimi_command(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Result<String, KimiMcpError> {
    let platform = services.machine.platform;
    let quoted = |argument: &str| quote_arg(argument, options.shell.as_deref(), platform);
    let there = options.cli_target.as_ref().map(CliTarget::linux_cli_path);
    let mut parts = vec![quoted(there.unwrap_or(&options.agent_path))];
    if let Some(session_id) = filled(options.session_id.as_deref()) {
        parts.extend(["--session".to_owned(), quoted(session_id)]);
    }
    let flags = kimi_permission_flags(options.permission_mode).iter();
    parts.extend(flags.map(|flag| (*flag).to_owned()));
    if let Some(model) = filled(options.model.as_deref().map(js::trim)) {
        parts.extend(["--model".to_owned(), quoted(model)]);
    }
    write_mcp_config(services, options)?;
    Ok(parts.join(" "))
}

fn write_mcp_config(
    services: &AgentServices,
    options: &SpawnCommandOptions,
) -> Result<(), KimiMcpError> {
    if options.mcp_connection().is_none() {
        return Ok(());
    }
    let Some(status_path) = filled(options.status_output_path.as_deref()) else {
        tracing::warn!(
            "[kimi command-builder] mcpServerEnabled is true but statusOutputPath is missing - skipping MCP config wiring"
        );
        return Ok(());
    };
    let (disk, platform) = (&*services.machine.disk, services.machine.platform);
    let relay = kimi_kangentic_mcp_entry(
        disk,
        platform,
        &services.hook,
        options.place(),
        &options.cwd,
        &platform.dirname(status_path),
    )?;
    write_kimi_project_mcp_config(disk, platform, &options.cwd, &relay)?;
    Ok(())
}
