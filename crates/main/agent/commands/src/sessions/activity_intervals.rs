//! When an agent worked and when it waited: `activity-interval-commands.ts`.

use kangentic_activity_tracking::{ActivityIntervalStore, IntervalAgent, SessionActivityInterval};
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};

use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_resolver::resolve_task;

const DESIGN_ONLY_NOTE: &str =
    "No intervals for the task's own agent. Its Design agent has some: pass agent \"design\".";

/// `get_activity_intervals`
pub(crate) fn get_activity_intervals(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let database = context.database()?;
    let store = ActivityIntervalStore::new(&database);
    let failed = |error| CommandError::App(Box::new(error));
    let agent = match params.text("agent") {
        Some("design") => IntervalAgent::Design,
        _ => IntervalAgent::Task,
    };
    let (intervals, scope, task_agent, only_design) =
        if let Some(session_id) = params.id("sessionId") {
            let intervals = store.for_session(&session_id).map_err(failed)?;
            (intervals, format!("session {session_id}"), None, false)
        } else {
            let own_task = || {
                let is_design = agent == IntervalAgent::Design;
                context.caller.task_id.as_deref().filter(|_| is_design)
            };
            let task_id = params.text("taskId").or_else(own_task);
            let Some(task_id) = task_id.filter(|id| !id.is_empty()) else {
                return decline("Provide either taskId or sessionId");
            };
            let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
                return decline(format!("Task \"{task_id}\" not found"));
            };
            let intervals = store.for_task(&task.id, agent).map_err(failed)?;
            let has_design_rows = || {
                let rows = store.for_task(&task.id, IntervalAgent::Design);
                rows.map(|rows| !rows.is_empty())
            };
            let only_design = intervals.is_empty()
                && agent == IntervalAgent::Task
                && has_design_rows().map_err(failed)?;
            let whose = match agent {
                IntervalAgent::Design => "the Design agent of ",
                IntervalAgent::Task => "",
            };
            (
                intervals,
                format!("{whose}task {}", task.id),
                Some(agent),
                only_design,
            )
        };
    let now = context.now_ms();
    let (mut active, mut idle) = (0.0, 0.0);
    let mut open = Vec::new();
    for interval in &intervals {
        let is_active = interval.disposition.as_str() == "active";
        match interval.duration_ms {
            Some(duration) if is_active => active += duration.get(),
            Some(duration) => idle += duration.get(),
            None => open.push(open_interval(interval, now)),
        }
    }
    let (active, idle) = (Number::new(active), Number::new(idle));
    let note = if only_design {
        format!(" {DESIGN_ONLY_NOTE}")
    } else {
        String::new()
    };
    let message = format!(
        "{} interval(s) for {scope} ({active}ms active, {idle}ms idle, {} open){note}",
        intervals.len(),
        open.len()
    );
    let mut data = Map::new();
    if let Some(agent) = task_agent {
        data.insert("agent".to_owned(), json!(agent.as_str()));
    }
    data.insert("intervals".to_owned(), json!(intervals));
    data.insert(
        "totals".to_owned(),
        json!({ "activeMs": active, "idleMs": idle }),
    );
    data.insert("openIntervals".to_owned(), Value::Array(open));
    if only_design {
        data.insert("note".to_owned(), json!(DESIGN_ONLY_NOTE));
    }
    Ok(CommandResponse::told(message, Value::Object(data)))
}

fn open_interval(interval: &SessionActivityInterval, now: f64) -> Value {
    json!({
        "sessionId": interval.session_id,
        "disposition": interval.disposition,
        "state": interval.state,
        "reasonKind": interval.reason_kind,
        "startedMs": interval.started_ms,
        "startedAt": interval.started_at,
        "liveElapsedMs": Number::new(now - interval.started_ms.get()),
    })
}
