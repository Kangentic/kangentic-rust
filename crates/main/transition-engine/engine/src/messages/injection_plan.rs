//! What a move does to a running agent: which command it is sent, whether its delivery can be confirmed, and
//! whether the agent has to restart first.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::{RepositoryError, resolve_own_session_record};
use kangentic_pty_lifecycle::terminal_submit::{
    CommandVerifier, InjectionCommand, InjectionVerifyMode,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    DEFAULT_AGENT, Number, PermissionMode, SessionRecord, SessionUsage, StoredCliTarget,
    SubmissionContext, SubmissionContextCommandInjectionMode, SubmissionContextType, Swimlane,
    Task,
};
use serde::{Deserialize, Serialize};

use crate::StoredMode;
use crate::agent::{Agent, ResumePromptDelivery, SubmissionVerifier};
use crate::project_rows::{ProjectRows, caught};
use crate::spawn::spawn_preamble::{
    SpawnPreambleProjectDefaults, project_model_defaults_apply, resolve_effective_permission_mode,
};
use crate::spawn::spawn_progress::SpawnPhase;

/// How long a session's row is used before it is read again.
const RECORD_RERESOLVE_TTL_MS: f64 = 250.0;

/// What a session last said of its effort.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportedEffort {
    pub live_effort: Option<String>,
    pub first_reported_effort: Option<String>,
}

/// What the running sessions report.
pub trait EffortReports {
    /// `getUsageCache()[sessionId]`
    fn usage(&self, session_id: &str) -> Option<SessionUsage>;

    /// `getFirstReportedEffort`
    fn first_reported_effort(&self, session_id: &str) -> Option<String>;
}

#[must_use]
pub fn resolve_reported_effort(
    reports: &dyn EffortReports,
    session_id: Option<&str>,
) -> ReportedEffort {
    let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
        return ReportedEffort::default();
    };
    ReportedEffort {
        live_effort: reports
            .usage(session_id)
            .and_then(|usage| usage.model.effort),
        first_reported_effort: reports.first_reported_effort(session_id),
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SourceEffortInput<'a> {
    pub task_effort_override: Option<&'a str>,
    pub live_effort: Option<&'a str>,
    pub first_reported_effort: Option<&'a str>,
    /// The effort the session was started with.
    pub applied_effort: Option<&'a str>,
    pub target_effort: Option<&'a str>,
}

/// The effort the agent works at now. A CLI can report another name for the one it was started with, so an
/// agent that was started at the target and has reported the same level since is at the target.
#[must_use]
pub fn resolve_source_effort<'a>(input: &SourceEffortInput<'a>) -> Option<&'a str> {
    if input.task_effort_override.is_some() {
        return input.task_effort_override;
    }
    let was_launched_at_target =
        input.target_effort.is_some() && input.target_effort == input.applied_effort;
    if was_launched_at_target && input.live_effort == input.first_reported_effort {
        return input.target_effort;
    }
    input.live_effort.or(input.applied_effort)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InjectionRestartReason {
    Model,
    Effort,
    PlanMode,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RestartInput<'a> {
    pub source_model: Option<&'a str>,
    pub target_model: Option<&'a str>,
    pub source_effort: Option<&'a str>,
    pub target_effort: Option<&'a str>,
    /// `None` when the plan mode does not matter, for either of the two.
    pub source_plan_mode: Option<bool>,
    pub target_plan_mode: Option<bool>,
    pub resume_keeps_session_model: bool,
}

/// Why the agent has to restart to get the settings of its new column. `None` when it can go on.
#[must_use]
pub fn resolve_restart_reason(input: &RestartInput<'_>) -> Option<InjectionRestartReason> {
    if !input.resume_keeps_session_model {
        if input.target_model.is_some() && input.target_model != input.source_model {
            return Some(InjectionRestartReason::Model);
        }
        if input.target_effort.is_some() && input.target_effort != input.source_effort {
            return Some(InjectionRestartReason::Effort);
        }
    }
    let crosses_plan_mode = input
        .source_plan_mode
        .zip(input.target_plan_mode)
        .is_some_and(|(source, target)| source != target);
    crosses_plan_mode.then_some(InjectionRestartReason::PlanMode)
}

/// Whether the session is in plan mode, and the app's own permission mode.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanModeFacts {
    pub reported: bool,
    pub global_permission_mode: StoredMode,
}

