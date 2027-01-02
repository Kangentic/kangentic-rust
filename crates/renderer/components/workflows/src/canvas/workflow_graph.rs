//! What the tasks of a workflow can do with each other: wait, block, link, leave, and in which order they run.

use std::collections::{HashMap, HashSet};

use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::refusals::{self, workflow_task_label};
use kangentic_shared_domain::workflows::{UNNAMED_BLOCKER_LABEL, waiting_label};
use kangentic_shared_types::{
    Number, WorkflowBoardEnds, WorkflowDetail, WorkflowRouteStep, WorkflowRouteStepState,
    WorkflowState, WorkflowTaskPlace, WorkflowViewTask,
};

use crate::canvas::workflow_canvas_card::WorkflowWaiting;

fn task_gone_refusal() -> String {
    t!("That task is no longer in this workflow.")
}

/// The color of a workflow, by its slot from 1 to 6.
#[must_use]
pub fn workflow_color(slot: Number) -> String {
    let rounded = js::round(slot.get());
    let rounded = if rounded == 0.0 || rounded.is_nan() {
        1.0
    } else {
        rounded
    };
    let clamped = Number::new(rounded.clamp(1.0, 6.0));
    format!("var(--color-chart-{clamped})")
}

pub const DONE_COLOR_FALLBACK: &str = "var(--color-active)";

/// The ends of the board a task is on. `None` when its columns could not be read.
#[must_use]
pub fn ends_of<'a>(
    detail: &'a WorkflowDetail,
    task: &WorkflowViewTask,
) -> Option<&'a WorkflowBoardEnds> {
    detail.board_ends.get(task.board_id.as_ref()?)
}

/// The Done color of a card on another board than the workflow's home board, in its project or another. `None` for a
/// card of the home board, which the caller draws in the color that board has now.
#[must_use]
pub fn other_board_done_color(detail: &WorkflowDetail, task: &WorkflowViewTask) -> Option<String> {
    if task.board_id.is_some() && task.board_id == detail.home_board_id {
        return None;
    }
    let color = ends_of(detail, task).and_then(|ends| ends.done.as_ref()?.color.clone());
    Some(color.unwrap_or_else(|| DONE_COLOR_FALLBACK.to_owned()))
}

/// A project and one of its boards as "storefront > Bugfix", or the one of the two there is.
#[must_use]
pub fn place_name(project_name: Option<&str>, board_name: Option<&str>) -> Option<String> {
    match (project_name, board_name) {
        (Some(project), Some(board)) => Some(format!("{project} > {board}")),
        (name, None) | (None, name) => name.map(str::to_owned),
    }
}

/// The name of a task's board. `None` in a project with one board.
#[must_use]
pub fn task_board_name<'a>(detail: &'a WorkflowDetail, task: &WorkflowViewTask) -> Option<&'a str> {
    let name = detail.board_names.get(task.board_id.as_ref()?)?;
    Some(name)
}

/// Where a task's card is: its project, and its board when the project has several.
#[must_use]
pub fn task_place_name(detail: &WorkflowDetail, task: &WorkflowViewTask) -> Option<String> {
    let project = detail.project_names.get(&task.project_id);
    place_name(project.map(String::as_str), task_board_name(detail, task))
}

/// Whether the workflow has a task outside of its home project.
#[must_use]
pub fn is_across_projects(detail: &WorkflowDetail) -> bool {
    let mut tasks = detail.tasks.iter();
    tasks.any(|task| task.project_id != detail.home_project_id)
}

/// Whether the name of a task's board says something: with tasks of several projects, or of a project with several boards.
#[must_use]
pub fn is_across_boards(detail: &WorkflowDetail) -> bool {
    let mut tasks = detail.tasks.iter();
    is_across_projects(detail) || tasks.any(|task| task_board_name(detail, task).is_some())
}

/// Where a task is, as one reads it inside the workflow. Within one project the board's own name is enough.
#[must_use]
pub fn place_in_workflow(detail: &WorkflowDetail, task: &WorkflowViewTask) -> Option<String> {
    if is_across_projects(detail) {
        task_place_name(detail, task)
    } else {
        task_board_name(detail, task).map(str::to_owned)
    }
}

#[must_use]
pub fn task_label(task: &WorkflowViewTask) -> String {
    workflow_task_label(task.display_id, &task.title)
}

