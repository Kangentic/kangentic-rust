//! `spawn-failure-handler.ts`: the row and the terminal a start that failed leaves behind.

use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::files::Files;
use kangentic_shared_types::{ExitSequenceStep, SpawnSessionInput, StartBlockedReason};

use super::pty_spawn::failure::{
    RemoteSpawnStep, SpawnFailureKind, diagnose_spawn_failure, record_spawn_failure,
};
use super::start_error::SpawnFailure;
use crate::agent_parser::AgentParser;
use crate::launch_reports::{FailureReports, LaunchPlace};
use crate::main_thread::iso_text;
use crate::readers::short;
use crate::session_host::{SessionHost, SpawnSessions};
use crate::session_row::{NewSession, NewSessionState, SessionRow, SessionRows};

/// The width of the terminal that shows the error.
const FAILED_SESSION_COLS: u32 = 120;

/// `SpawnSessionInput`, with the agent it starts. The original holds the agent in the same object.
#[derive(Clone)]
pub struct SpawnRequest {
    pub input: SpawnSessionInput,
    pub agent: Option<Rc<dyn AgentParser>>,
}

/// The start that failed.
pub struct SpawnAttempt<'a> {
    pub id: &'a str,
    pub request: &'a SpawnRequest,
    /// The shell as it was asked for, and the program that was started for it.
    pub shell: &'a str,
    pub shell_exe: &'a str,
    pub effective_cwd: &'a str,
    /// Set for a start on an SSH host.
    pub remote_step: Option<RemoteSpawnStep>,
}

/// `SpawnFailureContext`
#[derive(Clone, Copy)]
pub struct SpawnFailureContext<'a> {
    pub rows: &'a dyn SessionRows,
    pub host: &'a dyn SessionHost,
    pub sessions: &'a dyn SpawnSessions,
    pub reports: &'a FailureReports,
    pub files: &'a dyn Files,
    pub timers: &'a Timers,
}

/// `handleSpawnFailure(err, attempt, context)`
pub fn handle_spawn_failure(
    failure: &SpawnFailure,
    attempt: &SpawnAttempt<'_>,
    context: SpawnFailureContext<'_>,
) -> Rc<dyn SessionRow> {
    let SpawnAttempt {
        id,
        request: SpawnRequest { input, agent },
        shell,
        shell_exe,
        effective_cwd,
        ..
    } = *attempt;
    let remote_step = input
        .remote
        .as_ref()
        .map(|_| attempt.remote_step.unwrap_or(RemoteSpawnStep::Spawn));
    let diagnostic = diagnose_spawn_failure(
        &failure.error,
        shell_exe,
        &input.cwd,
        remote_step.is_some(),
        context.files,
    );
    let existence = match (remote_step, diagnostic.cwd_exists, diagnostic.shell_exists) {
        (None, Some(cwd), Some(shell)) => format!("cwdExists={cwd} shellExists={shell}"),
        (step, ..) => format!("remote_step={}", step.map_or("", RemoteSpawnStep::as_str)),
    };
    let (session, task) = (short(id), short(&input.task_id));
    let (message, errno) = (&diagnostic.error_message, &diagnostic.errno);
    tracing::error!(
        "[PTY] spawn failed session={session} task={task} shell={shell_exe} error={message} errno={errno} \
         {existence}"
    );
    let launches = &context.reports.launches;
    let place = match remote_step {
        Some(_) => LaunchPlace::Ssh,
        None => launches.place_of(input.cli_target.as_ref().and_then(Option::as_ref), shell),
    };
    let launch_tags = launches.preflight_tags(
        input.agent_name.as_deref(),
        input.agent_cli_version.as_ref().and_then(Option::as_deref),
        input.start_path,
        place,
    );
    record_spawn_failure(
        &diagnostic,
        shell_exe,
        launch_tags,
        remote_step,
        &failure.error,
        context.reports,
    );
    if diagnostic.kind == SpawnFailureKind::PosixSpawnp {
        tracing::error!(
            "[PTY] posix_spawnp failed for shell \"{shell_exe}\" in \"{effective_cwd}\". Likely missing +x on \
             spawn-helper."
        );
    }
    let start_blocked_reason = agent.as_ref().map(|_| match diagnostic.kind {
        SpawnFailureKind::RemoteRefusedLive => StartBlockedReason::HostTerminalLive,
        _ => StartBlockedReason::SpawnFailed,
    });
    let row = context.rows.add(new_session(
        attempt,
        input.project_id.clone(),
        iso_text(context.timers.now_ms()),
        NewSessionState::Failed {
            start_blocked_reason,
        },
    ));
    let scrollback = format!(
        "{}{}",
        failure.previous_scrollback, diagnostic.scrollback_suffix
    );
    context
        .host
        .init_session(id, scrollback, FAILED_SESSION_COLS);
    context.sessions.set_buffer_cols(id, FAILED_SESSION_COLS);
    // The row is on the renderer's side before its exit is.
    context.sessions.session_changed(&row);
    context.sessions.exited(id, -1, false);
    row
}

/// What the row of a start has whether it failed or not.
pub(crate) fn new_session(
    attempt: &SpawnAttempt<'_>,
    project_id: String,
    started_at: String,
    state: NewSessionState,
) -> NewSession {
    let SpawnRequest { input, agent } = attempt.request;
    NewSession {
        id: attempt.id.to_owned(),
        task_id: input.task_id.clone(),
        project_id,
        shell: attempt.shell.to_owned(),
        cwd: attempt.effective_cwd.to_owned(),
        command_cwd: input.cwd.clone(),
        started_at,
        resuming: input.resuming.unwrap_or(false),
        transient: input.transient.unwrap_or(false),
        workflow_id: input.workflow_id.clone().flatten(),
        shell_for: input.shell_for.clone().flatten(),
        design_agent_for: input.design_agent_for.clone().flatten(),
        command_terminal_slot: input.command_terminal_slot.clone().flatten(),
        command_terminal_branch: input.command_terminal_branch.clone().flatten(),
        isolated_swimlane_id: input.isolated_swimlane_id.clone(),
        exit_sequence: exit_sequence_of(input),
        permission_mode: input.permission_mode.clone().flatten(),
        agent_parser: agent.clone(),
        state,
    }
}

/// `input.exitSequence ?? ['\x03']`
pub(crate) fn exit_sequence_of(input: &SpawnSessionInput) -> Vec<ExitSequenceStep> {
    let ctrl_c = || vec![ExitSequenceStep::Keys("\x03".to_owned())];
    input.exit_sequence.clone().unwrap_or_else(ctrl_c)
}

#[cfg(test)]
mod tests;
