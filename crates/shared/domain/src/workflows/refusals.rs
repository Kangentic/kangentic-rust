use kangentic_i18n::{Text, text};
use kangentic_shared_types::Number;

/// Declares a function for each text. A placeholder of the text comes after its parameter.
macro_rules! refusals {
    ($($name:ident($($parameter:ident: $placeholder:ident),*) = $english:literal;)+) => {$(
        #[doc = $english]
        #[must_use]
        pub fn $name($($parameter: &str),*) -> Text {
            text!($english $(, $placeholder = $parameter)*)
        }
    )+};
}

refusals! {
    cannot_wait(label: label) = "{label} has started. Only a task in To Do can wait for another.";
    no_blocker_candidates() = "No task it can wait for.";
    blocker_done(label: label) = "{label} is done. Waiting for it changes nothing.";
    cannot_join_done(label: label) = "{label} is done. Only a task not yet in Done can join a workflow.";
    in_another_workflow(label: label) = "{label} is already in a workflow.";
    self_link() = "A task cannot wait for itself.";
    already_waits(blocked_label: blockedLabel, blocker_label: blockerLabel) = "{blockedLabel} already waits for {blockerLabel}.";
    closes_loop() = "That link closes a loop. A workflow's links cannot go in a circle.";
    unlink_done_changes_nothing(label: label) = "{label} is done. Removing the link changes nothing.";
    unlink_started_changes_nothing(label: label) = "{label} has started. Removing the link changes nothing.";
    done_stays(label: label) = "{label} is done and stays with its workflow.";
    route_empty() = "A task visits at least one column.";
    step_reached(label: label, column_name: columnName) = "{label} has reached {columnName}. Only the columns after it can change.";
    board_wait(column_name: columnName) = "Only a person moves a card out of {columnName}.";
    wait_skipped(column_name: columnName) = "Turn on Run for {columnName} to wait there.";
    wait_in_skip(column_name: columnName) = "{columnName} is in skip, so it cannot also be in wait. Take it out of one list.";
    wait_ends(first_name: firstName, done_name: doneName) = "Only a column between {firstName} and {doneName} can be in wait.";
    wait_off_route(column_name: columnName, label: label, route_first: routeFirst, route_last: routeLast) = "{columnName} is not on {label}'s route, which runs {routeFirst} to {routeLast}.";
    plan_passed(label: label, column_name: columnName) = "{label} has passed {columnName}. Its plan approval can no longer change.";
    plan_done(label: label) = "{label} is done. Its plan approval can no longer change.";
    plan_step_passed(column_name: columnName) = "It has passed {columnName}, so it can no longer change.";
    plan_step_follows(column_name: columnName) = "Follows {columnName}. A task has one plan approval.";
    wait_plan_step_automatic(column_name: columnName) = "{columnName} runs in plan mode, so a Wait there is manual plan approval. Pass planApproval \"manual\", or take {columnName} out of wait.";
    plan_approval_value() = "planApproval must be \"automatic\", \"manual\", or null.";
    plan_approval_per_task() = "planApproval is set per task now. Put planApproval on each task entry.";
    not_in_workflow(label: label) = "{label} is not in a workflow. Its column's Plan approval decides; change that with kangentic_update_column.";
    agent_working() = "Available when the workflow agent finishes";
    locked(label: label, workflow_title: workflowTitle) = "{label} is locked while {workflowTitle} runs.";
    to_do_needs_remove(label: label, workflow_title: workflowTitle) = "{label} is in {workflowTitle}. To send it back to To Do and keep its links, pause the workflow and call kangentic_send_workflow_task_to_todo.";
    pause_to_move() = "Pause the workflow to move tasks.";
    paused_for_agents(label: label, workflow_title: workflowTitle) = "{label} is in {workflowTitle}, which is paused. Resume it to move its tasks.";
    wait_not_on_board(label: label, column_name: columnName) = "{label} waits in {columnName}, and that board has no {columnName} column. Remove the wait first.";
    hidden_board(workflow_title: workflowTitle, boards: boards) = "{workflowTitle} has tasks on {boards}, whose SSH host was removed. Add the host again to resume it.";
    no_task_hold(label: label, workflow_title: workflowTitle) = "{label} is in {workflowTitle}, so its automations cannot be paused. To review its plan, set planApproval to manual. To wait on something outside, end a turn on the \"Needs owner:\" line. If it must never start on its own, leave it out of the workflow. To stop work, pause the workflow.";
    remove_first(label: label, workflow_title: workflowTitle) = "Remove {label} from {workflowTitle} first.";
    not_found(workflow_selector: workflowSelector) = "No workflow \"{workflowSelector}\" in this project.";
}

/// How a text names a task: `#12`, or its title in quotes when it has no number yet.
#[must_use]
pub fn workflow_task_label(display_id: Option<Number>, title: &str) -> String {
    match display_id {
        Some(display_id) if display_id.get() != 0.0 => format!("#{display_id}"),
        _ => format!("\"{title}\""),
    }
}
