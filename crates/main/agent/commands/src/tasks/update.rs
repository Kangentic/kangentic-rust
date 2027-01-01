//! `update_task`

use kangentic_db_repositories::NewAttachment;
use kangentic_shared_content::artifacts::task_artifacts::{
    ArtifactState, apply_artifact_changes, clean_artifact_name,
};
use kangentic_shared_content::board::task_description_limit::task_description_refusal;
use kangentic_shared_domain::git::pr_number_from_url;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{
    Number, OrUnknown, PlanApproval, Task, TaskArtifactChanges, TaskArtifactChangesRenameItem,
    TaskArtifactInput, TaskArtifactSource, TaskUpdateInput,
};
use kangentic_workflows::TaskOnBoard;
use serde_json::{Value, json};

use super::description::{edits_of, updated_description};
use super::{automations_disabled, forget_pull_request, resolve_link_state, task_named};
use crate::app::MovedSettings;
use crate::artifacts::artifact_params::{
    ArtifactRename, already_linked_notes, check_artifact_room, format_artifact_lines,
    parse_artifact_inputs, parse_artifact_renames, parse_artifact_urls, unknown_artifact_urls,
};
use crate::board::backlog::{TITLE_MAX_LENGTH, cut_text};
use crate::columns::profiles::resolve_profile_selector;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{count, is_truthy, number_of, to_text};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::background::start;
use crate::tasks::attachments::{add_attachments, attachments_of_call, requested_count};
use crate::tasks::label_and_priority::{
    checked_priority, keep_label_colors, label_list, priority_scale_of, split_label_entries,
};
use crate::tasks::task_edit_note::{
    DescriptionChange, TaskEditNoteInput, build_task_edit_note, edit_note_failed_reply,
    edit_note_reply,
};

/// Says of a refusal that nothing was changed.
fn or_unchanged<T>(result: Result<T>) -> Result<T> {
    result.map_err(|error| match error {
        CommandError::Declined(message) => {
            CommandError::Declined(format!("{message} The task was not updated."))
        }
        error => error,
    })
}

/// A text that `null` clears. `None` when the call does not name it.
fn clearable(params: Params<'_>, name: &str) -> Option<Option<String>> {
    match params.given(name)? {
        Value::Null => Some(None),
        Value::String(text) => Some(Some(text.clone())),
        _ => None,
    }
}

/// The new plan approval, where `null` leaves it to the column. `None` when the call does not name it.
fn plan_approval_of(params: Params<'_>) -> Result<Option<Option<PlanApproval>>> {
    match params.given("planApproval") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => match value.as_str().and_then(|text| text.parse().ok()) {
            Some(plan_approval) => Ok(Some(Some(plan_approval))),
            None => decline(refusals::plan_approval_value().english()),
        },
    }
}

/// The links a call adds, takes off and renames.
struct ArtifactEdits {
    add: Vec<TaskArtifactInput>,
    remove: Vec<String>,
    rename: Vec<ArtifactRename>,
}

impl ArtifactEdits {
    fn of(params: Params<'_>) -> Result<Self> {
        let add = parse_artifact_inputs(params.value("addArtifacts"), "addArtifacts");
        let add = or_unchanged(add)?.unwrap_or_default();
        let remove = parse_artifact_urls(params.value("removeArtifacts"), "removeArtifacts");
        let remove = or_unchanged(remove)?.unwrap_or_default();
        let rename = parse_artifact_renames(params.value("renameArtifacts"), "renameArtifacts");
        let rename = or_unchanged(rename)?.unwrap_or_default();
        Ok(Self {
            add,
            remove,
            rename,
        })
    }

    /// Declines links the task does not have, or has no room for.
    fn check(&self, task: &Task) -> Result<()> {
        check_links_known(task, "removeArtifacts", &self.remove)?;
        let renamed: Vec<String> = self
            .rename
            .iter()
            .map(|rename| rename.url.clone())
            .collect();
        check_links_known(task, "renameArtifacts", &renamed)?;
        if self.add.is_empty() {
            return Ok(());
        }
        or_unchanged(check_artifact_room(
            &task.artifacts,
            &self.add,
            &self.remove,
        ))
    }

