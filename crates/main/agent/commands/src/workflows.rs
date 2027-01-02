//! The commands about workflows: `workflow-commands.ts`.

mod input;

use std::rc::Rc;

use kangentic_agent_launch::running_work::ApprovalTask;
use kangentic_db_repositories::WorkflowRepository;
use kangentic_shared_domain::js::{first_units, trim};
use kangentic_shared_domain::workflows::{
    refusals, task_plan_approval_sentence, workflow_shown_state,
};
use kangentic_shared_types::{
    Number, OrUnknown, Workflow, WorkflowAgentFailure, WorkflowState, WorkflowTaskPlace,
};
use kangentic_workflows::{
    AddedTaskInput, NeverStartedDeletion, PlanInput, PlannedTaskInput, ProjectAccessWhen,
    ReleasedWorkflowTask, TaskRouteInput, WorkflowError, WorkflowRemoval, WorkflowTaskView,
    WorkflowView, describe_plan_approval_for_reply, describe_routes_for_reply, describe_state,
    describe_waits_for_reply, format_workflow, list_of, project_task_label, workflow_title_key,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use self::input::{
    clearable, link_input, links_of, names_given, needed, plan_approval_of, planned_board,
    planned_tasks, revision_of, run_settings, selector, text, waits_for,
};
use crate::commands::COMMANDS;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::label_and_priority::keep_label_colors;
use crate::tasks::running_work_guard::{
    RunningWorkTeardown, approve_running_work, counted, needs_running_work_check,
    refuse_unapproved_reset,
};

/// One of the commands about workflows. `None` when the command is not one.
pub(crate) async fn answer(
    command: &str,
    params: Params<'_>,
    context: &CommandContext,
) -> Option<CommandResponse> {
    let answer = match command {
        "list_workflows" => list_workflows(params, context),
        "get_workflow" => get_workflow(params, context),
        "save_workflow" => save_workflow(params, context).await,
        "start_workflow" => start_workflow(params, context).await,
        "pause_workflow" => pause_workflow(params, context).await,
        "resume_workflow" => resume_workflow(params, context).await,
        "rename_workflow" => rename_workflow(params, context),
        "add_workflow_task" => add_workflow_task(params, context).await,
        "link_workflow_tasks" => link_workflow_tasks(params, context),
        "unlink_workflow_tasks" => unlink_workflow_tasks(params, context),
        "set_task_route" => set_task_route(params, context),
        "remove_from_workflow" => remove_from_workflow(params, context),
        "send_workflow_task_to_todo" => send_workflow_task_to_todo(params, context).await,
        "request_project_access" => request_project_access(params, context),
        "delete_workflow" => delete_workflow(params, context).await,
        _ => return None,
    };
    let command = COMMANDS.iter().find(|name| **name == command)?;
    Some(answer.unwrap_or_else(|error| failure(context, command, &error)))
}

/// `reportWorkflowCommandFailure`
fn failure(
    context: &CommandContext,
    command: &'static str,
    error: &CommandError,
) -> CommandResponse {
    if let CommandError::Declined(message)
    | CommandError::Workflow(WorkflowError::Request(message)) = error
    {
        return CommandResponse::declined(message.clone());
    }
    context.app.reports.report(error, command, None, false);
    CommandResponse::declined(format!("The workflow could not be changed: {error}"))
}

/// `clauseAfterWrite`: the end of a reply. What was asked is done by then, so a failure leaves it out.
fn clause_after_write(
    context: &CommandContext,
    command: &'static str,
    build: impl FnOnce() -> Result<String>,
) -> String {
    build().unwrap_or_else(|error| {
        let reports = &context.app.reports;
        reports.report(&error, command, Some("reply_clause"), false);
        String::new()
    })
}

/// What the reply says when no agent can judge the steps in these projects. Empty when one can.
async fn automation_agent_clause(
    context: &CommandContext,
    command: &'static str,
    project_ids: Vec<String>,
) -> String {
    let calls = &context.app.workflow_calls;
    let clause = calls.automation_agent_for_reply(&project_ids).await;
    clause_after_write(context, command, || clause)
}

/// The parts that are not empty, with a space between them.
fn joined(parts: [String; 2]) -> String {
    let mut parts = Vec::from(parts);
    parts.retain(|part| !part.is_empty());
    parts.join(" ")
}

/// The text after a space, or nothing for none.
fn spaced(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(" {text}")
    }
}

