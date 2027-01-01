//! A workflow in the words an agent's tools answer with: `workflow-format.ts`.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::workflows::task_plan_approval_sentence;
use kangentic_shared_types::{
    Number, PlanApproval, TaskPlanApproval, TaskRunMode, Workflow, WorkflowState, WorkflowTaskPlace,
};

use crate::service::view::{WorkflowTaskView, WorkflowView};
use crate::turn::step_condition::join_names;

/// `shown_state` is what the user sees, when that can differ from the stored state.
#[must_use]
pub fn describe_state(workflow: &Workflow, shown_state: Option<WorkflowState>) -> String {
    match workflow.state.known() {
        Some(WorkflowState::Running) if shown_state == Some(WorkflowState::Paused) => {
            "running, every working task paused (kangentic_resume_workflow wakes them)".to_owned()
        }
        Some(WorkflowState::Draft) => "not started".to_owned(),
        Some(WorkflowState::Done) => "complete".to_owned(),
        _ => workflow.state.as_str().to_owned(),
    }
}

fn is_draft(workflow: &Workflow) -> bool {
    workflow.state == WorkflowState::Draft
}

/// The tasks a paused workflow waits for, by number.
fn reopened_labels(view: &WorkflowView) -> Vec<String> {
    let waiting = view.workflow.reopened_tasks.as_deref().unwrap_or_default();
    let is_waiting = |task: &&WorkflowTaskView| {
        waiting
            .iter()
            .any(|entry| Some(&entry.task_id) == task.task_id.as_ref())
    };
    let mut display_ids: Vec<Number> = view
        .tasks
        .iter()
        .filter(is_waiting)
        .filter_map(|task| task.display_id)
        .collect();
    display_ids.sort_by(|left, right| left.get().total_cmp(&right.get()));
    display_ids
        .iter()
        .map(|display_id| format!("#{display_id}"))
        .collect()
}

/// The whole workflow, with a line for each task.
#[must_use]
pub fn format_workflow(view: &WorkflowView, shown_state: Option<WorkflowState>) -> String {
    let workflow = &view.workflow;
    let mut lines = vec![format!(
        "Workflow \"{}\" (id {}), {}, revision {}.",
        workflow.title,
        workflow.id,
        describe_state(workflow, shown_state),
        workflow.revision
    )];
    if let Some(brief) = workflow.brief.as_deref().filter(|brief| !brief.is_empty()) {
        lines.push(format!("Brief: {brief}"));
    }
    let reopened = reopened_labels(view);
    if !reopened.is_empty() {
        let (are, them) = if reopened.len() == 1 {
            ("is", "it")
        } else {
            ("are", "them")
        };
        lines.push(format!(
            "Paused until {} {are} back in Done: a person reopened {them}, and the workflow resumes by itself then.",
            list_of(&reopened)
        ));
    }
    if !view.hidden_boards.is_empty() {
        lines.push(format!(
            "Held: it has tasks on {}, whose SSH host was removed. Only adding the host again brings them back, and it cannot resume or complete until then. The tasks below are the ones that can be read.",
            view.hidden_boards.join(", ")
        ));
    }
    lines.push(describe_plan_approval(view));
    if view.tasks.is_empty() {
        lines.push("No tasks yet.".to_owned());
        return lines.join("\n");
    }
    if !is_draft(workflow) {
        let done = view
            .tasks
            .iter()
            .filter(|task| task.place == WorkflowTaskPlace::Done);
        lines.push(format!("{} of {} done.", done.count(), view.tasks.len()));
    }
    lines.push("Tasks:".to_owned());
    lines.extend(
        view.tasks
            .iter()
            .map(|task| task_line(task, is_draft(workflow))),
    );
    lines.join("\n")
}

fn task_line(task: &WorkflowTaskView, is_draft: bool) -> String {
    let label = if is_draft {
        format!("[{}]", task.key)
    } else {
        task.key.clone()
    };
    let waits = if task.waits_for.is_empty() {
        String::new()
    } else {
        format!(" Waits for {}.", task.waits_for.join(", "))
    };
    let route = if task.route.is_empty() {
        "(no columns: straight to Done)".to_owned()
    } else {
        task.route.join(" > ")
    };
    let settings = if is_draft {
        describe_run_settings(task)
    } else {
        String::new()
    };
    let board = match &task.board {
        Some(board) if !is_draft => format!(" on board \"{board}\""),
        _ => String::new(),
    };
    let stalled = match task.stalled.as_deref() {
        Some(stalled) if !stalled.is_empty() => format!(" Stalled: {stalled}"),
        _ => String::new(),
    };
    format!(
        "- {label} {}. In {}{board}. Route: {route}.{waits}{}{settings} {}{stalled}",
        task.title,
        task.column,
        describe_user_waits(task),
        task_plan_approval_sentence(task.plan_approval.as_ref()),
    )
}