    /// `None` when they leave the task's links as they are.
    fn changes_to(&self, task: &Task) -> Option<TaskArtifactChanges> {
        let rename = self
            .rename
            .iter()
            .map(|rename| TaskArtifactChangesRenameItem {
                url: rename.url.clone(),
                name: rename.name.clone(),
            });
        let changes = TaskArtifactChanges {
            add: (!self.add.is_empty()).then(|| self.add.clone()),
            source: Some(TaskArtifactSource::Agent.into()),
            remove: (!self.remove.is_empty()).then(|| self.remove.clone()),
            rename: (!self.rename.is_empty()).then(|| rename.collect()),
        };
        let state = ArtifactState {
            artifacts: task.artifacts.clone(),
            dismissed: Vec::new(),
        };
        apply_artifact_changes(&state, &changes, "")
            .changed
            .then_some(changes)
    }

    /// Of each rename that changed nothing.
    fn rename_notes(&self) -> Vec<String> {
        let notes = self.rename.iter().map(|rename| {
            let url = &rename.url;
            match clean_artifact_name(rename.name.as_deref()) {
                None => format!("- {url} already has no name."),
                Some(name) => format!("- {url} is already named \"{name}\"."),
            }
        });
        notes.collect()
    }
}

fn check_links_known(task: &Task, parameter: &str, urls: &[String]) -> Result<()> {
    let unknown = unknown_artifact_urls(&task.artifacts, urls);
    if unknown.is_empty() {
        return Ok(());
    }
    let links = if unknown.len() == 1 {
        "a link"
    } else {
        "links"
    };
    let held = format_artifact_lines(&task.artifacts);
    let held = if held.is_empty() {
        "It has no artifacts. ".to_owned()
    } else {
        format!("Its artifacts are:\n{}\n", held.join("\n"))
    };
    decline(format!(
        "{parameter} names {links} this task does not have: {}. {held}The task was not updated.",
        unknown.join(", ")
    ))
}