/// `listedBoardWaits`: the columns a call listed under `wait` where the board makes the task wait anyway.
fn listed_board_waits<'a>(
    views: &[WorkflowTaskView],
    listed: impl IntoIterator<Item = (&'a str, &'a [String])>,
) -> Vec<String> {
    let key = |name: &String| trim(name).to_lowercase();
    let mut waits = Vec::new();
    for (task, wait) in listed {
        let is_named =
            |view: &&WorkflowTaskView| view.key == task || view.task_id.as_deref() == Some(task);
        let Some(view) = views.iter().find(is_named) else {
            continue;
        };
        let wanted: Vec<String> = wait.iter().map(key).collect();
        let columns = view.board_wait.iter();
        waits.extend(
            columns
                .filter(|column| wanted.contains(&key(column)))
                .cloned(),
        );
    }
    waits
}

fn repository<'a>(context: &'a CommandContext, database: &'a Connection) -> WorkflowRepository<'a> {
    WorkflowRepository::new(database, &*context.app.stamps, &*context.app.failure_log)
}

/// `workflowParam`
fn workflow_of(params: Params<'_>, context: &CommandContext) -> Result<Workflow> {
    let selector = needed(params, "workflow")?;
    context.app.workflows.resolve(&context.project_id, selector)
}

fn read(context: &CommandContext, workflow_id: &str) -> Result<WorkflowView> {
    context
        .app
        .workflow_calls
        .read(&context.project_id, workflow_id)
}

fn shown_state(context: &CommandContext, workflow: &Workflow) -> Result<OrUnknown<WorkflowState>> {
    let calls = &context.app.workflow_calls;
    let summary = calls.summarize(&context.project_id, workflow.clone())?;
    Ok(workflow_shown_state(&summary))
}

fn list_workflows(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let is_with_finished = params.given("includeFinished") == Some(&Value::Bool(true));
    let workflows = {
        let database = context.database()?;
        let workflows = repository(context, &database);
        if is_with_finished {
            workflows.list_all()?
        } else {
            workflows.list_open()?
        }
    };
    if workflows.is_empty() {
        let kind = if is_with_finished {
            "workflows"
        } else {
            "unfinished workflows"
        };
        return Ok(CommandResponse::told(
            format!("This project has no {kind}."),
            json!([]),
        ));
    }
    context.app.workflow_calls.ready()?;
    let (mut lines, mut data) = (Vec::new(), Vec::new());
    for workflow in &workflows {
        let tasks = read(context, &workflow.id)?.tasks;
        let shown_state = shown_state(context, workflow)?;
        let progress = if workflow.state == WorkflowState::Draft {
            format!("{} planned tasks", tasks.len())
        } else {
            let done = tasks
                .iter()
                .filter(|task| task.place == WorkflowTaskPlace::Done);
            format!("{} of {} done", done.count(), tasks.len())
        };
        let Workflow {
            id,
            title,
            state,
            revision,
            ..
        } = workflow;
        let described = describe_state(workflow, shown_state.known());
        lines.push(format!(
            "- \"{title}\" (id {id}): {described}, {progress}, revision {revision}."
        ));
        data.push(json!({ "id": id, "title": title, "state": state, "shownState": shown_state }));
    }
    Ok(CommandResponse::told(lines.join("\n"), Value::Array(data)))
}

fn get_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    context.app.workflow_calls.ready()?;
    let view = read(context, &workflow.id)?;
    let shown_state = shown_state(context, &workflow)?;
    let message = format_workflow(&view, shown_state.known());
    let mut data = json!(view);
    data["shownState"] = json!(shown_state);
    Ok(CommandResponse::told(message, data))
}

