//! What the agents of a workflow's tasks do now, for its row in the list and its header.

use dioxus::prelude::*;
use kangentic_shared_types::{ActivityReason, ActivityState, WorkflowSummary};
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_followed;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::board::activity_reason_start::SettledReasonStarts;

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::progress::workflow_live_tasks::{
    TaskSession, WorkflowLiveState, WorkflowTaskSession, workflow_live_state,
};

/// The start of this minute, in milliseconds since 1970: `useMinuteNow`.
#[must_use]
pub fn use_minute_now(app: &WorkflowsApp) -> i64 {
    let (minutes, read) = (app.minutes.clone(), app.minutes.clone());
    use_followed(
        move |changed| {
            let place = minutes.subscribe(move || changed());
            vec![Subscription::new(move || drop(place))]
        },
        move || read.minute_now(),
    )
}

/// The starts that have lasted long enough to show: `useSettledReasonStarts`.
fn use_settled_reason_starts(app: &WorkflowsApp, start_times: Vec<i64>) -> SettledReasonStarts {
    let mut settled = use_signal(SettledReasonStarts::default);
    let mut different = start_times;
    different.sort_unstable();
    different.dedup();
    let app = app.clone();
    use_effect_on(different, move |start_times| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a time in whole milliseconds"
        )]
        let now = app.board.others.local_time().now as i64;
        let waits = SettledReasonStarts::waits(start_times, now).into_iter();
        let timers = waits.filter_map(|(started_at, wait)| {
            Timeout::new(i32::try_from(wait).unwrap_or(i32::MAX), move || {
                if !settled.peek().has(started_at) {
                    settled.write().settle(started_at);
                }
            })
        });
        timers.collect::<Vec<_>>()
    });
    settled()
}

/// One task's session, as far as its line needs it.
type Seen = (
    String,
    TaskSession,
    Option<ActivityState>,
    Option<Shared<ActivityReason>>,
);

#[must_use]
pub fn use_workflow_live_state(summary: &WorkflowSummary) -> WorkflowLiveState {
    let app = use_workflows_app();
    let task_ids: Vec<String> = summary.board_tasks.keys().cloned().collect();
    let seen = use_shown(&SESSIONS, task_ids, |state, task_ids| {
        let of_task = |task_id: &String| -> Option<Seen> {
            let session = state.session_by_task_id.get(task_id)?;
            let task_session = TaskSession {
                status: session.status,
                suspended_by: session.suspended_by.clone().flatten(),
            };
            Some((
                session.id.clone(),
                task_session,
                state.session_activity.get(&session.id).copied(),
                state.session_activity_reason.get(&session.id).cloned(),
            ))
        };
        task_ids.iter().map(of_task).collect::<Vec<_>>()
    });
    let started: Vec<Option<i64>> = seen
        .iter()
        .map(|seen| {
            let (session_id, _, _, reason) = seen.as_ref()?;
            app.reasons.peek_reason_start(session_id, reason.as_deref())
        })
        .collect();
    let settled = use_settled_reason_starts(&app, started.iter().copied().flatten().collect());
    let now = use_minute_now(&app);
    let tasks = summary.board_tasks.iter().zip(seen).zip(started);
    let tasks = tasks.map(|(((task_id, task), seen), started_at)| {
        let (session, activity, reason) = match seen {
            Some((_, session, activity, reason)) => (Some(session), activity, reason),
            None => (None, None, None),
        };
        #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds")]
        let reason_started_at = started_at.map(|started_at| started_at as f64);
        WorkflowTaskSession {
            task_id: task_id.clone(),
            display_id: task.display_id,
            session,
            activity,
            reason: reason.map(|reason| (*reason).clone()),
            reason_started_at,
            reason_settled: started_at.is_some_and(|started_at| settled.has(started_at)),
        }
    });
    let tasks: Vec<WorkflowTaskSession> = tasks.collect();
    #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds")]
    let time = LocalTime {
        now: now as f64,
        ..app.board.others.local_time()
    };
    workflow_live_state(summary.task_count, summary.done_count, &tasks, &time)
}