pub(crate) async fn update_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let prepared = attachments_of_call(params.given("attachments"), context).await;
    let title = params.value("title");
    let new_description = params.value("description").map(|text| to_text(Some(text)));
    let edits = edits_of(params.value("descriptionEdits"));
    let append = params.value("appendDescription").map(|text| {
        // `0` and `false` append nothing.
        let text = Some(text).filter(|text| is_truthy(text));
        text.map_or_else(String::new, |text| to_text(Some(text)))
    });
    let pr_url = params.value("prUrl").map(|url| to_text(Some(url)));
    let pr_number = params.value("prNumber");
    let labels = label_list(params.value("labels"))?.map(split_label_entries);
    let is_paused = automations_disabled(params.value("automationsDisabled"))?;
    let plan_approval = plan_approval_of(params)?;
    let artifacts = ArtifactEdits::of(params)?;
    tracing::info!(
        "[update_task] received args: descriptionLength {}, descriptionEditsCount {}, appendLength {}, labels {}",
        json!(new_description.as_deref().map(length)),
        json!(edits.as_ref().map(Vec::len)),
        json!(append.as_deref().map(length)),
        json!(labels.as_ref().map(|labels| &labels.names)),
    );
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    let task = {
        let database = context.database()?;
        task_named(&context.tasks(&database), task_id)?
    };
    if is_paused == Some(true)
        && let Some(refusal) = context
            .app
            .workflows
            .hold_refusal(&task, &context.project_id)
    {
        return or_unchanged(decline(refusal));
    }
    let priority = match params.value("priority") {
        None => None,
        priority => Some(or_unchanged(checked_priority(
            priority,
            &priority_scale_of(context),
        ))?),
    };

    let mut update = TaskUpdateInput::no_change(&task.id);
    update.title = title.map(|title| cut_text(Some(title), TITLE_MAX_LENGTH));
    if let Some(replacement) = &new_description {
        if let Some(refusal) = task_description_refusal(replacement, Some(&task.description)) {
            return decline(refusal);
        }
        update.description = Some(replacement.clone());
    } else if edits.is_some() || append.is_some() {
        let edits = edits.as_deref().unwrap_or_default();
        let text = updated_description(&task.description, edits, append.as_deref())?;
        update.description = Some(text).filter(|text| *text != task.description);
    }
    let description_changed = update.description.is_some();
    update.pr_url = pr_url.clone().map(Some);
    update.pr_number = match (pr_number, &pr_url) {
        (Some(number), _) => Some(Some(Number::new(number_of(number).unwrap_or(f64::NAN)))),
        (None, Some(url)) => Some(pr_number_from_url(url)),
        (None, None) => None,
    };
    let link_unchanged = keeps_pull_request(&task, &update);
    if (pr_url.is_some() || pr_number.is_some()) && !link_unchanged {
        forget_pull_request(&mut update);
    }
    update.agent = params.text("agent").map(|agent| Some(agent.to_owned()));
    update.priority = priority;
    update.labels = labels.as_ref().map(|labels| labels.names.clone());
    update.base_branch = params
        .text("baseBranch")
        .map(|branch| Some(branch.to_owned()));
    update.use_worktree = params
        .value("useWorktree")
        .map(|value| Some(Number::from(u32::from(is_truthy(value)))));
    update.model_override = clearable(params, "model");
    update.effort_override = clearable(params, "effort");
    update.permission_mode = clearable(params, "permissionMode")
        .map(|mode| mode.map(|mode| OrUnknown::from_text(&mode)));
    update.profile_id = match clearable(params, "profile") {
        Some(Some(selector)) => Some(Some(resolve_profile_selector(context, &selector)?)),
        cleared_or_missing => cleared_or_missing,
    };
    update.run_mode = params.text("runMode").map(OrUnknown::from_text);
    let clears_run_mode = params.given("runMode") == Some(&Value::Null);
    update.automations_disabled = is_paused;
    artifacts.check(&task)?;
    let artifact_notes = already_linked_notes(&task.artifacts, &artifacts.add, &artifacts.remove);
    update.artifact_changes = artifacts.changes_to(&task);
    let artifacts_changed = update.artifact_changes.is_some();
    let rename_notes = if artifacts_changed {
        Vec::new()
    } else {
        artifacts.rename_notes()
    };

    let approved = match plan_approval {
        None => None,
        Some(plan_approval) => Some(set_plan_approval(context, &task, plan_approval)?),
    };
    let plan_approval_changed = approved.is_some();
    let changes_row = clears_run_mode || update != TaskUpdateInput::no_change(&task.id);
    let changed = [
        ("title", update.title.is_some()),
        ("description", description_changed),
        ("prUrl", pr_url.is_some()),
        ("prNumber", pr_number.is_some()),
        ("agent", update.agent.is_some()),
        ("priority", update.priority.is_some()),
        ("labels", update.labels.is_some()),
        ("baseBranch", update.base_branch.is_some()),
        ("useWorktree", update.use_worktree.is_some()),
        ("model", update.model_override.is_some()),
        ("effort", update.effort_override.is_some()),
        ("permissionMode", update.permission_mode.is_some()),
        ("profile", update.profile_id.is_some()),
        ("runMode", clears_run_mode || update.run_mode.is_some()),
        ("automationsDisabled", update.automations_disabled.is_some()),
        ("planApproval", plan_approval_changed),
    ];
    let changed = changed.into_iter().filter(|(_, is_changed)| *is_changed);
    let mut changed_fields: Vec<&str> = changed.map(|(field, _)| field).collect();
    let links_pull_request = !link_unchanged && names_pull_request(&update);

    // The original writes the null, and the table refuses it. A profile or a setting of the task's own in the same
    // call decides the mode instead.
    if clears_run_mode && !decides_run_mode(&update) {
        return Err(CommandError::App(
            "NOT NULL constraint failed: tasks.run_mode".into(),
        ));
    }
    let (updated, added) = {
        let database = context.database()?;
        let tasks = context.tasks(&database);
        let mut updated = if changes_row {
            tasks.update(update)?
        } else {
            approved.unwrap_or_else(|| task.clone())
        };
        let added = prepared.as_ref().map(|prepared| {
            let attachments = context.attachments(&database);
            let add = |file: NewAttachment<'_>| {
                attachments.add(context.project_path(), &task.id, file)?;
                Ok(())
            };
            add_attachments(prepared, &context.app, "update_task", add)
        });
        if added.is_some() {
            updated = tasks.get_by_id(&task.id)?.unwrap_or(updated);
        }
        (updated, added.unwrap_or_default())
    };
    if !changes_row && added.added == 0 && !plan_approval_changed {
        let requested = requested_count(prepared.as_ref());
        if requested > 0 {
            return decline(format!(
                "Failed to attach any of the {requested} requested file(s); no other fields were updated.{}",
                added.note
            ));
        }
        let notes = [artifact_notes, rename_notes].concat();
        if notes.is_empty() {
            return decline("No fields provided to update");
        }
        return Ok(CommandResponse::message(format!(
            "Nothing to update for \"{}\":\n{}",
            task.title,
            notes.join("\n")
        )));
    }

    let changes = &context.app.task_changes;
    keep_label_colors(context, labels.unwrap_or_default().colors);
    changes.updated(&updated);
    let description = description_changed.then(|| match new_description {
        Some(_) => DescriptionChange {
            replaced: true,
            ..DescriptionChange::default()
        },
        None => DescriptionChange {
            replaced: false,
            edited_spans: edits
                .unwrap_or_default()
                .into_iter()
                .map(|edit| edit.replace)
                .collect(),
            appended: append,
        },
    });
    let edit_note = note_edit_by_another(context, &task, &updated, description, added.added)?;
    let run_settings_moved =
        updated.profile_id != task.profile_id || updated.run_mode != task.run_mode;
    let moved = MovedSettings {
        model: updated.model_override != task.model_override || run_settings_moved,
        effort: updated.effort_override != task.effort_override || run_settings_moved,
    };
    let settings_changed = moved.model || moved.effort;
    if settings_changed {
        changes.settings_changed(&updated, moved);
    }
    if links_pull_request {
        start(resolve_link_state(context.clone(), updated.id.clone()));
    }

    if added.added > 0 {
        changed_fields.push("attachments");
    }
    if artifacts_changed {
        changed_fields.push("artifacts");
    }
    let mut message = format!(
        "Updated {} for \"{}\".",
        changed_fields.join(", "),
        updated.title
    );
    if settings_changed && updated.session_id.as_ref().is_some_and(|id| !id.is_empty()) {
        message += " A running session restarts if it is not already on these settings, which ends its current turn. A queued session starts with them.";
    }
    message += &added.note;
    if !artifact_notes.is_empty() {
        message += &format!("\nAlready on the task:\n{}", artifact_notes.join("\n"));
    }
    if let Some(edit_note) = edit_note {
        message += &format!("\n{edit_note}");
    }
    let mut data = json!({
        "id": updated.id,
        "displayId": updated.display_id,
        "title": updated.title,
        "description": updated.description,
        "prUrl": updated.pr_url,
        "prNumber": updated.pr_number,
        "agent": updated.agent,
        "priority": updated.priority,
        "labels": updated.labels,
        "baseBranch": updated.base_branch,
        "useWorktree": updated.use_worktree,
        "modelOverride": updated.model_override,
        "effortOverride": updated.effort_override,
        "permissionMode": updated.permission_mode,
        "profileId": updated.profile_id,
        "runMode": updated.run_mode,
        "automationsDisabled": updated.automations_disabled,
    });
    if plan_approval_changed {
        data["planApproval"] = json!(updated.plan_approval);
    }
    // The original leaves the counts out for `null` only, not when the argument is missing.
    if params.given("attachments") != Some(&Value::Null) || prepared.is_some() {
        data["attachmentCount"] = json!(updated.attachment_count);
        data["attachmentsAdded"] = json!(count(added.added));
    }
    if !artifacts.add.is_empty() || !artifacts.remove.is_empty() {
        data["artifacts"] = json!(updated.artifacts);
    }
    Ok(CommandResponse::told(message, data))
}