/// The plan mode now and in the new column. `None` when it does not matter.
fn resolve_plan_boundary(input: &InjectionPlanInput<'_>) -> Option<(bool, bool)> {
    let plan_mode = input.plan_mode?;
    if !input.agent?.stated_permission_mode_wins_on_resume() {
        return None;
    }
    let target_mode = resolve_effective_permission_mode(
        input.task.permission_mode.as_ref(),
        input.to_lane?.permission_mode.as_ref(),
        &plan_mode.global_permission_mode,
    );
    // The app's default mode names none, so a restart would not leave plan mode either.
    if target_mode == PermissionMode::Default {
        return None;
    }
    Some((plan_mode.reported, target_mode == PermissionMode::Plan))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSettings {
    pub target_model: Option<String>,
    pub target_effort: Option<String>,
}

/// The model and effort a task has in a column: its own, then the column's, then the project's.
#[must_use]
pub fn resolve_target_settings(
    task: &Task,
    lane: Option<&Swimlane>,
    project: Option<&SpawnPreambleProjectDefaults>,
) -> TargetSettings {
    let project_agent = project.and_then(|project| project.default_agent.as_deref());
    let target_agent = task
        .agent_override
        .as_deref()
        .or(lane.and_then(|lane| lane.agent_override.as_deref()))
        .or(project_agent)
        .unwrap_or(DEFAULT_AGENT);
    let project = project.filter(|_| project_model_defaults_apply(target_agent, project_agent));
    let model = task
        .model_override
        .as_ref()
        .or(lane.and_then(|lane| lane.model_override.as_ref()))
        .or(project.and_then(|project| project.default_model.as_ref()));
    let effort = task
        .effort_override
        .as_ref()
        .or(lane.and_then(|lane| lane.effort_override.as_ref()))
        .or(project.and_then(|project| project.default_effort.as_ref()));
    TargetSettings {
        target_model: model.cloned(),
        target_effort: effort.cloned(),
    }
}

/// What the card shows while the agent restarts.
#[must_use]
pub const fn restart_phase_for(reason: InjectionRestartReason) -> SpawnPhase {
    match reason {
        InjectionRestartReason::Model => SpawnPhase::SwitchingModel,
        InjectionRestartReason::Effort | InjectionRestartReason::PlanMode => {
            SpawnPhase::ApplyingSettings
        }
    }
}

#[derive(Clone, Copy)]
pub struct InjectionPlanInput<'a> {
    pub agent: Option<&'a dyn Agent>,
    pub rows: Option<&'a Rc<dyn ProjectRows>>,
    pub timers: &'a Rc<Timers>,
    pub task: &'a Task,
    pub to_lane: Option<&'a Swimlane>,
    pub project: Option<&'a SpawnPreambleProjectDefaults>,
    pub auto_command: Option<&'a str>,
    pub reported_effort: &'a ReportedEffort,
    /// `None` leaves the plan mode out of it.
    pub plan_mode: Option<&'a PlanModeFacts>,
}

pub struct InjectionPlan {
    pub sequence: Vec<InjectionCommand>,
    pub verifier: Option<CommandVerifier>,
    pub restart_reason: Option<InjectionRestartReason>,
}

/// What a move to a column asks of the running agent. `None` when that is nothing.
///
/// # Errors
/// When the session's row cannot be read.
pub fn prepare_injection_plan(
    input: &InjectionPlanInput<'_>,
) -> Result<Option<InjectionPlan>, RepositoryError> {
    let task = input.task;
    let record = match input.rows {
        Some(rows) => rows.sessions(|sessions| {
            resolve_own_session_record(sessions, task.session_id.as_deref(), &task.id)
        })?,
        None => None,
    };
    let target = resolve_target_settings(task, input.to_lane, input.project);
    let applied = |read: fn(&SessionRecord) -> &Option<String>| {
        record.as_ref().and_then(|row| read(row).as_deref())
    };
    let source_effort = resolve_source_effort(&SourceEffortInput {
        task_effort_override: task.effort_override.as_deref(),
        live_effort: input.reported_effort.live_effort.as_deref(),
        first_reported_effort: input.reported_effort.first_reported_effort.as_deref(),
        applied_effort: applied(|row| &row.applied_effort),
        target_effort: target.target_effort.as_deref(),
    });
    let plan_boundary = resolve_plan_boundary(input);
    let restart_reason = resolve_restart_reason(&RestartInput {
        source_model: task
            .model_override
            .as_deref()
            .or(applied(|row| &row.applied_model)),
        target_model: target.target_model.as_deref(),
        source_effort,
        target_effort: target.target_effort.as_deref(),
        source_plan_mode: plan_boundary.map(|(source, _)| source),
        target_plan_mode: plan_boundary.map(|(_, target)| target),
        resume_keeps_session_model: input.agent.is_some_and(Agent::resume_keeps_session_model),
    });

    let auto_command = js::trim(input.auto_command.unwrap_or_default());
    let sequence: Vec<_> = (!auto_command.is_empty())
        .then(|| command_of(auto_command, input.agent))
        .into_iter()
        .collect();
    if sequence.is_empty() && restart_reason.is_none() {
        return Ok(None);
    }
    let verifier = match (input.agent, input.rows) {
        (Some(agent), Some(rows)) => {
            build_command_injection_verifier(agent, rows, input.timers, &task.id, record)?
        }
        _ => None,
    };
    Ok(Some(InjectionPlan {
        sequence,
        verifier,
        restart_reason,
    }))
}

fn command_of(text: &str, agent: Option<&dyn Agent>) -> InjectionCommand {
    let cannot_verify =
        text.starts_with('/') && agent.is_some_and(|agent| !agent.can_verify_slash_submission());
    let cannot_escalate = agent.is_some_and(|agent| {
        !agent.can_escalate_on_verification_failure()
            || agent.resume_prompt_delivery() != ResumePromptDelivery::CommandLine
    });
    InjectionCommand {
        text: text.to_owned(),
        verify: if cannot_verify {
            InjectionVerifyMode::None
        } else {
            InjectionVerifyMode::Submitted
        },
        escalatable: cannot_escalate.then_some(false),
    }
}

