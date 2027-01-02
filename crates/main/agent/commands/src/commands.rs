//! The commands by name: `index.ts`.

use serde_json::{Map, Value};

use crate::artifacts::design_guide;
use crate::board::{backlog, board_stats, inventory, prompts, query_db, search};
use crate::columns::{column_detail, profiles};
use crate::context::CommandContext;
use crate::error::{CommandError, Result};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::{
    accounts, activity_intervals, dev_ports, handoffs, session_files, transcripts, usage,
};
use crate::tasks::task_report;
use crate::{artifacts, automations, columns, sessions, tasks, workflows};

/// Every command, in the original's order.
pub const COMMANDS: &[&str] = &[
    "create_task",
    "update_task",
    "delete_task",
    "move_task",
    "reorder_tasks",
    "link_pr",
    "link_issue",
    "remove_attachment",
    "update_column",
    "create_column",
    "delete_column",
    "list_columns",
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
    "list_tasks",
    "search_tasks",
    "find_task",
    "get_task_report",
    "get_current_task",
    "get_task_stats",
    "get_usage_stats",
    "board_summary",
    "list_sessions",
    "get_session_history",
    "get_column_detail",
    "list_backlog",
    "create_backlog_task",
    "promote_backlog",
    "update_backlog_item",
    "delete_backlog_item",
    "get_handoff_context",
    "get_transcript",
    "query_db",
    "get_session_files",
    "get_session_events",
    "get_activity_intervals",
    "reserve_dev_ports",
    "check_dev_ports",
    "switch_account",
    "list_workflows",
    "get_workflow",
    "save_workflow",
    "start_workflow",
    "pause_workflow",
    "resume_workflow",
    "rename_workflow",
    "add_workflow_task",
    "link_workflow_tasks",
    "unlink_workflow_tasks",
    "set_task_route",
    "remove_from_workflow",
    "send_workflow_task_to_todo",
    "request_project_access",
    "delete_workflow",
    "artifact_save",
    "artifact_original",
    "artifact_kit",
    "artifact_list",
    "artifact_read",
    "artifact_picture",
    "artifact_rename",
    "artifact_delete",
    "artifact_open",
    "artifact_notes",
    "design_guide",
];

/// The commands after which the board's file is written. What a pull brought to it is taken over before they look at the board.
/// The prompts have a list of their own in that file, which is read and written in one go.
const WRITES_BOARD_FILE: &[&str] = &[
    "update_column",
    "create_column",
    "delete_column",
    "set_automations",
    "create_board_profile",
    "update_board_profile",
    "delete_board_profile",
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
    if WRITES_BOARD_FILE.contains(&command)
        && let Err(error) = context.app.settings.catch_up_with_files().await
    {
        return Some(Err(error));
    }
    Some(match command {
        "create_task" => tasks::create_task(params, context).await,
        "update_task" => tasks::update_task(params, context).await,
        "delete_task" => tasks::delete_task(params, context).await,
        "move_task" => tasks::move_task(params, context).await,
        "reorder_tasks" => tasks::reorder_tasks(params, context),
        "link_pr" => tasks::link_pr(params, context).await,
        "link_issue" => tasks::link_issue(params, context).await,
        "remove_attachment" => tasks::remove_attachment(params, context),
        "list_backlog" => backlog::list_backlog(params, context),
        "create_backlog_task" => backlog::create_backlog_task(params, context).await,
        "promote_backlog" => backlog::promote_backlog(params, context),
        "update_backlog_item" => backlog::update_backlog_item(params, context).await,
        "delete_backlog_item" => backlog::delete_backlog_item(params, context),
        "list_columns" => inventory::list_columns(params, context),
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
        "list_board_profiles" => profiles::list_board_profiles(params, context),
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
        "get_task_report" => task_report::get_task_report(params, context).await,
        "get_task_stats" => board_stats::get_task_stats(params, context).await,
        "get_usage_stats" => usage::get_usage_stats(params, context).await,
        "board_summary" => board_stats::board_summary(params, context).await,
        "list_sessions" => sessions::list_sessions(params, context),
        "get_session_history" => sessions::get_session_history(params, context).await,
        "get_column_detail" => column_detail::get_column_detail(params, context),
        "get_transcript" => transcripts::get_transcript(params, context).await,
        "query_db" => query_db::query_db(params, context),
        "get_session_files" => session_files::get_session_files(params, context).await,
        "get_session_events" => session_files::get_session_events(params, context).await,
        "artifact_save" => artifacts::save_artifact(params, context).await,
        "artifact_original" => artifacts::save_original(params, context).await,
        "artifact_kit" => artifacts::take_kit(params, context).await,
        "artifact_list" => artifacts::list_artifacts(params, context).await,
        "artifact_read" => artifacts::read_artifact(params, context).await,
        "artifact_picture" => artifacts::take_picture(params, context).await,
        "artifact_rename" => artifacts::rename_artifact(params, context).await,
        "artifact_delete" => artifacts::delete_artifact(params, context).await,
        "artifact_open" => artifacts::open_artifact(params, context).await,
        "artifact_notes" => artifacts::relay_notes(params, context).await,
        "design_guide" => design_guide::design_guide(params, context).await,
        _ => Ok(workflows::answer(command, params, context).await?),
    })
}