async fn save_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let (app, home) = (&context.app, &context.project_id);
    let calls = &app.workflow_calls;
    calls.ready()?;
    let selector = text(params, "workflow")?;
    let revision = revision_of(params)?;
    let (tasks, label_colors) = planned_tasks(params, context)?;
    let links = links_of(params)?;
    let title = text(params, "title")?;
    let brief = text(params, "brief")?;
    if params.value("planApproval").is_some() {
        return decline(refusals::plan_approval_per_task().english());
    }
    calls.check_models(home, &tasks).await?;
    let mut plan = PlanInput {
        title: title.map(str::to_owned),
        tasks: Some(tasks),
        links: Some(links),
        revision: None,
    };
    let saved = if let Some(selector) = selector {
        let workflow = app.workflows.resolve(home, selector)?;
        plan.revision = revision;
        calls.save_plan(home, &workflow.id, &plan)?
    } else {
        calls.create(home, brief, &plan)?
    };
    keep_label_colors(context, label_colors);
    let (task_count, link_count) = saved
        .draft
        .as_ref()
        .map_or((0, 0), |draft| (draft.tasks.len(), draft.links.len()));
    let clauses = clause_after_write(context, "save_workflow", || {
        let view = read(context, &saved.id)?;
        let sent = plan.tasks.iter().flatten();
        let sent = sent.map(|task| {
            (
                trim(task.key.as_deref().unwrap_or_default()),
                task.wait.as_slice(),
            )
        });
        let listed = listed_board_waits(&view.tasks, sent);
        Ok(joined([
            describe_plan_approval_for_reply(&view),
            describe_routes_for_reply(&view.tasks, true, &listed),
        ]))
    });
    let planned = saved.draft.iter().flat_map(|draft| &draft.tasks);
    let projects = planned.map(|task| task.project_id.as_ref().unwrap_or(home).clone());
    let automation_agent = automation_agent_clause(context, "save_workflow", projects.collect());
    let automation_agent = automation_agent.await;
    let Workflow {
        id,
        title,
        revision,
        ..
    } = &saved;
    let message = format!(
        "Saved: {}, {}. \"{title}\" (id {id}) is at revision {revision}.{}{} The user starts the workflow when they are ready.",
        counted(task_count, "task"),
        counted(link_count, "link"),
        spaced(&clauses),
        spaced(&automation_agent)
    );
    let data = json!({ "id": id, "revision": revision });
    Ok(CommandResponse::told(message, data))
}

async fn start_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let (app, home) = (&context.app, &context.project_id);
    let calls = &app.workflow_calls;
    calls.ready()?;
    let resets = app.workflow_checks.start_resets(home, &workflow.id)?;
    if !resets.is_empty() {
        let labels = display_list(resets.iter().map(|reset| reset.display_id));
        let asked: Vec<ApprovalTask> = resets
            .iter()
            .map(|reset| ApprovalTask {
                task_id: reset.task_id.clone(),
                display_id: reset.display_id,
                project_id: reset.project_id.clone(),
            })
            .collect();
        let refusal = format!(
            "Refused: starting \"{}\" resets running work: {labels}. Nothing was changed. Ask the user what to do. Only they can start it, from the Workflows page. Do not retry this or work around it.",
            workflow.title
        );
        if let Some(refusal) = refuse_unapproved_reset(context, &asked, refusal).await? {
            return decline(refusal);
        }
    }
    let reset_ids: Vec<String> = resets.into_iter().map(|reset| reset.task_id).collect();
    let result = calls.start(home, &workflow.id, &reset_ids).await?;
    let view = read(context, &workflow.id)?;
    let superseded = match result.superseded_source {
        Some(source) if source != 0.0 => format!(" #{source} moved to Done."),
        _ => String::new(),
    };
    let finished = result.counted_finished.iter().map(|finished| {
        let task = view
            .tasks
            .iter()
            .find(|task| task.task_id.as_ref() == Some(&finished.task_id));
        project_task_label(
            task.and_then(|task| task.other_project.as_deref()),
            finished.display_id,
        )
    });
    let finished: Vec<String> = finished.collect();
    let finished = if finished.is_empty() {
        String::new()
    } else {
        format!(
            " Already in Done, counted as finished: {}.",
            list_of(&finished)
        )
    };
    let clauses = joined([
        describe_plan_approval_for_reply(&view),
        describe_routes_for_reply(&view.tasks, false, &[]),
    ]);
    // A task that counted as finished has no step left to judge.
    let unfinished = view.tasks.iter();
    let unfinished = unfinished.filter(|task| task.place != WorkflowTaskPlace::Done);
    let projects = unfinished.map(|task| task.project_id.clone()).collect();
    let automation_agent = automation_agent_clause(context, "start_workflow", projects).await;
    let message = format!(
        "Started \"{}\": {}, {}. Tasks with nothing to wait for start as agent slots allow.{finished}{superseded}{}{}",
        result.workflow.title,
        counted(view.tasks.len(), "task"),
        counted(result.link_count, "link"),
        spaced(&clauses),
        spaced(&automation_agent)
    );
    let data = json!({ "id": result.workflow.id });
    Ok(CommandResponse::told(message, data))
}