/// Looks for a typed command in the agent's conversation. The conversation can change while it looks: a CLI
/// can take a new id with the command itself, so the session's row is read again, and the conversation the
/// command was typed into is looked at too.
///
/// `prefetched` is the session's row, when the caller has read it.
///
/// # Errors
/// When the session's row cannot be read.
pub fn build_command_injection_verifier(
    agent: &dyn Agent,
    rows: &Rc<dyn ProjectRows>,
    timers: &Rc<Timers>,
    task_id: &str,
    prefetched: Option<SessionRecord>,
) -> Result<Option<CommandVerifier>, RepositoryError> {
    let Some(verify) = agent.submission_verifier(SubmissionContextType::CommandInjection) else {
        return Ok(None);
    };
    let record = match prefetched {
        Some(record) => Some(record),
        None => rows.sessions(|sessions| sessions.get_latest_for_task(task_id))?,
    };
    // The conversation of an agent on an SSH host is not on this computer.
    let is_on_host = |record: &SessionRecord| {
        matches!(
            parse_stored_cli_target(record.cli_target.as_deref()),
            Some(StoredCliTarget::StoredSshCliTarget(_))
        )
    };
    let Some(record) = record.filter(|record| !is_on_host(record)) else {
        return Ok(None);
    };
    let lookup = Rc::new(CommandLookup {
        verify,
        rows: Rc::clone(rows),
        timers: Rc::clone(timers),
        needs_agent_session_id: agent.requires_agent_session_id_for_verification(),
        current: RefCell::new(Some(record.clone())),
        read_at: Cell::new(0.0),
        captured: record,
    });
    Ok(Some(Rc::new(move |command, sent_at, mode| {
        let (lookup, command) = (Rc::clone(&lookup), command.to_owned());
        Box::pin(async move { lookup.shows(command, sent_at, mode).await })
    })))
}

struct CommandLookup {
    verify: SubmissionVerifier,
    rows: Rc<dyn ProjectRows>,
    timers: Rc<Timers>,
    needs_agent_session_id: bool,
    /// The session's row as it was when the command was planned.
    captured: SessionRecord,
    current: RefCell<Option<SessionRecord>>,
    read_at: Cell<f64>,
}

impl CommandLookup {
    async fn shows(
        &self,
        text: String,
        sent_at: f64,
        mode: InjectionVerifyMode,
    ) -> Result<bool, Caught> {
        let mode = match mode {
            InjectionVerifyMode::None => return Ok(false),
            InjectionVerifyMode::CommandMatch => {
                SubmissionContextCommandInjectionMode::CommandMatch
            }
            InjectionVerifyMode::Submitted => SubmissionContextCommandInjectionMode::Submitted,
        };
        let current = self.current_record()?;
        let captured = &self.captured;
        let current_row = current.as_ref();
        let current_id = current_row
            .and_then(|row| row.agent_session_id.as_ref())
            .or(captured.agent_session_id.as_ref());
        let current_cwd = current_row.map_or(&captured.cwd, |row| &row.cwd);
        let has_id = |id: Option<&String>| id.is_some_and(|id| !id.is_empty());
        if current_cwd.is_empty() || (self.needs_agent_session_id && !has_id(current_id)) {
            return Ok(false);
        }
        let cli_target =
            parse_stored_cli_target(current_row.and_then(|row| row.cli_target.as_deref()));
        let look_in = |id: Option<&String>, cwd: &str, transcript_path: &Option<String>| {
            (self.verify)(SubmissionContext::CommandInjection {
                text: text.clone(),
                agent_session_id: id.cloned(),
                cwd: Some(cwd.to_owned()),
                cli_target: Some(cli_target.clone()),
                transcript_path: Some(transcript_path.clone()),
                sent_at: Some(Number::new(sent_at)),
                mode: Some(mode),
            })
        };
        let transcript_path = &current_row.unwrap_or(captured).transcript_path;
        let is_shown = look_in(current_id, current_cwd, transcript_path).await?;
        let captured_id = captured.agent_session_id.as_ref();
        if is_shown || current_id == captured_id {
            return Ok(is_shown);
        }
        if !has_id(captured_id) || captured.cwd.is_empty() {
            return Ok(false);
        }
        look_in(captured_id, &captured.cwd, &captured.transcript_path).await
    }

    /// The session's row, read again when the last read is too old. `None` when it was deleted.
    fn current_record(&self) -> Result<Option<SessionRecord>, Caught> {
        let now = self.timers.now_ms();
        if now - self.read_at.get() >= RECORD_RERESOLVE_TTL_MS {
            let read = self
                .rows
                .sessions(|sessions| sessions.find_by_any_id(&self.captured.id))
                .map_err(|error| caught(&error))?;
            *self.current.borrow_mut() = read;
            self.read_at.set(now);
        }
        Ok(self.current.borrow().clone())
    }
}
