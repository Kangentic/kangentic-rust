//! `turn-wait-tools.ts`: an agent waits until another agent finishes its turn.

use std::sync::Arc;

use jiff::Timestamp;
use kangentic_agent_common::clock::Clock;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{MessageTarget, SentSessionMessageRepository};
use kangentic_mcp_server::schema::{SchemaExt, number, object, one_of, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_shared_domain::js::{stringify_pretty, to_iso_string};
use kangentic_shared_types::Number;
use serde::Deserialize;
use serde_json::json;

use crate::request::context::in_database;
use crate::request::forward::project_selector;
use crate::request::handler_helpers::Annotate;
use crate::request::project_resolver::{RequestResolver, ResolvedProject};
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::agent_sessions::AgentSessions;
use crate::tools::session_send::SessionSends;
use crate::tools::steering_tools::{AgentOfTask, DesignAgent, SteeringTools, no_such_task};
use crate::tools::turn_wait::{
    TURN_WAIT_MAX_TIMEOUT_MS, TurnTarget, TurnWaitOptions, TurnWaitOutcome, TurnWaitResult,
    clamp_turn_wait_timeout, wait_for_turn_end,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    task_id: Option<String>,
    agent: Option<AgentOfTask>,
    since: Option<Number>,
    timeout_ms: Option<Number>,
}

/// A task's own agent, or its Design agent.
struct Waited {
    sends: Arc<SessionSends>,
    sessions: Arc<dyn AgentSessions>,
    design_agent: Option<Arc<dyn DesignAgent>>,
    project_id: String,
    task_id: String,
}

impl TurnTarget for Waited {
    fn current_session(&self) -> Option<String> {
        match &self.design_agent {
            Some(design_agent) => design_agent.live_session(&self.task_id),
            None => self.sessions.live_session_of_task(&self.task_id),
        }
    }

    fn arriving(&self) -> bool {
        self.design_agent
            .as_ref()
            .is_some_and(|design_agent| design_agent.arriving(&self.project_id, &self.task_id))
    }

    fn pending_sends(&self, session_id: &str) -> usize {
        self.sends.pending_for(session_id)
    }

    fn last_entered_at(&self, session_id: &str) -> Option<i64> {
        self.sends.last_entered_at(session_id)
    }
}

/// What the agent reads: a sentence, and the same as JSON.
#[must_use]
pub fn describe_turn_wait(who: &str, result: &TurnWaitResult) -> String {
    let ended_at = result
        .turn_ended_at
        .and_then(|ended_at| Timestamp::from_millisecond(ended_at as i64).ok())
        .map(to_iso_string);
    let lead = match result.outcome {
        TurnWaitOutcome::Idle => {
            let at = ended_at
                .as_ref()
                .map(|at| format!(" at {at}"))
                .unwrap_or_default();
            format!("{who} finished its turn{at} and is idle.")
        }
        TurnWaitOutcome::Permission => {
            format!("{who} is waiting on a question or a permission prompt for the owner.")
        }
        TurnWaitOutcome::Exited => format!("{who} exited."),
        TurnWaitOutcome::NotRunning => {
            format!("{who} is not running, and no start or message is on its way to it.")
        }
        TurnWaitOutcome::Timeout if result.is_aborted => {
            format!("The wait for {who} was cancelled.")
        }
        TurnWaitOutcome::Timeout => {
            let progress = if result.turn_started {
                "one is in progress"
            } else {
                "no turn has started since the reference time"
            };
            format!("{who} has not finished a turn yet ({progress}). Call again to keep waiting.")
        }
    };
    let reading = json!({
        "outcome": result.outcome,
        "state": result.state,
        "sessionId": result.session_id,
        "turnEndedAt": ended_at,
        "turnStarted": result.turn_started,
        "pendingSends": result.pending_sends,
        "waitedMs": result.waited_ms,
    });
    format!("{lead}\n{}", stringify_pretty(&reading))
}

/// Since when a turn that ends counts, when the call does not say: since the caller's newest message to the
/// agent went in, or since now.
fn reference_time(
    tools: &SteeringTools,
    clock: &dyn Clock,
    project: &ResolvedProject,
    task_id: &str,
    is_design: bool,
    session_id: Option<&str>,
) -> Result<i64, crate::error::ToolError> {
    let target = if is_design {
        Some(MessageTarget::DesignAgent { task_id })
    } else {
        session_id.map(|session_id| MessageTarget::TaskAgent { session_id })
    };
    let landed_at = in_database(&*project.context, |connection| match target {
        Some(target) => SentSessionMessageRepository::new(connection, &SystemStamps)
            .newest_landed_at(target, tools.caller_session_id.as_deref()),
        None => Ok(None),
    })?;
    let entered_at = session_id.and_then(|session_id| tools.sends.last_entered_at(session_id));
    Ok(match landed_at {
        Some(landed_at) => landed_at.min(entered_at.unwrap_or(landed_at)),
        None => clock.now_ms(),
    })
}

async fn wait_for_turn(
    tools: SteeringTools,
    clock: Arc<dyn Clock>,
    call: ToolCall,
    project: ResolvedProject,
) -> Answer {
    let input: Input = call.parse()?;
    let is_design = input.agent == Some(AgentOfTask::Design);
    let reference = input
        .task_id
        .or_else(|| tools.caller_task_id().filter(|_| is_design));
    let Some(reference) = reference.filter(|reference| !reference.is_empty()) else {
        return Ok(ToolResult::error(if is_design {
            "Name the task whose Design agent to wait on with taskId."
        } else {
            "Name the task whose agent to wait on with taskId."
        }));
    };
    let Some(task) = project.context.task(&reference)? else {
        return Ok(no_such_task(&reference));
    };
    let which = if is_design { "Design agent" } else { "agent" };
    let who = format!("Task #{}'s {which}", task.display_id);
    let design_agent = tools.design_agent.clone().filter(|_| is_design);
    if is_design && design_agent.is_none() {
        return Ok(ToolResult::error(format!("{who} cannot be read here.")));
    }
    let target = Waited {
        sends: Arc::clone(&tools.sends),
        sessions: Arc::clone(&tools.sessions),
        design_agent,
        project_id: project.project_id.clone(),
        task_id: task.id.clone(),
    };
    let session_now = target.current_session();
    if session_now.is_some() && session_now == tools.caller_session_id {
        return Ok(ToolResult::error(
            "Refused: you cannot wait on your own turn, which cannot end while you wait. Wait on another agent.",
        ));
    }
    let since = match input.since {
        Some(since) => since.get(),
        None => {
            let session_id = session_now.as_deref();
            reference_time(&tools, &*clock, &project, &task.id, is_design, session_id)? as f64
        }
    };
    let options = TurnWaitOptions {
        since,
        timeout: clamp_turn_wait_timeout(input.timeout_ms.map(Number::get)),
        cancelled: call.cancelled,
    };
    let result = wait_for_turn_end(&*tools.sessions, &target, &*clock, options).await;
    Ok(ToolResult::text(describe_turn_wait(&who, &result)))
}

pub fn register(
    toolbox: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    tools: &SteeringTools,
    clock: &Arc<dyn Clock>,
) {
    let (tools, clock) = (tools.clone(), Arc::clone(clock));
    toolbox.add_in_project(
        resolver,
        Definition::new("kangentic_wait_for_turn")
            .description(
                "Wait until a task's agent, or its Design agent (agent: \"design\"), finishes its turn, \
                and say how: \"idle\" (the turn ended), \"permission\" (it waits on a question or an \
                approval from the owner), \"exited\", \"not_running\", or \"timeout\". Use it after \
                kangentic_send_session_message instead of polling saves, transcripts or \
                kangentic_list_sessions, which do not say whether the agent is still working. Only a turn \
                that ends at or after `since` counts, so an agent that is idle because it has not started \
                on your message keeps you waiting. Unset, `since` is when your newest message to that \
                agent went in, or the call's own start. A message still on its way to the agent (its \
                start, a held \"idle\" send, a paste) keeps the wait going. Waits at most 45 s per call: \
                call it again to keep waiting. Works on SSH projects. You cannot wait on your own turn.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID). With agent \
                            \"design\", leave it out to mean your own task.",
                        ),
                    )
                    .field(
                        "agent",
                        one_of(["task", "design"]).optional().describe(
                            "Which of the task's agents to wait on. \"task\" (default) is its own \
                            agent. \"design\" is its Design agent, which draws its designs.",
                        ),
                    )
                    .field(
                        "since",
                        number().int().optional().describe(
                            "Epoch milliseconds. Only a turn that ends at or after this counts. \
                            Defaults to when your newest message to that agent went in, else the \
                            call's start.",
                        ),
                    )
                    .field(
                        "timeoutMs",
                        number()
                            .int()
                            .positive()
                            .max(TURN_WAIT_MAX_TIMEOUT_MS)
                            .optional()
                            .describe("Longest wait in ms (default 30000, at most 45000)."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Annotate::OtherProjects,
        move |call, project| wait_for_turn(tools.clone(), Arc::clone(&clock), call, project),
    );
}
