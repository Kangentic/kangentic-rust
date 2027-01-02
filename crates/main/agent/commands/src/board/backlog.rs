//! The backlog: `backlog-commands.ts`.

use kangentic_db_repositories::{NewAttachment, attachment_from_bytes};
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::{
    BacklogAttachment, BacklogTask, BacklogTaskCreateInput, BacklogTaskUpdateInput, Number,
    Swimlane, Task,
};
use serde_json::{Value, json};

use crate::board_resolver::board_to_change;
use crate::columns::column_resolver::ColumnChoice;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{count, cut, rewritten, to_text};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::background::start;
use crate::tasks::attachments::{add_attachments, attachments_of_call, requested_count};
use crate::tasks::label_and_priority::{
    checked_priority, keep_label_colors, label_list, priority_name, priority_scale_of,
    split_label_entries,
};
use crate::tasks::{new_task, resolve_link_state};

/// How long the description of a backlog item may be. A longer one is cut.
pub(crate) const BACKLOG_DESCRIPTION_MAX_LENGTH: usize = 10_000;
pub(crate) const TITLE_MAX_LENGTH: usize = 200;

/// `String(value ?? '').slice(0, units)`
pub(crate) fn cut_text(value: Option<&Value>, units: usize) -> String {
    value.map_or_else(String::new, |value| cut(&to_text(Some(value)), units))
}

pub(crate) fn list_backlog(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let query = params.filled("query").map(str::to_lowercase);
    let mut items = context.backlog(&*context.database()?).list()?;
    if let Some(priority) = params.value("priority") {
        items.retain(|item| priority.as_f64() == Some(item.priority.get()));
    }
    if let Some(query) = &query {
        items.retain(|item| {
            let mut texts = [&item.title, &item.description]
                .into_iter()
                .chain(&item.labels);
            texts.any(|text| text.to_lowercase().contains(query))
        });
    }
    if items.is_empty() {
        let filter = query.map_or_else(String::new, |query| format!(" matching \"{query}\""));
        return Ok(CommandResponse::told(
            format!("No backlog tasks found{filter}."),
            json!([]),
        ));
    }
    let scale = priority_scale_of(context);
    let lines = items.iter().map(|item| {
        let labels = if item.labels.is_empty() {
            String::new()
        } else {
            format!(" [{}]", item.labels.join(", "))
        };
        let priority = priority_name(item.priority, &scale);
        format!("- {} ({priority}){labels} (id: {})", item.title, item.id)
    });
    let lines: Vec<String> = lines.collect();
    let data = items.iter().map(|item| {
        json!({
            "id": item.id,
            "title": item.title,
            "description": item.description,
            "priority": item.priority,
            "priorityLabel": priority_name(item.priority, &scale),
            "labels": item.labels,
            "createdAt": item.created_at,
        })
    });
    Ok(CommandResponse::told(
        format!("{} backlog task(s):\n{}", items.len(), lines.join("\n")),
        data.collect(),
    ))
}

pub(crate) async fn create_backlog_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let prepared = attachments_of_call(params.given("attachments"), context).await;
    let title = cut_text(params.value("title"), TITLE_MAX_LENGTH);
    let description = cut_text(params.value("description"), BACKLOG_DESCRIPTION_MAX_LENGTH);
    let raw_labels = params.value("labels");
    tracing::info!(
        "[create_backlog_task] received args: descriptionLength {}, labels {}",
        length(&description),
        json!(raw_labels)
    );
    let labels = split_label_entries(label_list(raw_labels)?.unwrap_or_default());
    if trim(&title).is_empty() {
        return decline("Title is required");
    }
    let scale = priority_scale_of(context);
    let priority = match params.value("priority") {
        None => Number::ZERO,
        priority => checked_priority(priority, &scale)?,
    };
    let (item, note) = {
        let database = context.database()?;
        let item = context.backlog(&database).create(
            BacklogTaskCreateInput {
                title,
                description: Some(description),
                priority: Some(priority),
                labels: Some(labels.names),
                assignee: None,
                item_type: None,
                due_date: None,
                external_id: None,
                external_source: None,
                external_url: None,
                external_repository: None,
                sync_status: None,
                external_metadata: None,
                pending_attachments: None,
                issue_links: None,
            },
            &context.app.settings.issue_link_servers(),
        )?;
        let note = prepared.map(|prepared| {
            let attachments = context.backlog_attachments(&database);
            let add = |file: NewAttachment<'_>| {
                attachments.add(context.project_path(), &item.id, file)?;
                Ok(())
            };
            add_attachments(&prepared, &context.app, "create_backlog_task", add).note
        });
        (item, note.unwrap_or_default())
    };
    let changes = &context.app.task_changes;
    keep_label_colors(context, labels.colors);
    changes.backlog_changed();
    let priority = priority_name(item.priority, &scale);
    Ok(CommandResponse::told(
        format!(
            "Created backlog task \"{}\" (priority: {priority}, id: {}){note}",
            item.title, item.id
        ),
        json!({ "id": item.id, "title": item.title, "priority": priority, "labels": item.labels }),
    ))
}

