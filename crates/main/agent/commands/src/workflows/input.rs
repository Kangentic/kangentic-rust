//! What the commands about workflows are given. A phone can send any JSON, and here the original checks all of it.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_shared_content::board::label_palette::is_hex_label_color;
use kangentic_shared_domain::agent::{resolve_effort_selector, resolve_spaced_model_name};
use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{
    AppConfigBacklogPriority, DEFAULT_PERMISSIONS, Number, OrUnknown, PlanApproval, TaskRunMode,
};
use kangentic_workflows::{LinkEndSelector, LinkedTasksInput, PlanLinkInput, PlannedTaskInput};
use serde_json::{Map, Value};

use crate::board_resolver::{BoardAsked, require_board};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;
use crate::tasks::label_and_priority::{
    LABELS_NOT_A_LIST, LabelEntries, checked_priority, priority_scale_of, split_label_entries,
};

/// `stringParam`. An empty text is none.
pub(super) fn text<'a>(params: Params<'a>, name: &str) -> Result<Option<&'a str>> {
    match params.value(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str()).filter(|text| !text.is_empty())),
        Some(_) => decline(format!("{name} must be text.")),
    }
}

/// `stringParam` for one that is required.
pub(super) fn needed<'a>(params: Params<'a>, name: &str) -> Result<&'a str> {
    text(params, name)?.ok_or_else(|| CommandError::declined(format!("{name} is required.")))
}

/// A text that `null` clears. `None` when the call does not name it.
pub(super) fn clearable(params: Params<'_>, name: &str) -> Result<Option<Option<String>>> {
    let given = text(params, name)?.map(str::to_owned);
    Ok(params.given(name).map(|_| given))
}

fn texts_of(
    value: Option<&Value>,
    refusal: impl FnOnce() -> String,
) -> Result<Option<Vec<String>>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let texts = value.as_array().and_then(|entries| {
        let texts = entries
            .iter()
            .map(|entry| entry.as_str().map(str::to_owned));
        texts.collect()
    });
    match texts {
        Some(texts) => Ok(Some(texts)),
        None => decline(refusal()),
    }
}

/// `stringListParam`
pub(super) fn names_given(params: Params<'_>, name: &str) -> Result<Option<Vec<String>>> {
    texts_of(params.value(name), || {
        format!("{name} must be a list of names.")
    })
}

/// `waitsForParam`
pub(super) fn waits_for(params: Params<'_>) -> Result<Vec<LinkEndSelector>> {
    let end = |entry: &Value| {
        if let Value::String(task) = entry {
            return Some(LinkEndSelector {
                task: task.clone(),
                project: None,
            });
        }
        let project = match entry.get("project") {
            None | Some(Value::Null) => None,
            Some(project) => Some(project.as_str()?.to_owned()),
        };
        Some(LinkEndSelector {
            task: entry.get("task")?.as_str()?.to_owned(),
            project,
        })
    };
    let Some(value) = params.value("waitsFor") else {
        return Ok(Vec::new());
    };
    let ends = value
        .as_array()
        .and_then(|entries| entries.iter().map(end).collect());
    ends.ok_or_else(|| {
        CommandError::declined(
            "waitsFor must be a list of task numbers or ids, or { task, project } entries.",
        )
    })
}

/// The task a call names, on the board it names.
pub(super) fn selector(params: Params<'_>) -> Result<LinkEndSelector> {
    Ok(LinkEndSelector {
        task: needed(params, "task")?.to_owned(),
        project: text(params, "taskProject")?.map(str::to_owned),
    })
}

/// `linkInput`
pub(super) fn link_input(params: Params<'_>) -> Result<LinkedTasksInput> {
    let end = |task, project| -> Result<LinkEndSelector> {
        Ok(LinkEndSelector {
            task: needed(params, task)?.to_owned(),
            project: text(params, project)?.map(str::to_owned),
        })
    };
    Ok(LinkedTasksInput {
        blocker: end("blocker", "blockerProject")?,
        blocked: end("blocked", "blockedProject")?,
    })
}

/// A number that is whole, as `Number.isInteger` has it.
fn whole(value: &Value) -> Option<Number> {
    let number = value.as_f64().filter(|number| number.fract() == 0.0);
    number.map(Number::new)
}

/// The revision the caller read.
pub(super) fn revision_of(params: Params<'_>) -> Result<Option<Number>> {
    let Some(value) = params.value("revision") else {
        return Ok(None);
    };
    match whole(value) {
        Some(revision) => Ok(Some(revision)),
        None => decline("revision must be the whole number kangentic_get_workflow reported."),
    }
}