/// `controlSource`: who pauses or resumes, for the record.
fn control_source(context: &CommandContext) -> String {
    let caller = &context.caller;
    if caller.is_phone {
        return "the phone".to_owned();
    }
    let Some(task_id) = caller.task_id.as_deref().filter(|id| !id.is_empty()) else {
        return "an MCP client".to_owned();
    };
    let find = || {
        context
            .tasks(&*context.database()?)
            .get_by_id(task_id)
            .map_err(CommandError::from)
    };
    match find() {
        Ok(Some(task)) => format!("the agent of #{}", task.display_id),
        _ => format!("the agent of task {}", first_units(task_id, 8)),
    }
}

fn agent_count(count: Number) -> String {
    let noun = if count == 1.0 { "agent" } else { "agents" };
    format!("{count} {noun}")
}

/// `#4, #5 and #6`
fn display_list(display_ids: impl IntoIterator<Item = Number>) -> String {
    let labels = display_ids
        .into_iter()
        .map(|display_id| format!("#{display_id}"));
    list_of(&labels.collect::<Vec<_>>())
}

fn failed_clause(failed: &[WorkflowAgentFailure], verb: &str) -> String {
    if failed.is_empty() {
        return String::new();
    }
    let failed = display_list(failed.iter().map(|failure| failure.display_id));
    format!(" {failed} could not be {verb}.")
}

async fn pause_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let source = control_source(context);
    let session_id = context.caller.session_id.as_deref();
    let paused = calls.pause(&context.project_id, &workflow.id, &source, session_id);
    let paused = paused.await?;
    let own_session = if paused.caller_pauses_after_turn {
        " Your own session pauses when this turn ends."
    } else {
        ""
    };
    let report = &paused.report;
    let message = format!(
        "Paused \"{}\" ({} paused).{} The workflow starts and moves nothing until it is resumed.{own_session}",
        paused.workflow.title,
        agent_count(report.paused),
        failed_clause(&report.failed, "paused")
    );
    Ok(CommandResponse::told(message, json!(report)))
}

async fn resume_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let source = control_source(context);
    let resumed = calls
        .resume(&context.project_id, &workflow.id, &source)
        .await?;
    let report = &resumed.report;
    let message = format!(
        "Resumed \"{}\" ({} resumed, {} started, {} already running).{}",
        resumed.workflow.title,
        agent_count(report.resumed),
        report.started,
        report.already_running,
        failed_clause(&report.failed, "brought back")
    );
    Ok(CommandResponse::told(message, json!(report)))
}

fn rename_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let title = trim(needed(params, "title")?);
    if title.is_empty() {
        return decline("A workflow needs a name.");
    }
    let wanted = workflow_title_key(title);
    let others = repository(context, &*context.database()?).list_all()?;
    let mut others = others.iter();
    let namesake =
        others.find(|other| other.id != workflow.id && workflow_title_key(&other.title) == wanted);
    if let Some(namesake) = namesake {
        return decline(format!(
            "Another workflow here is already named \"{}\". Pick another name, or rename that one first.",
            namesake.title
        ));
    }
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let renamed = calls.rename(&context.project_id, &workflow.id, title)?;
    let revision = if renamed.state == WorkflowState::Draft {
        format!(
            " Its revision is now {}; pass that to kangentic_save_workflow.",
            renamed.revision
        )
    } else {
        String::new()
    };
    let message = format!(
        "Renamed \"{}\" to \"{}\".{revision}",
        workflow.title, renamed.title
    );
    let data = json!({ "id": renamed.id, "title": renamed.title, "previousTitle": workflow.title });
    Ok(CommandResponse::told(message, data))
}