fn decides_run_mode(update: &TaskUpdateInput) -> bool {
    let sets = |setting: &Option<Option<String>>| matches!(setting, Some(Some(_)));
    sets(&update.profile_id)
        || sets(&update.model_override)
        || sets(&update.effort_override)
        || matches!(update.permission_mode, Some(Some(_)))
}

/// Whether the update names the pull request that is linked, whose state is known.
fn keeps_pull_request(task: &Task, update: &TaskUpdateInput) -> bool {
    let same_url = update
        .pr_url
        .as_ref()
        .is_some_and(|url| *url == task.pr_url);
    let same_number = match update.pr_number {
        Some(Some(number)) => Some(number) == task.pr_number,
        _ => false,
    };
    same_url && same_number && task.pr_state.is_some()
}

fn names_pull_request(update: &TaskUpdateInput) -> bool {
    let url = update.pr_url.as_ref().and_then(Option::as_deref);
    let number = update.pr_number.flatten();
    url.is_some_and(|url| !trim(url).is_empty())
        || number.is_some_and(|number| number.get().is_finite())
}

fn set_plan_approval(
    context: &CommandContext,
    task: &Task,
    plan_approval: Option<PlanApproval>,
) -> Result<Task> {
    let Some(workflow_id) = task.workflow_id.as_deref().filter(|id| !id.is_empty()) else {
        let label = format!("#{}", task.display_id);
        return or_unchanged(decline(refusals::not_in_workflow(&label).english()));
    };
    let home_project_id = task
        .workflow_project_id
        .as_ref()
        .unwrap_or(&context.project_id);
    let on_board = TaskOnBoard {
        project_id: &context.project_id,
        task_id: &task.id,
    };
    let workflows = &context.app.workflows;
    let set = workflows.set_plan_approval(home_project_id, workflow_id, on_board, plan_approval);
    set.or_else(|error| or_unchanged(decline(error.to_string())))
}