/// A text of one entry of a plan. An empty one stays.
fn entry_text<'a>(entry: Params<'a>, name: &str, label: &str) -> Result<Option<&'a str>> {
    match entry.value(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => decline(format!("{label}: {name} must be text.")),
    }
}

fn invalid<T>(label: &str, name: &str, given: &str, valid: &[&str]) -> Result<T> {
    let valid = valid.join(", ");
    decline(format!(
        "{label}: {name} \"{given}\" is not valid. Valid values: {valid}."
    ))
}

/// `runSettingsParams`: puts the run settings of an entry into the task.
pub(super) fn run_settings(
    entry: Params<'_>,
    label: &str,
    task: PlannedTaskInput,
) -> Result<PlannedTaskInput> {
    let setting = |name| entry_text(entry, name, label);
    let owned = |name| Ok::<_, CommandError>(setting(name)?.map(str::to_owned));
    let use_worktree = match entry.value("useWorktree") {
        None => None,
        Some(Value::Bool(use_worktree)) => Some(*use_worktree),
        Some(_) => {
            return decline(format!(
                "{label}: useWorktree must be true (its own worktree) or false (the project folder)."
            ));
        }
    };
    let model_override = setting("modelOverride")?.filter(|model| !model.is_empty());
    let effort_override = setting("effortOverride")?.filter(|effort| !effort.is_empty());
    let base_branch = owned("baseBranch")?;
    let run_mode = match setting("runMode")? {
        None => None,
        Some(given) => match given.parse::<TaskRunMode>() {
            Ok(run_mode) => Some(OrUnknown::from(run_mode)),
            Err(_) => {
                let valid: Vec<&str> = TaskRunMode::ALL.iter().map(|mode| mode.as_str()).collect();
                return invalid(label, "runMode", given, &valid);
            }
        },
    };
    let profile = owned("profile")?;
    let agent_override = owned("agentOverride")?;
    let permission_mode = match setting("permissionMode")? {
        None => None,
        Some(given) => {
            let mut modes = DEFAULT_PERMISSIONS.iter().map(|(mode, _)| *mode);
            let Some(mode) = modes.find(|mode| mode.as_str() == given) else {
                let valid = DEFAULT_PERMISSIONS.map(|(mode, _)| mode.as_str());
                return invalid(label, "permissionMode", given, &valid);
            };
            Some(OrUnknown::from(mode))
        }
    };
    Ok(PlannedTaskInput {
        base_branch,
        use_worktree,
        run_mode,
        profile,
        agent_override,
        model_override: model_override.map(resolve_spaced_model_name),
        effort_override: effort_override.map(resolve_effort_selector),
        permission_mode,
        ..task
    })
}

/// `planApprovalParam`
pub(super) fn plan_approval_of(entry: Params<'_>, label: &str) -> Result<Option<PlanApproval>> {
    let Some(value) = entry.value("planApproval") else {
        return Ok(None);
    };
    match value.as_str().and_then(|text| text.parse().ok()) {
        Some(plan_approval) => Ok(Some(plan_approval)),
        None => decline(format!(
            "{label}: {}",
            refusals::plan_approval_value().english()
        )),
    }
}

/// `plannedLabels`
fn labels_of(entry: Params<'_>, label: &str) -> Result<LabelEntries> {
    let Some(value) = entry.value("labels") else {
        return Ok(LabelEntries::default());
    };
    let is_label = |entry: &Value| {
        let name = entry.get("name").and_then(Value::as_str);
        let color = entry.get("color");
        entry.is_string()
            || name.is_some_and(|name| !name.is_empty())
                && color.is_none_or(|color| color.as_str().is_some_and(is_hex_label_color))
    };
    match value
        .as_array()
        .filter(|entries| entries.iter().all(is_label))
    {
        Some(entries) => Ok(split_label_entries(entries)),
        None => decline(format!("{label}: {LABELS_NOT_A_LIST}")),
    }
}

/// The members of an entry. A list is an object to JavaScript, with none of the names.
fn members_of(entry: &Value) -> Option<Params<'_>> {
    static NO_MEMBERS: LazyLock<Map<String, Value>> = LazyLock::new(Map::new);
    match entry {
        Value::Object(members) => Some(Params(members)),
        Value::Array(_) => Some(Params(&NO_MEMBERS)),
        _ => None,
    }
}

/// `plannedOnHomeBoard`
fn is_on_home_board(context: &CommandContext, project: Option<&str>) -> Result<bool> {
    let Some(project) = project.filter(|project| !trim(project).is_empty()) else {
        return Ok(true);
    };
    let checks = &context.app.workflow_checks;
    Ok(checks.project_id(&context.project_id, project)? == context.project_id)
}