async fn add_workflow_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let calls = &context.app.workflow_calls;
    let home = &context.project_id;
    calls.ready()?;
    let title = needed(params, "title")?;
    let label = format!("\"{}\"", trim(title));
    let named = |name| Ok::<_, CommandError>(text(params, name)?.map(str::to_owned));
    let planned = PlannedTaskInput {
        key: Some(String::new()),
        title: Some(title.to_owned()),
        description: named("description")?,
        project: named("taskProject")?,
        ..PlannedTaskInput::default()
    };
    let planned = PlannedTaskInput {
        board_id: planned_board(params, context, &planned, &label)?,
        route_start: named("routeStart")?,
        route_last: named("routeLast")?,
        skip: names_given(params, "skip")?.unwrap_or_default(),
        wait: names_given(params, "wait")?.unwrap_or_default(),
        ..planned
    };
    let waits_for = waits_for(params)?;
    let mut task = run_settings(params, &label, planned)?;
    task.plan_approval = plan_approval_of(params, &label)?;
    calls.check_model(home, &task, &label).await?;
    let wait = task.wait.clone();
    let input = AddedTaskInput {
        task,
        waits_for,
        run_settings: None,
    };
    let created = calls.add_task(home, &workflow.id, input)?;
    let clauses = clause_after_write(context, "add_workflow_task", || {
        let tasks = read(context, &workflow.id)?.tasks;
        let is_added = |task: &&WorkflowTaskView| task.task_id.as_ref() == Some(&created.id);
        let Some(added) = tasks.iter().find(is_added) else {
            return Ok(String::new());
        };
        let added_only = std::slice::from_ref(added);
        let listed = listed_board_waits(added_only, [(added.key.as_str(), wait.as_slice())]);
        let routes = describe_routes_for_reply(added_only, false, &listed);
        Ok(format!(
            "{}{}",
            plan_approval_clause(added),
            spaced(&routes)
        ))
    });
    let message = format!(
        "Added #{} \"{}\" to \"{}\" in To Do. It starts when nothing it waits for is left and an agent slot is free.{clauses}",
        created.display_id, created.title, workflow.title
    );
    let data = json!({ "id": created.id, "displayId": created.display_id });
    Ok(CommandResponse::told(message, data))
}

fn plan_approval_clause(task: &WorkflowTaskView) -> String {
    let approval = task.plan_approval.as_ref();
    approval.map_or_else(String::new, |approval| {
        spaced(&task_plan_approval_sentence(Some(approval)))
    })
}

fn link_workflow_tasks(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let input = link_input(params)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let joined = calls
        .link(&context.project_id, &workflow.id, &input)?
        .joined;
    let place = if joined.len() == 1 {
        "it is"
    } else {
        "they are"
    };
    let joined: Vec<String> = joined
        .iter()
        .map(|task| format!("#{}", task.display_id))
        .collect();
    let joined = if joined.is_empty() {
        String::new()
    } else {
        format!(
            " {} joined \"{}\" where {place}.",
            joined.join(" and "),
            workflow.title
        )
    };
    Ok(CommandResponse::message(format!(
        "Linked: {} now waits for {} to reach Done.{joined}",
        input.blocked.task, input.blocker.task
    )))
}

fn unlink_workflow_tasks(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let input = link_input(params)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let is_removed = calls.unlink(&context.project_id, &workflow.id, &input)?;
    let (blocker, blocked) = (&input.blocker.task, &input.blocked.task);
    Ok(CommandResponse::message(if is_removed {
        format!(
            "Unlinked: {blocked} no longer waits for {blocker}. If nothing else holds it, it starts as soon as an agent slot is free."
        )
    } else {
        format!("{blocked} was not waiting for {blocker}. Nothing changed.")
    }))
}