fn not_found<T>(item_id: &str) -> Result<T> {
    decline(format!(
        "Backlog item \"{item_id}\" not found. If you remember this ID from before a backlog -> board promotion, the new task has a different UUID - search for it by title with kangentic_search_tasks or kangentic_find_task."
    ))
}

pub(crate) async fn update_backlog_item(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let prepared = attachments_of_call(params.given("attachments"), context).await;
    let raw_labels = params.value("labels");
    let labels = label_list(raw_labels)?.map(split_label_entries);
    let description = params.value("description");
    let description_length = description.and_then(Value::as_str).map(length);
    tracing::info!(
        "[update_backlog_item] received args: descriptionLength {}, labels {}",
        json!(description_length),
        json!(raw_labels)
    );
    let Some(item_id) = params.id("itemId") else {
        return decline("itemId is required");
    };
    let scale = priority_scale_of(context);
    let priority = match params.value("priority") {
        None => None,
        priority => Some(checked_priority(priority, &scale)?),
    };
    let (updated, changed_fields, added, note) = {
        let database = context.database()?;
        let backlog = context.backlog(&database);
        let Some(existing) = backlog.get_by_id(&item_id)? else {
            return not_found(&item_id);
        };
        let title = params
            .value("title")
            .map(|title| cut_text(Some(title), TITLE_MAX_LENGTH));
        let description = description
            .map(|description| cut_text(Some(description), BACKLOG_DESCRIPTION_MAX_LENGTH));
        let changed = [
            ("title", title.is_some()),
            ("description", description.is_some()),
            ("priority", priority.is_some()),
            ("labels", labels.is_some()),
        ];
        let changed = changed.into_iter().filter(|(_, is_changed)| *is_changed);
        let mut changed_fields: Vec<&str> = changed.map(|(field, _)| field).collect();
        let changes_row = !changed_fields.is_empty();
        let added = prepared.as_ref().map(|prepared| {
            let attachments = context.backlog_attachments(&database);
            let add = |file: NewAttachment<'_>| {
                attachments.add(context.project_path(), &existing.id, file)?;
                Ok(())
            };
            add_attachments(prepared, &context.app, "update_backlog_item", add)
        });
        let added = added.unwrap_or_default();
        if added.added > 0 {
            changed_fields.push("attachments");
        }
        if changed_fields.is_empty() {
            return match requested_count(prepared.as_ref()) {
                0 => decline("No fields provided to update"),
                requested => decline(format!(
                    "Failed to attach any of the {requested} requested file(s); no other fields were updated.{}",
                    added.note
                )),
            };
        }
        let updated = if changes_row {
            backlog.update(BacklogTaskUpdateInput {
                id: existing.id,
                title,
                description,
                priority,
                labels: labels.as_ref().map(|labels| labels.names.clone()),
                pending_attachments: None,
            })?
        } else {
            backlog.get_by_id(&existing.id)?.unwrap_or(existing)
        };
        (updated, changed_fields, added.added, added.note)
    };
    let changes = &context.app.task_changes;
    keep_label_colors(context, labels.unwrap_or_default().colors);
    changes.backlog_changed();
    let mut data = json!({
        "id": updated.id,
        "title": updated.title,
        "description": updated.description,
        "priority": updated.priority,
        "priorityLabel": priority_name(updated.priority, &scale),
        "labels": updated.labels,
    });
    if params.value("attachments").is_some() || prepared.is_some() {
        data["attachmentCount"] = json!(updated.attachment_count);
        data["attachmentsAdded"] = json!(count(added));
    }
    Ok(CommandResponse::told(
        format!(
            "Updated {} for \"{}\".{note}",
            changed_fields.join(", "),
            updated.title
        ),
        data,
    ))
}

pub(crate) fn delete_backlog_item(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(item_id) = params.id("itemId") else {
        return decline("itemId is required");
    };
    let item = {
        let database = context.database()?;
        let backlog = context.backlog(&database);
        let Some(item) = backlog.get_by_id(&item_id)? else {
            return not_found(&item_id);
        };
        context
            .backlog_attachments(&database)
            .delete_by_task_id(&item.id)?;
        backlog.delete(&item.id)?;
        item
    };
    context.app.task_changes.backlog_changed();
    Ok(CommandResponse::told(
        format!("Deleted backlog item \"{}\".", item.title),
        json!({ "id": item.id, "title": item.title }),
    ))
}

