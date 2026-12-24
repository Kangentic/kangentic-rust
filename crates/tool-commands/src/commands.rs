//! The commands by name: `index.ts`.

use serde_json::{Map, Value};

use crate::context::CommandContext;
use crate::error::{CommandError, Result};
use crate::inventory;
use crate::params::Params;
use crate::response::CommandResponse;

/// Every command, in the original's order.
pub const COMMANDS: &[&str] = &["list_columns", "list_tasks"];

/// Runs a command. `None` when there is none with this name.
///
/// # Errors
/// When it failed. A command that says no answers with `success: false` instead.
pub async fn run(
    command: &str,
    params: &Map<String, Value>,
    context: &CommandContext,
) -> Option<std::result::Result<CommandResponse, CommandError>> {
    Some(match answer(command, Params(params), context).await? {
        Err(CommandError::Declined(message)) => Ok(CommandResponse::declined(message)),
        answer => answer,
    })
}

async fn answer(
    command: &str,
    params: Params<'_>,
    context: &CommandContext,
) -> Option<Result<CommandResponse>> {
    Some(match command {
        "list_columns" => inventory::list_columns(context),
        "list_tasks" => inventory::list_tasks(params, context),
        _ => return None,
    })
}
