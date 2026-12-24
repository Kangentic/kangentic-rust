//! The commands by name: `index.ts`.

use serde_json::{Map, Value};

use crate::context::CommandContext;
use crate::error::{CommandError, Result};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::{
    accounts, activity_intervals, automations, columns, dev_ports, handoffs, inventory, profiles, prompts,
    search,
};

/// Every command, in the original's order.
pub const COMMANDS: &[&str] = &[
    "list_columns",
    "list_tasks",
    "search_tasks",
    "find_task",
    "get_current_task",
    "update_column",
    "create_column",
    "delete_column",
    "list_automations",
    "set_automations",
    "get_automation_runs",
    "run_automation",
    "list_board_profiles",
    "create_board_profile",
    "update_board_profile",
    "delete_board_profile",
    "list_prompts",
    "create_prompt",
    "update_prompt",
    "delete_prompt",
    "get_activity_intervals",
    "get_handoff_context",
    "reserve_dev_ports",
    "check_dev_ports",
    "switch_account",
];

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
        "search_tasks" => search::search_tasks(params, context),
        "find_task" => search::find_task(params, context).await,
        "get_current_task" => search::get_current_task(params, context).await,
        "update_column" => columns::update_column(params, context),
        "create_column" => columns::create_column(params, context),
        "delete_column" => columns::delete_column(params, context),
        "list_automations" => automations::list_automations(params, context),
        "set_automations" => automations::set_automations(params, context),
        "get_automation_runs" => automations::get_automation_runs(params, context),
        "run_automation" => automations::run_automation(params, context).await,
        "list_board_profiles" => profiles::list_board_profiles(context),
        "create_board_profile" => profiles::create_board_profile(params, context),
        "update_board_profile" => profiles::update_board_profile(params, context),
        "delete_board_profile" => profiles::delete_board_profile(params, context),
        "list_prompts" => prompts::list_prompts(context),
        "create_prompt" => prompts::create_prompt(params, context),
        "update_prompt" => prompts::update_prompt(params, context),
        "delete_prompt" => prompts::delete_prompt(params, context),
        "get_activity_intervals" => activity_intervals::get_activity_intervals(params, context),
        "get_handoff_context" => handoffs::get_handoff_context(params, context),
        "reserve_dev_ports" => dev_ports::reserve_ports(params, context).await,
        "check_dev_ports" => dev_ports::check_ports(params, context).await,
        "switch_account" => accounts::switch_account(params, context).await,
        _ => return None,
    })
}