pub(crate) fn promote_backlog(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let ids = params
        .given("itemIds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    // The original looks for a number and for null too, and finds nothing. SQLite's library throws for the others.
    let ids: Vec<&Value> = ids
        .filter(|id| id.is_string() || id.is_number() || id.is_null())
        .collect();
    if ids.is_empty() {
        return decline("At least one backlog task ID is required");
    }
    let choice = ColumnChoice {
        refuse_done: Some("a backlog item cannot be promoted straight there"),
        ..ColumnChoice::default()
    };
    let on_board = board_to_change(params.value("board"), context, "Nothing left the backlog.")?;
    let column = {
        let database = context.database()?;
        let board_id = &on_board.board.id;
        let found = context.column(&database, board_id, params.text("column"), choice)?;
        found.swimlane
    };
    let mut promoted: Vec<Task> = Vec::new();
    let mut not_found: Vec<Value> = Vec::new();
    for id in ids {
        let found = match id.as_str() {
            Some(id) => promote(id, &column, context)?,
            None => None,
        };
        let Some((item, task)) = found else {
            not_found.push(rewritten(id));
            continue;
        };
        context
            .app
            .task_changes
            .created(&task, &column.name, &column.id);
        if let Some(external_url) = item.external_url.filter(|url| !url.is_empty()) {
            start(link_pull_request(
                context.clone(),
                task.id.clone(),
                external_url,
            ));
        }
        promoted.push(task);
    }
    context.app.task_changes.backlog_changed();
    if promoted.is_empty() {
        return decline(
            "No backlog tasks found for the provided IDs. If you remember an ID from before a previous promotion, the new task has a different UUID - search for the current ID with kangentic_search_tasks.",
        );
    }
    let lines = promoted
        .iter()
        .map(|task| format!("- \"{}\" (task id: {})", task.title, task.id));
    let lines: Vec<String> = lines.collect();
    let mut message = format!(
        "Moved {} item(s) to {}{}:\n{}",
        promoted.len(),
        column.name,
        on_board.note(),
        lines.join("\n")
    );
    if !not_found.is_empty() {
        let ids = not_found.iter().map(|id| match id {
            Value::Null => String::new(),
            id => to_text(Some(id)),
        });
        message += &format!("\n\nNot found: {}", ids.collect::<Vec<_>>().join(", "));
    }
    let tasks = promoted
        .iter()
        .map(|task| json!({ "taskId": task.id, "title": task.title }));
    let tasks: Value = tasks.collect();
    Ok(CommandResponse::told(
        message,
        json!({ "promoted": tasks, "targetColumn": column.name, "notFound": not_found }),
    ))
}

/// Makes the task of one item, and deletes the item. `None` when there is no such item.
fn promote(
    id: &str,
    column: &Swimlane,
    context: &CommandContext,
) -> Result<Option<(BacklogTask, Task)>> {
    let database = context.database()?;
    let backlog = context.backlog(&database);
    let Some(item) = backlog.get_by_id(id)? else {
        return Ok(None);
    };
    let mut input = new_task(
        item.title.clone(),
        item.description.clone(),
        column.id.clone(),
    );
    input.labels = Some(item.labels.clone());
    input.priority = Some(item.priority);
    input.external_id.clone_from(&item.external_id);
    input.external_source.clone_from(&item.external_source);
    input.external_repository = item.external_repository.clone().flatten();
    input.external_url.clone_from(&item.external_url);
    input.issue_links = Some(backlog.list_issue_links(id)?);
    let task = context.tasks(&database).create(input)?;
    let kept = context.backlog_attachments(&database);
    for attachment in kept.list(id)? {
        let file = context
            .app
            .files
            .read(&attachment.file_path)
            .map_err(|error| CommandError::App(error.into()));
        let copied = file
            .and_then(|bytes| copy_attachment(&bytes, &attachment, &task.id, &database, context));
        if let Err(error) = copied {
            tracing::error!(
                "[promote_backlog] Failed to copy attachment \"{}\": {error}",
                attachment.filename
            );
        }
    }
    kept.delete_by_task_id(id)?;
    backlog.delete(id)?;
    Ok(Some((item, task)))
}

fn copy_attachment(
    bytes: &[u8],
    attachment: &BacklogAttachment,
    task_id: &str,
    database: &rusqlite::Connection,
    context: &CommandContext,
) -> Result<()> {
    let file = attachment_from_bytes(bytes, &attachment.filename, None);
    let file = NewAttachment {
        filename: &attachment.filename,
        base64_data: &file.base64_data,
        media_type: &attachment.media_type,
    };
    context
        .attachments(database)
        .add(context.project_path(), task_id, file)?;
    Ok(())
}

/// Links the pull request that a promoted item was imported from.
async fn link_pull_request(context: CommandContext, task_id: String, external_url: String) {
    let pull_requests = &context.app.pull_requests;
    let linked = pull_requests.link_promoted(&task_id, &external_url, context.project_path());
    match linked.await {
        Ok(None) => {}
        Ok(Some(task)) => {
            context.app.task_changes.pull_request_changed(&task);
            resolve_link_state(context, task_id).await;
        }
        Err(error) => {
            let reports = &context.app.reports;
            reports.report(&error, "promote_backlog", Some("link_pr"), false);
        }
    }
}