#[must_use]
pub fn find_task<'a>(detail: &'a WorkflowDetail, key: &str) -> Option<&'a WorkflowViewTask> {
    detail.tasks.iter().find(|task| task.key == key)
}

/// What a task still waits for.
#[must_use]
pub fn pending_blockers<'a>(detail: &'a WorkflowDetail, key: &str) -> Vec<&'a WorkflowViewTask> {
    let links = detail.links.iter().filter(|link| link.blocked_key == key);
    links
        .filter_map(|link| find_task(detail, &link.blocker_key))
        .filter(|blocker| blocker.place != WorkflowTaskPlace::Done)
        .collect()
}

#[must_use]
pub fn waiting_of(detail: &WorkflowDetail, task: &WorkflowViewTask) -> Option<WorkflowWaiting> {
    if task.place != WorkflowTaskPlace::Todo || detail.workflow.state == WorkflowState::Draft {
        return None;
    }
    let mut pending: Vec<String> = pending_blockers(detail, &task.key)
        .into_iter()
        .map(task_label)
        .collect();
    let mut unnamed = 0.0;
    while unnamed < task.unnamed_blocker_count.get() {
        pending.push(UNNAMED_BLOCKER_LABEL.to_owned());
        unnamed += 1.0;
    }
    let waiting = waiting_label(&pending, detail.workflow.state == WorkflowState::Paused);
    Some(WorkflowWaiting {
        label: waiting.label.show(),
        paused: waiting.paused,
    })
}

#[must_use]
pub fn can_wait(task: &WorkflowViewTask) -> bool {
    matches!(
        task.place,
        WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo
    )
}

#[must_use]
pub fn can_block(task: &WorkflowViewTask) -> bool {
    task.place != WorkflowTaskPlace::Done
}

/// Whether the blocker already waits for the blocked one, over however many links.
#[must_use]
pub fn would_loop(detail: &WorkflowDetail, blocker_key: &str, blocked_key: &str) -> bool {
    let mut stack = vec![blocker_key];
    let mut seen = HashSet::new();
    while let Some(current) = stack.pop() {
        if current == blocked_key {
            return true;
        }
        if seen.insert(current) {
            let before = detail
                .links
                .iter()
                .filter(|link| link.blocked_key == current);
            stack.extend(before.map(|link| link.blocker_key.as_str()));
        }
    }
    false
}

/// Why a task cannot be made to wait for another. `None` when it can.
#[must_use]
pub fn link_refusal(
    detail: &WorkflowDetail,
    blocker_key: &str,
    blocked_key: &str,
) -> Option<String> {
    let (Some(blocker), Some(blocked)) = (
        find_task(detail, blocker_key),
        find_task(detail, blocked_key),
    ) else {
        return Some(task_gone_refusal());
    };
    let is_linked = || {
        let mut links = detail.links.iter();
        links.any(|link| link.blocker_key == blocker_key && link.blocked_key == blocked_key)
    };
    let refusal = if blocker_key == blocked_key {
        refusals::self_link()
    } else if !can_wait(blocked) {
        refusals::cannot_wait(&task_label(blocked))
    } else if !can_block(blocker) {
        refusals::blocker_done(&task_label(blocker))
    } else if is_linked() {
        refusals::already_waits(&task_label(blocked), &task_label(blocker))
    } else if would_loop(detail, blocker_key, blocked_key) {
        refusals::closes_loop()
    } else {
        return None;
    };
    Some(refusal.show())
}

#[must_use]
pub fn unlink_refusal(
    detail: &WorkflowDetail,
    blocker_key: &str,
    blocked_key: &str,
) -> Option<String> {
    let (Some(blocker), Some(blocked)) = (
        find_task(detail, blocker_key),
        find_task(detail, blocked_key),
    ) else {
        return Some(task_gone_refusal());
    };
    if blocker.place == WorkflowTaskPlace::Done {
        return Some(refusals::unlink_done_changes_nothing(&task_label(blocker)).show());
    }
    (!can_wait(blocked))
        .then(|| refusals::unlink_started_changes_nothing(&task_label(blocked)).show())
}

#[must_use]
pub fn add_blocker_refusal(task: &WorkflowViewTask) -> Option<String> {
    (!can_wait(task)).then(|| refusals::cannot_wait(&task_label(task)).show())
}