fn set_task_route(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    // A list that is `null` is an empty one, and a missing one stays as it is.
    let names = |name| -> Result<Option<Vec<String>>> {
        let given = names_given(params, name)?;
        Ok(params.given(name).map(|_| given.unwrap_or_default()))
    };
    let input = TaskRouteInput {
        task: selector(params)?,
        route_start: clearable(params, "routeStart")?,
        route_last: clearable(params, "routeLast")?,
        skip: names("skip")?,
        wait: names("wait")?,
    };
    let updated = calls.set_route(&context.project_id, &workflow.id, &input)?;
    let tasks = read(context, &workflow.id)?.tasks;
    let task = tasks
        .iter()
        .find(|task| task.task_id.as_ref() == Some(&updated.id));
    let route = task.map(|task| task.route.join(" > "));
    let route = route
        .filter(|_| task.is_some_and(|task| !task.route.is_empty()))
        .unwrap_or_else(|| "straight to Done".to_owned());
    let mut clauses = String::new();
    if let Some(task) = task {
        let wait = input.wait.as_deref();
        let task_only = std::slice::from_ref(task);
        let listed = listed_board_waits(task_only, [(task.key.as_str(), wait.unwrap_or_default())]);
        clauses = spaced(&describe_waits_for_reply(task_only, false, &listed));
        if wait.is_some() {
            clauses += &plan_approval_clause(task);
        }
    }
    Ok(CommandResponse::message(format!(
        "#{}'s route is now {route}.{clauses}",
        updated.display_id
    )))
}

/// `removalDependentsClause`
fn removal_dependents(removal: &WorkflowRemoval) -> String {
    let mut clause = String::new();
    if !removal.freed.is_empty() {
        let freed = display_list(removal.freed.iter().map(|dependent| dependent.display_id));
        let (waits, starts) = if removal.freed.len() == 1 {
            ("waits", "starts")
        } else {
            ("wait", "start")
        };
        clause =
            format!(" {freed} no longer {waits} on anything and {starts} when the workflow runs.");
    }
    for dependent in &removal.still_waiting {
        let blockers = display_list(dependent.still_waits_for.iter().copied());
        clause += &format!(" #{} still waits for {blockers}.", dependent.display_id);
    }
    clause
}

fn remove_from_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let removal = calls.remove(&context.project_id, &workflow.id, &selector(params)?)?;
    Ok(CommandResponse::message(format!(
        "Removed #{} from \"{}\". It stays where it is, as an ordinary task.{}",
        removal.task.display_id,
        workflow.title,
        removal_dependents(&removal)
    )))
}

async fn send_workflow_task_to_todo(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let (app, home) = (&context.app, &context.project_id);
    app.workflow_calls.ready()?;
    let selector = selector(params)?;
    let checked = app
        .workflow_checks
        .send_back(home, &workflow.id, &selector)?;
    if needs_running_work_check(context, &checked.task) {
        let teardown = RunningWorkTeardown::Todo {
            column_name: checked.todo_name,
        };
        let refusal = approve_running_work(context, &checked.task, &teardown, &checked.project_id);
        if let Some(refusal) = refusal.await? {
            return decline(refusal);
        }
    }
    let sent = app
        .workflow_calls
        .send_back(home, &workflow.id, &selector)
        .await?;
    let waits = if sent.waits_for.is_empty() {
        "It keeps its links and starts when the workflow runs.".to_owned()
    } else {
        let verb = if sent.waits_for.len() == 1 {
            "is"
        } else {
            "are"
        };
        let blockers = display_list(sent.waits_for);
        format!(
            "It keeps its links and starts once {blockers} {verb} in Done and the workflow runs."
        )
    };
    Ok(CommandResponse::message(format!(
        "Sent #{} back to To Do in \"{}\". {waits}",
        sent.task.display_id, workflow.title
    )))
}