/// `notifyTaskAgentOfOthersEdit`: tells the task's agent what another agent changed. What to tell that one.
fn note_edit_by_another(
    context: &CommandContext,
    before: &Task,
    updated: &Task,
    description: Option<DescriptionChange>,
    attachments_added: usize,
) -> Result<Option<String>> {
    let caller = &context.caller;
    let is_silent = description.is_none() && attachments_added == 0;
    if is_silent || !caller.is_agent || caller.task_id.as_ref() == Some(&before.id) {
        return Ok(None);
    }
    let editor = match caller.task_id.as_deref().filter(|id| !id.is_empty()) {
        None => None,
        Some(id) => context.tasks(&*context.database()?).get_by_id(id)?,
    };
    let note = build_task_edit_note(&TaskEditNoteInput {
        display_id: updated.display_id,
        description,
        attachments_added,
        editor_task_display_id: editor.map(|editor| editor.display_id),
    });
    let told = || -> Result<Option<String>> {
        let state = context.app.agents.note_edit(updated, &note)?;
        let database = context.database()?;
        let column = context
            .swimlanes(&database)
            .get_by_id(&updated.swimlane_id)?;
        let column = column.map_or_else(|| "its column".to_owned(), |column| column.name);
        Ok(edit_note_reply(state, &column))
    };
    Ok(told().unwrap_or_else(|error| {
        let reports = &context.app.reports;
        reports.report(&error, "update_task", Some("edit_note"), true);
        Some(edit_note_failed_reply(updated.display_id))
    }))
}