const ASKED_WAIT: &str = "asked";
const BOARD_WAIT: &str = "only a person moves a card out of it";
const PLAN_WAIT: &str = "plan approval";

fn describe_user_waits(task: &WorkflowTaskView) -> String {
    let entries = user_wait_entries(task, true);
    if entries.is_empty() {
        String::new()
    } else {
        format!(" Waits for the user in: {}.", entries.join(", "))
    }
}

fn user_wait_entries(task: &WorkflowTaskView, with_plan_waits: bool) -> Vec<String> {
    let why = |column: &String| {
        if task.board_wait.contains(column) {
            Some(BOARD_WAIT)
        } else if task.plan_wait.contains(column) {
            with_plan_waits.then_some(PLAN_WAIT)
        } else {
            task.wait.contains(column).then_some(ASKED_WAIT)
        }
    };
    task.route
        .iter()
        .filter_map(|column| Some(format!("{column} ({})", why(column)?)))
        .collect()
}

/// Where the tasks wait for the user. `listed_board_waits` are columns named once, for every task. A task that is in
/// Done already waits nowhere.
#[must_use]
pub fn describe_waits_for_reply(
    tasks: &[WorkflowTaskView],
    is_draft: bool,
    listed_board_waits: &[String],
) -> String {
    let sentences: Vec<String> = tasks
        .iter()
        .filter(|task| task.place != WorkflowTaskPlace::Done)
        .flat_map(|task| {
            let name = reply_task_name(task, is_draft);
            let sentence = move |entry| format!("{name} in {entry}.");
            user_wait_entries(task, false).into_iter().map(sentence)
        })
        .collect();
    let mut parts = Vec::new();
    if !sentences.is_empty() {
        parts.push(format!("Waits: {}", sentences.join(" ")));
    }
    let listed: IndexSet<&String> = listed_board_waits.iter().collect();
    parts.extend(
        listed
            .into_iter()
            .map(|column| format!("{column} always waits: {BOARD_WAIT}.")),
    );
    parts.join(" ")
}

fn describe_default_route_gates(tasks: &[WorkflowTaskView], is_draft: bool) -> String {
    let mut groups: IndexMap<(Option<&str>, &str, &str), Vec<String>> = IndexMap::new();
    for task in tasks {
        for gate in task.default_route_gates.iter().flatten() {
            groups
                .entry((task.board.as_deref(), &gate.column, &gate.purpose))
                .or_default()
                .push(reply_task_name(task, is_draft));
        }
    }
    if groups.is_empty() {
        return String::new();
    }
    let stops: Vec<String> = groups
        .into_iter()
        .map(|((board, column, purpose), names)| {
            let place = board.map_or_else(
                || column.to_owned(),
                |board| format!("{column} on \"{board}\""),
            );
            let end = if purpose.ends_with(['.', '!', '?']) {
                ""
            } else {
                "."
            };
            format!(
                "{} in {place}. Its purpose: {purpose}{end}",
                list_of(&names)
            )
        })
        .collect();
    let reroute = if is_draft {
        "If a task is not that work, put the column in its skip and save again before Start."
    } else {
        "If a task is not that work, skip the column with kangentic_set_task_route, which changes any column the task has not reached."
    };
    format!(
        "Routes left at their default stop for the user in a column only a person moves a card out of: {} {reroute}",
        stops.join(" ")
    )
}

/// The waits, and the stops on routes nobody chose.
#[must_use]
pub fn describe_routes_for_reply(
    tasks: &[WorkflowTaskView],
    is_draft: bool,
    listed_board_waits: &[String],
) -> String {
    let mut parts = vec![
        describe_waits_for_reply(tasks, is_draft, listed_board_waits),
        describe_default_route_gates(tasks, is_draft),
    ];
    parts.retain(|part| !part.is_empty());
    parts.join(" ")
}

fn reply_task_name(task: &WorkflowTaskView, is_draft: bool) -> String {
    match task.display_id {
        Some(display_id) if !is_draft => board_task_label(task.board.as_deref(), display_id),
        _ => format!("[{}]", task.key),
    }
}

