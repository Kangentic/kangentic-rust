//! `create_task`

use kangentic_db_repositories::NewAttachment;
use kangentic_shared_content::board::task_description_limit::{
    TASK_DESCRIPTION_MAX_LENGTH, task_description_refusal,
};
use kangentic_shared_domain::git::pr_number_from_url;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::{Number, OrUnknown, TaskArtifactSource, TaskUpdateInput};
use serde_json::{Value, json};

use super::{automations_disabled, new_task, resolve_link_state};
use crate::app::BranchReadError;
use crate::artifacts::artifact_params::parse_artifact_inputs;
use crate::board::backlog::{
    BACKLOG_DESCRIPTION_MAX_LENGTH, TITLE_MAX_LENGTH, create_backlog_task, cut_text,
};
use crate::board_resolver::board_to_change;
use crate::columns::column_resolver::ColumnChoice;
use crate::columns::profiles::resolve_profile_selector;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::{number_of, to_text};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::background::start;
use crate::tasks::attachments::{add_attachments, attachments_of_call};
use crate::tasks::label_and_priority::{
    checked_priority, keep_label_colors, label_list, priority_scale_of, split_label_entries,
};

/// `describeBranchConflict`: declines a branch that is checked out somewhere. What to say when a host could not
/// be asked.
async fn check_branch(context: &CommandContext, branch: &str) -> Result<String> {
    let holding = context
        .app
        .branches
        .checked_out_at(context.project_path(), branch);
    match holding.await {
        Ok(None) => Ok(String::new()),
        Ok(Some(path)) if path.is_empty() => Ok(String::new()),
        Ok(Some(path)) => decline(format!(
            "Cannot create this task: branch '{branch}' is already checked out at {path}. Git allows a branch in only one working tree at a time, so this task's worktree could not be created and its agent would never start. No task was created. Retrying this same call will fail identically: if you can free that branch, check out a different branch in {path} and re-run, otherwise stop and tell the user that {path} is holding '{branch}' and has to move off it before this task can run. Use a different branchName only if this task's work is not actually on that branch."
        )),
        Err(error) => {
            tracing::warn!(
                "[create_task] Could not check whether branch \"{branch}\" is in use: {error}"
            );
            Ok(match error {
                BranchReadError::HostUnavailable(reason) => {
                    format!(
                        " Branch '{branch}' was not checked against the host's worktrees: {reason}"
                    )
                }
                BranchReadError::Failed(_) => String::new(),
            })
        }
    }
}