fn request_project_access(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let workflow = workflow_of(params, context)?;
    let (app, home) = (&context.app, &context.project_id);
    app.workflow_calls.ready()?;
    let project_id = app
        .workflow_checks
        .project_id(home, needed(params, "readProject")?)?;
    let calls = Rc::clone(&app.workflow_calls);
    let access = calls.request_project_access(home, &workflow.id, &project_id)?;
    let (name, path) = (access.name, access.path);
    let message = match access.when {
        ProjectAccessWhen::Home => {
            format!("{name} is this workflow's own project, which you read already.")
        }
        ProjectAccessWhen::Already => format!("{name} is readable already, at {path}."),
        ProjectAccessWhen::NextTurn => format!(
            "Granted: {name}, at {path}. End your turn now; Kangentic restarts you on this conversation with it readable and tells you when it is ready."
        ),
        ProjectAccessWhen::Now => format!(
            "Granted: {name}, at {path}. Kangentic is restarting you on this conversation with it readable."
        ),
        ProjectAccessWhen::NextStart => {
            format!(
                "Granted: {name}, at {path}. The workflow's agent reads it from its next start."
            )
        }
        ProjectAccessWhen::Unsupported => format!(
            "Granted: {name}, but this agent cannot read another project's checkout, so the grant takes effect only for an agent that can."
        ),
        ProjectAccessWhen::Elsewhere => format!(
            "{name} is on another machine than this workflow's agent, so its checkout cannot be read from here. Nothing was granted."
        ),
    };
    let data = json!({ "projectId": project_id, "path": path, "location": app.paths.location() });
    Ok(CommandResponse::told(message, data))
}

fn released_label(task: &ReleasedWorkflowTask) -> String {
    project_task_label(task.other_project.as_deref(), task.display_id)
}

fn released_ref(task: &ReleasedWorkflowTask) -> Value {
    json!({
        "taskId": task.task_id,
        "displayId": task.display_id,
        "projectId": task.project_id,
        "otherProject": task.other_project,
    })
}

async fn delete_workflow(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let deletes_never_started = match params.value("deleteNeverStarted") {
        None => false,
        Some(Value::Bool(deletes)) => *deletes,
        Some(_) => return decline("deleteNeverStarted must be true or false."),
    };
    let workflow = workflow_of(params, context)?;
    let calls = &context.app.workflow_calls;
    calls.ready()?;
    let result = calls.delete(&context.project_id, &workflow.id)?;
    let title = &result.workflow.title;
    if result.workflow.state == WorkflowState::Draft {
        return Ok(CommandResponse::message(format!(
            "Deleted \"{title}\" and its planned tasks. Nothing else changed."
        )));
    }
    let deletion = if deletes_never_started {
        calls.delete_never_started(result.released).await
    } else {
        NeverStartedDeletion {
            kept: result.released,
            ..NeverStartedDeletion::default()
        }
    };
    let NeverStartedDeletion {
        deleted,
        kept,
        failed,
    } = &deletion;
    let labels = |tasks: &[ReleasedWorkflowTask]| {
        list_of(&tasks.iter().map(released_label).collect::<Vec<_>>())
    };
    let mut sentences = vec![format!("Deleted \"{title}\".")];
    if !kept.is_empty() {
        let stays = if kept.len() == 1 {
            "stays where it is, as an ordinary task"
        } else {
            "stay where they are, as ordinary tasks"
        };
        sentences.push(format!("{} {stays}.", labels(kept)));
    }
    if !deleted.is_empty() {
        sentences.push(format!("Deleted {}, which never started.", labels(deleted)));
    }
    for failure in failed {
        sentences.push(format!(
            "Could not delete {} ({}). It stays in To Do as an ordinary task.",
            released_label(&failure.task),
            failure.reason
        ));
    }
    if kept.is_empty() && deleted.is_empty() && failed.is_empty() {
        sentences.push("Its tasks in Done stay in Done.".to_owned());
    }
    let refs = |tasks: &[ReleasedWorkflowTask]| tasks.iter().map(released_ref).collect::<Vec<_>>();
    let failed = failed.iter().map(|failure| {
        let mut task = released_ref(&failure.task);
        task["reason"] = json!(failure.reason);
        task
    });
    let data = json!({
        "kept": refs(kept),
        "deleted": refs(deleted),
        "failed": failed.collect::<Vec<_>>(),
    });
    Ok(CommandResponse::told(sentences.join(" "), data))
}