/// `a, b and c`
#[must_use]
pub fn list_of(labels: &[String]) -> String {
    join_names(labels)
}

/// `#12`, or `"Website" #12` for a task of another board.
#[must_use]
pub fn board_task_label(board: Option<&str>, display_id: Number) -> String {
    board.map_or_else(
        || format!("#{display_id}"),
        |board| format!("\"{board}\" #{display_id}"),
    )
}

fn plan_approvals(
    view: &WorkflowView,
) -> impl Iterator<Item = (&WorkflowTaskView, &TaskPlanApproval)> {
    view.tasks
        .iter()
        .filter_map(|task| Some((task, task.plan_approval.as_ref()?)))
}

/// How many tasks wait for a plan approval, and which. Empty when no route has a plan column. A task that is in Done
/// already is counted and never named, because it makes no plan.
#[must_use]
pub fn describe_plan_approval_for_reply(view: &WorkflowView) -> String {
    if plan_approvals(view).next().is_none() {
        return String::new();
    }
    let is_draft = is_draft(&view.workflow);
    let waiting: Vec<String> = plan_approvals(view)
        .filter(|(task, _)| task.place != WorkflowTaskPlace::Done)
        .filter_map(|(task, approval)| {
            let place = if approval.value == PlanApproval::Manual {
                approval.column.name.clone()
            } else {
                format!("{}'s plans", approval.waiting_agent_name.as_ref()?)
            };
            Some(format!("{} ({place})", reply_task_name(task, is_draft)))
        })
        .collect();
    let summary = format!("{}.", plan_approval_counts(view));
    if waiting.is_empty() {
        return summary;
    }
    let phrase = if waiting.len() == 1 {
        "Waits for you after its plan"
    } else {
        "Wait for you after their plans"
    };
    format!(
        "{summary} {phrase}: {}. kangentic_get_workflow says why.",
        list_of(&waiting)
    )
}

fn plan_approval_counts(view: &WorkflowView) -> String {
    let total = plan_approvals(view).count();
    let manual = plan_approvals(view)
        .filter(|(_, approval)| approval.value == PlanApproval::Manual)
        .count();
    let tasks = if manual == 1 { "task" } else { "tasks" };
    format!(
        "Plan approval: set per task. {manual} {tasks} Manual, {} Automatic",
        total - manual
    )
}

fn describe_plan_approval(view: &WorkflowView) -> String {
    if plan_approvals(view).next().is_none() {
        return "Plan approval: set per task (planApproval on each task). No task's route has a plan column."
            .to_owned();
    }
    format!("{}; each task's line says why.", plan_approval_counts(view))
}

/// The settings of a planned task, as `kangentic_save_workflow` takes them.
fn describe_run_settings(task: &WorkflowTaskView) -> String {
    let settings = &task.run_settings;
    let quoted = |name: &str, value: Option<&str>| {
        let value = value.filter(|value| !value.is_empty())?;
        Some(format!("{name} \"{value}\""))
    };
    let wait = (!task.wait.is_empty()).then(|| {
        let columns: Vec<String> = task
            .wait
            .iter()
            .map(|column| format!("\"{column}\""))
            .collect();
        format!("wait [{}]", columns.join(", "))
    });
    let agent_override =
        (settings.run_mode == TaskRunMode::AgentOverride).then_some("agent_override");
    let permission_mode = settings.permission_mode.as_ref().map(|mode| mode.as_str());
    let plan_approval = task.own_plan_approval.as_ref().map(|value| value.as_str());
    let parts: Vec<String> = [
        // A board is named even when its name is empty.
        task.board
            .as_ref()
            .map(|board| format!("project \"{board}\"")),
        quoted("existingTask", task.task_id.as_deref()),
        wait,
        quoted("baseBranch", settings.base_branch.as_deref()),
        settings
            .use_worktree
            .map(|use_worktree| format!("useWorktree {}", use_worktree == 1.0)),
        quoted("profile", task.profile_name.as_deref()),
        quoted("runMode", agent_override),
        quoted("agentOverride", settings.agent_override.as_deref()),
        quoted("modelOverride", settings.model_override.as_deref()),
        quoted("effortOverride", settings.effort_override.as_deref()),
        quoted("permissionMode", permission_mode),
        quoted("planApproval", plan_approval),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!(" Settings: {}.", parts.join(", "))
    }
}