pub(crate) async fn create_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let title = cut_text(params.value("title"), TITLE_MAX_LENGTH);
    let description = params
        .value("description")
        .map_or_else(String::new, |description| to_text(Some(description)));
    let column_name = params.filled("column");
    let raw_labels = params.value("labels");
    let labels = label_list(raw_labels)?.unwrap_or_default();
    let filled = |name: &str| params.filled(name).map(str::to_owned);
    let is_paused = automations_disabled(params.value("automationsDisabled"))?;
    let artifacts = parse_artifact_inputs(params.value("artifacts"), "artifacts")?;
    let description_length = length(&description);
    tracing::info!(
        "[create_task] received args: descriptionLength {description_length}, labels {}",
        json!(raw_labels)
    );
    if trim(&title).is_empty() {
        return decline("Task title is required");
    }
    if column_name.is_some_and(|name| trim(name).to_lowercase() == "backlog") {
        if description_length > BACKLOG_DESCRIPTION_MAX_LENGTH {
            return decline(format!(
                "Backlog item description is {description_length} characters, over the {BACKLOG_DESCRIPTION_MAX_LENGTH} character limit for backlog items (board tasks allow up to {TASK_DESCRIPTION_MAX_LENGTH})."
            ));
        }
        return create_backlog_task(params, context).await;
    }
    // First, before anything is compared with a column or asked of a host.
    let on_board = board_to_change(params.value("board"), context, "No task was created.")?;
    if let Some(refusal) = task_description_refusal(&description, None) {
        return decline(refusal);
    }
    let labels = split_label_entries(labels);
    let priority = match params.value("priority") {
        None => None,
        priority => Some(checked_priority(priority, &priority_scale_of(context))?),
    };
    let profile_id = match params.filled("profile") {
        None => None,
        Some(selector) => Some(resolve_profile_selector(context, selector)?),
    };
    let branch_name = params.filled("branchName");
    let branch_note = match branch_name {
        None => String::new(),
        Some(branch) => check_branch(context, branch).await?,
    };
    let choice = ColumnChoice {
        refuse_done: Some("a task cannot be created there"),
        ..ColumnChoice::default()
    };
    let column = {
        let database = context.database()?;
        let board_id = &on_board.board.id;
        let found = context.column(&database, board_id, column_name, choice)?;
        found.swimlane
    };
    let prepared = attachments_of_call(params.given("attachments"), context).await;

    let mut input = new_task(title, description, column.id.clone());
    input.base_branch = filled("baseBranch");
    input.use_worktree = params
        .value("useWorktree")
        .and_then(Value::as_bool)
        .map(Some);
    input.custom_branch_name = branch_name.map(str::to_owned);
    input.labels = Some(labels.names).filter(|names| !names.is_empty());
    input.priority = priority;
    input.agent_override = filled("agentOverride").map(Some);
    input.model_override = filled("modelOverride").map(Some);
    input.effort_override = filled("effortOverride").map(Some);
    input.permission_mode = params
        .filled("permissionMode")
        .map(|mode| Some(OrUnknown::from_text(mode)));
    input.auto_command = filled("autoCommand").map(Some);
    input.profile_id = profile_id.map(Some);
    input.run_mode = params.filled("runMode").map(OrUnknown::from_text);
    input.automations_disabled = is_paused.filter(|is_paused| *is_paused);
    if let Some(artifacts) = artifacts.filter(|artifacts| !artifacts.is_empty()) {
        input.artifacts = Some(artifacts);
        input.artifact_source = Some(TaskArtifactSource::Agent.into());
    }
    let pr_url = params.value("prUrl").map(|url| to_text(Some(url)));
    let pr_number = match params.value("prNumber") {
        Some(number) => Some(Number::new(number_of(number).unwrap_or(f64::NAN))),
        None => pr_url.as_deref().and_then(pr_number_from_url),
    };
    let links_pull_request = pr_url.as_deref().is_some_and(|url| !trim(url).is_empty())
        || pr_number.is_some_and(|number| number.get().is_finite());

    let (task, attachment_note) = {
        let database = context.database()?;
        let tasks = context.tasks(&database);
        let mut task = tasks.create(input)?;
        if pr_url.is_some() || pr_number.is_some() {
            let mut update = TaskUpdateInput::no_change(&task.id);
            update.pr_url = pr_url.map(Some);
            update.pr_number = pr_number.map(Some);
            task = tasks.update(update)?;
        }
        let note = prepared.map(|prepared| {
            let attachments = context.attachments(&database);
            let add = |file: NewAttachment<'_>| {
                attachments.add(context.project_path(), &task.id, file)?;
                Ok(())
            };
            add_attachments(&prepared, &context.app, "create_task", add).note
        });
        (task, note.unwrap_or_default())
    };
    let changes = &context.app.task_changes;
    keep_label_colors(context, labels.colors);
    changes.created(&task, &column.name, &column.id);
    if links_pull_request {
        start(resolve_link_state(context.clone(), task.id.clone()));
    }

    let mut data = json!({
        "taskId": task.id,
        "displayId": task.display_id,
        "title": task.title,
        "column": column.name,
    });
    if let Some(board) = on_board.name() {
        data["board"] = json!(board);
    }
    data["automationsDisabled"] = json!(task.automations_disabled);
    let mut message = format!(
        "Created task \"{}\" in {} column{} (#{}, id: {})",
        task.title,
        column.name,
        on_board.note(),
        task.display_id,
        task.id
    );
    if task.automations_disabled {
        message += ". Its column automations are paused.";
    }
    if !task.artifacts.is_empty() {
        data["artifacts"] = json!(task.artifacts);
        let noun = if task.artifacts.len() == 1 {
            "artifact"
        } else {
            "artifacts"
        };
        // The original starts this with a period too, so a paused task reads "are paused.. It has".
        message += &format!(". It has {} {noun}.", task.artifacts.len());
    }
    message += &branch_note;
    message += &attachment_note;
    Ok(CommandResponse::told(message, data))
}