#[must_use]
pub fn remove_refusal(task: &WorkflowViewTask) -> Option<String> {
    (task.place == WorkflowTaskPlace::Done).then(|| refusals::done_stays(&task_label(task)).show())
}

fn current_step(task: &WorkflowViewTask) -> Option<usize> {
    let mut steps = task.steps.iter();
    steps.position(|step| step.state == WorkflowRouteStepState::Current)
}

/// How many steps of its route a task has reached, the current one too.
#[must_use]
pub fn reached_step_count(task: &WorkflowViewTask) -> usize {
    match task.place {
        WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo => 0,
        WorkflowTaskPlace::Done => task.steps.len(),
        WorkflowTaskPlace::Working => current_step(task).map_or(0, |index| index + 1),
    }
}

#[must_use]
pub fn step_refusal(task: &WorkflowViewTask, step_index: usize) -> Option<String> {
    if task.place == WorkflowTaskPlace::Done {
        return Some(refusals::done_stays(&task_label(task)).show());
    }
    if step_index >= reached_step_count(task) {
        return None;
    }
    let current = current_step(task).and_then(|index| task.steps.get(index));
    let column_name = current.map_or_else(|| t!("its column"), |step| step.name.clone());
    Some(refusals::step_reached(&task_label(task), &column_name).show())
}

/// The columns of a route after one step was switched on or off.
///
/// # Errors
///
/// Says why when no column would be left.
pub fn toggled_route(
    steps: &[WorkflowRouteStep],
    swimlane_id: &str,
) -> Result<Vec<String>, String> {
    let is_kept = |step: &&WorkflowRouteStep| {
        let is_skipped = step.state == WorkflowRouteStepState::Skipped;
        is_skipped == (step.swimlane_id == swimlane_id)
    };
    let kept = steps.iter().filter(is_kept);
    let columns: Vec<String> = kept.map(|step| step.swimlane_id.clone()).collect();
    if columns.is_empty() {
        return Err(refusals::route_empty().show());
    }
    Ok(columns)
}

/// What a task could be made to wait for.
#[must_use]
pub fn blocker_candidates<'a>(detail: &'a WorkflowDetail, key: &str) -> Vec<&'a WorkflowViewTask> {
    let others = detail.tasks.iter().filter(|candidate| candidate.key != key);
    others
        .filter(|candidate| link_refusal(detail, &candidate.key, key).is_none())
        .collect()
}

fn depth_of<'a>(
    key: &'a str,
    blockers_of: &HashMap<&'a str, Vec<&'a str>>,
    depths: &mut HashMap<&'a str, usize>,
    visiting: &mut HashSet<&'a str>,
) -> usize {
    if let Some(known) = depths.get(key) {
        return *known;
    }
    if !visiting.insert(key) {
        return 0;
    }
    let blockers = blockers_of.get(key).into_iter().flatten();
    let depth = blockers
        .map(|blocker| depth_of(blocker, blockers_of, depths, visiting) + 1)
        .max()
        .unwrap_or(0);
    visiting.remove(key);
    depths.insert(key, depth);
    depth
}

/// The tasks in the groups that can start together.
#[must_use]
pub fn run_order(detail: &WorkflowDetail) -> Vec<Vec<&WorkflowViewTask>> {
    let mut blockers_of: HashMap<&str, Vec<&str>> = HashMap::new();
    for link in &detail.links {
        blockers_of
            .entry(&link.blocked_key)
            .or_default()
            .push(&link.blocker_key);
    }
    let mut depths = HashMap::new();
    let mut visiting = HashSet::new();
    let mut groups: Vec<Vec<&WorkflowViewTask>> = Vec::new();
    for task in &detail.tasks {
        let depth = depth_of(&task.key, &blockers_of, &mut depths, &mut visiting);
        if groups.len() <= depth {
            groups.resize_with(depth + 1, Vec::new);
        }
        if let Some(group) = groups.get_mut(depth) {
            group.push(task);
        }
    }
    groups.retain(|group| !group.is_empty());
    groups
}

/// The first task to run, of those a search leaves.
#[must_use]
pub fn first_in_run_order(
    detail: &WorkflowDetail,
    visible_keys: Option<&HashSet<String>>,
) -> Option<String> {
    let mut tasks = run_order(detail).into_iter().flatten();
    let first = tasks.find(|task| visible_keys.is_none_or(|visible| visible.contains(&task.key)));
    first.map(|task| task.key.clone())
}