/// `plannedBoardParam`: the board a task goes on, by its id. `None` for a task that is taken in without naming one, because
/// it is on the board it is on, and for a project that is gone, which the plan's own checks say.
pub(super) fn planned_board(
    entry: Params<'_>,
    context: &CommandContext,
    task: &PlannedTaskInput,
    label: &str,
) -> Result<Option<String>> {
    let given = |text: &Option<String>| text.as_deref().is_some_and(|text| !text.is_empty());
    let board = entry_text(entry, "board", label)?;
    if given(&task.existing_task) && board.is_none_or(|board| trim(board).is_empty()) {
        return Ok(None);
    }
    let project_id = match task.project.as_deref() {
        Some(project) if !trim(project).is_empty() => {
            let checks = &context.app.workflow_checks;
            checks.project_id(&context.project_id, project)?
        }
        _ => context.project_id.clone(),
    };
    let names_project = given(&task.project);
    let own_task_id = context.caller.own_board_task_id.as_deref();
    let asked = BoardAsked {
        project_id: &project_id,
        board: entry.value("board"),
        own_task_id: own_task_id.filter(|_| !names_project),
        consequence: "Nothing was saved.",
    };
    let board = require_board(&asked, context).map_err(|error| match error {
        CommandError::Declined(refusal) => CommandError::declined(format!("{label}: {refusal}")),
        other => other,
    })?;
    Ok(board.map(|board| board.id))
}

fn planned_task(
    entry: Params<'_>,
    label: &str,
    context: &CommandContext,
    scale: &[AppConfigBacklogPriority],
) -> Result<(PlannedTaskInput, IndexMap<String, String>)> {
    let named = |name| Ok::<_, CommandError>(entry_text(entry, name, label)?.map(str::to_owned));
    let names = |name| {
        let names = texts_of(entry.value(name), || {
            format!("{label}: {name} must be a list of names.")
        });
        names.map(Option::unwrap_or_default)
    };
    let priority = match entry.value("priority") {
        None => None,
        Some(value) => match whole(value).filter(|priority| *priority >= 0.0) {
            Some(priority) => Some((value, priority)),
            None => return decline(format!("{label}: priority must be a whole number from 0.")),
        },
    };
    let project = named("project")?;
    if let Some((value, _)) = priority
        && is_on_home_board(context, project.as_deref())?
        && let Err(refusal) = checked_priority(Some(value), scale)
    {
        return decline(format!("{label}: {refusal}"));
    }
    let existing_task = named("existingTask")?;
    let labels = labels_of(entry, label)?;
    let text = |name| Some(entry.text(name).unwrap_or_default().to_owned());
    let task = PlannedTaskInput {
        key: text("key"),
        title: text("title"),
        description: named("description")?,
        project,
        existing_task,
        ..PlannedTaskInput::default()
    };
    let board_id = planned_board(entry, context, &task, label)?;
    let task = PlannedTaskInput {
        board_id,
        route_start: named("routeStart")?,
        route_last: named("routeLast")?,
        skip: names("skip")?,
        wait: names("wait")?,
        labels: labels.names,
        priority: priority.map(|(_, priority)| priority),
        ..task
    };
    let mut task = run_settings(entry, label, task)?;
    task.plan_approval = plan_approval_of(entry, label)?;
    Ok((task, labels.colors))
}

/// `plannedTasksParam`: the tasks, and the labels that came with a color.
pub(super) fn planned_tasks(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<(Vec<PlannedTaskInput>, IndexMap<String, String>)> {
    let Some(Value::Array(entries)) = params.given("tasks") else {
        return decline("tasks must be a list.");
    };
    let scale = priority_scale_of(context);
    let mut tasks = Vec::new();
    let mut label_colors = IndexMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let number = index + 1;
        let Some(entry) = members_of(entry) else {
            return decline(format!("Task {number} must be an object."));
        };
        let label = match entry.text("key") {
            Some(key) => format!("Task {number} (\"{key}\")"),
            None => format!("Task {number}"),
        };
        let (task, colors) = planned_task(entry, &label, context, &scale)?;
        tasks.push(task);
        label_colors.extend(colors);
    }
    Ok((tasks, label_colors))
}

/// `linksParam`
pub(super) fn links_of(params: Params<'_>) -> Result<Vec<PlanLinkInput>> {
    let entries = match params.value("links") {
        None => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(_) => return decline("links must be a list."),
    };
    let link = |(index, entry)| match members_of(entry) {
        Some(entry) => {
            let end = |name| Some(entry.text(name).unwrap_or_default().to_owned());
            Ok(PlanLinkInput {
                blocker: end("blocker"),
                blocked: end("blocked"),
            })
        }
        None => decline(format!(
            "Link {} must be an object with blocker and blocked.",
            index + 1
        )),
    };
    entries.iter().enumerate().map(link).collect()
}
