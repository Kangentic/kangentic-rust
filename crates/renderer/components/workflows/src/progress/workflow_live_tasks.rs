//! Which tasks of a workflow have an agent at work or waiting for the person.

use kangentic_shared_types::{
    ActivityReason, ActivityState, Number, OrUnknown, SessionStatus, SuspendedBy,
};
use kangentic_ui_board::activity::activity_line::{
    ActivityLine, ActivityLineInput, ActivityLineState, activity_line, is_live_line,
};
use kangentic_ui_hooks::format::datetime::LocalTime;

use crate::progress::workflow_progress::ProgressCounts;

/// What of a session its line needs.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskSession {
    pub status: SessionStatus,
    pub suspended_by: Option<OrUnknown<SuspendedBy>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowTaskSession {
    pub task_id: String,
    pub display_id: Number,
    pub session: Option<TaskSession>,
    pub activity: Option<ActivityState>,
    pub reason: Option<ActivityReason>,
    pub reason_started_at: Option<f64>,
    pub reason_settled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowLiveTask {
    pub task_id: String,
    pub display_id: Number,
    pub line: ActivityLine,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowLiveState {
    pub counts: ProgressCounts,
    /// Those that wait for the person come first, the longest wait before the others.
    pub live: Vec<WorkflowLiveTask>,
}

fn live_line(task: &WorkflowTaskSession, time: &LocalTime) -> Option<ActivityLine> {
    let session = task.session.as_ref()?;
    if session.status != SessionStatus::Running {
        return None;
    }
    let input = ActivityLineInput {
        status: session.status,
        activity: task.activity,
        reason: task.reason.clone(),
        suspended_by: session.suspended_by.as_ref().and_then(OrUnknown::known),
        exited_at: None,
        is_command_terminal: false,
        reason_started_at: task.reason_started_at,
        reason_settled: task.reason_settled,
    };
    Some(activity_line(&input, time)).filter(is_live_line)
}

#[must_use]
pub fn workflow_live_state(
    total: Number,
    done: Number,
    tasks: &[WorkflowTaskSession],
    time: &LocalTime,
) -> WorkflowLiveState {
    let live = tasks.iter().filter_map(|task| {
        Some(WorkflowLiveTask {
            task_id: task.task_id.clone(),
            display_id: task.display_id,
            line: live_line(task, time)?,
        })
    });
    let mut live: Vec<WorkflowLiveTask> = live.collect();
    let waits = |task: &WorkflowLiveTask| task.line.state == ActivityLineState::NeedsYou;
    live.sort_by(|left, right| {
        let since = |task: &WorkflowLiveTask| task.line.wait_since.unwrap_or(0.0);
        let by_state = waits(right).cmp(&waits(left));
        by_state.then_with(|| since(left).total_cmp(&since(right)))
    });
    let needs_you = live.iter().filter(|task| waits(task)).count();
    let counts = ProgressCounts::new(total, done, live.len() - needs_you, needs_you);
    WorkflowLiveState { counts, live }
}
