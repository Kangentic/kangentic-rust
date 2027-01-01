//! One swap of a host's program, from the hold on its starts to its agents back.

use std::sync::Arc;

use kangentic_remote_link::protocol::messages::{
    HelperMethod, HelperSnapshot, HostCommandRequest, HostCommandResult,
};
use kangentic_shared_domain::js::{is_space, trim};
use kangentic_shared_types::Number;

use super::{
    HeldRemoteSession, HeldSessionKind, HostPhase, HostState, LinkGoal,
    PROGRAM_UPDATE_STEP_ERROR_NAME, ProgramUpdateStage, Release, Restartability, StillEligible,
    SuspendOutcome, SuspendedSet, TerminalEnd, Updater, older_version,
};
use crate::error::{HostError, Result};
use crate::files::host_transfer::command;
use crate::hosting::program_update_scripts::{
    LIST_CHILDREN_SCRIPT, STOP_DAEMON_SCRIPT, WAIT_FOR_EXIT_SCRIPT,
};
use crate::{lock, short_id};

const SCRIPT_TIMEOUT_MS: f64 = 20_000.0;
/// `Number.MAX_SAFE_INTEGER`
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// Why a swap stopped. A `ProgramUpdateStepError` names its own stage.
struct SwapFailure {
    error: HostError,
    stage: Option<ProgramUpdateStage>,
}

impl From<HostError> for SwapFailure {
    fn from(error: HostError) -> Self {
        Self { error, stage: None }
    }
}

fn step_failed(stage: ProgramUpdateStage, message: impl Into<String>) -> SwapFailure {
    SwapFailure {
        error: HostError::named(PROGRAM_UPDATE_STEP_ERROR_NAME, message),
        stage: Some(stage),
    }
}

fn is_safe_pid(pid: i64) -> bool {
    pid > 1 && pid <= MAX_SAFE_INTEGER
}

/// `/^[0-9A-Za-z][0-9A-Za-z._-]*$/`
fn names_a_program_folder(version: &str) -> bool {
    version.starts_with(|first: char| first.is_ascii_alphanumeric())
        && version
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || ".-_".contains(character))
}

fn script(script: &str, name: &str, args: impl IntoIterator<Item = String>) -> HostCommandRequest {
    let mut request = command("sh", &["-c", script, name], SCRIPT_TIMEOUT_MS);
    request.args.extend(args);
    request
}

struct Swap {
    updater: Arc<Updater>,
    host_id: String,
    host: Arc<HostState>,
    started_at: u64,
    suspended: SuspendedSet,
    release: Option<Release>,
    stage: ProgramUpdateStage,
}

impl Updater {
    pub(super) async fn swap(self: Arc<Self>, host_id: String, host: Arc<HostState>) {
        if !host.begin_swap() {
            return;
        }
        self.set_phase(&host, HostPhase::Swapping);
        let mut swap = Swap {
            started_at: (self.deps.clock)(),
            updater: self,
            host_id,
            host,
            suspended: SuspendedSet::default(),
            release: None,
            stage: ProgramUpdateStage::Hold,
        };
        if let Err(failure) = swap.run().await {
            swap.give_way(failure).await;
        }
    }
}

impl Swap {
    fn log(&self, line: &str) {
        self.updater.log(line);
    }

    fn short_id(&self) -> &str {
        short_id(&self.host_id)
    }

    fn release_starts(&mut self) {
        if let Some(release) = self.release.take() {
            release();
        }
    }

    fn is_still_ours(&self) -> bool {
        !self.updater.is_disposed() && self.updater.is_current(&self.host_id, &self.host)
    }

    async fn resume(&mut self) {
        if !self.suspended.is_empty() {
            self.updater
                .resume_suspended(
                    &self.host_id,
                    &self.host,
                    &mut self.suspended,
                    self.started_at,
                )
                .await;
        }
    }

    /// A turn began. What was stopped goes on, and the wait begins again.
    async fn wait_again(&mut self) -> Result<()> {
        self.release_starts();
        self.resume().await;
        self.updater.set_phase(&self.host, HostPhase::Watching);
        // Kept bug: when this fails, `give_way` asks the same agents to resume a second time.
        self.updater.recheck(&self.host_id)
    }

    /// The old program stays, and what was stopped comes back.
    async fn give_way(&mut self, failure: SwapFailure) {
        let SwapFailure { error, stage } = failure;
        if self.is_still_ours() {
            let ran_for = self.updater.elapsed_since(self.started_at);
            self.updater
                .report(&error, stage.unwrap_or(self.stage), ran_for);
        }
        self.log(&format!(
            "the program update of host {} stopped at {}: {}",
            self.short_id(),
            self.stage.as_str(),
            error.message()
        ));
        self.release_starts();
        self.updater.set_phase(&self.host, HostPhase::Failed);
        self.resume().await;
    }

    async fn run(&mut self) -> std::result::Result<(), SwapFailure> {
        let deps = self.updater.deps.clone();
        self.release = Some(deps.host.hold_starts(&self.host_id));
        let info = deps.host.program_info(&self.host_id).await?;
        let app_version = (deps.app_version)();
        let Some(old_version) = older_version(info.version, app_version.as_deref()) else {
            self.release_starts();
            self.updater.set_phase(&self.host, HostPhase::Done);
            return Ok(());
        };
        let snapshot = deps.host.snapshot(&self.host_id).await?;
        if !self
            .updater
            .holds_every_live_session(&self.host_id, &snapshot)
        {
            self.log(&format!(
                "host {} runs a terminal this app does not hold; its program update waits for a remote project's next cold open",
                self.short_id()
            ));
            self.release_starts();
            self.updater.set_phase(&self.host, HostPhase::Idle);
            return Ok(());
        }

        self.stage = ProgramUpdateStage::Suspend;
        if !self.is_still_ours() {
            return Err(step_failed(
                self.stage,
                "the host was removed before its agents were stopped",
            ));
        }
        if !self.stop_agents(&snapshot).await? {
            return Ok(());
        }

        self.stage = ProgramUpdateStage::Stop;
        if !self.is_still_ours() {
            return Err(step_failed(
                self.stage,
                "the host was removed before the stop",
            ));
        }
        let before = self.updater.link_of(&self.host_id);
        self.stop_program(&snapshot, &old_version).await?;
        let timing = deps.timing;
        let dropped = LinkGoal::Dropped(before);
        if !self.wait_for_link(dropped, timing.drop_bound).await {
            return Err(step_failed(self.stage, "the program did not exit"));
        }

        self.stage = ProgramUpdateStage::Reconnect;
        let back = LinkGoal::Back(before);
        if !self.wait_for_link(back, timing.reconnect_bound).await {
            return Err(step_failed(self.stage, "the link did not come back"));
        }
        let new_info = deps.host.program_info(&self.host_id).await?;
        let new_snapshot = deps.host.snapshot(&self.host_id).await?;
        if new_snapshot.daemon_pid == snapshot.daemon_pid {
            return Err(step_failed(
                ProgramUpdateStage::Stop,
                "the old program answered after the stop",
            ));
        }
        if new_info.version != app_version {
            return Err(step_failed(
                self.stage,
                "the link came back to another version",
            ));
        }
        self.release_starts();

        self.stage = ProgramUpdateStage::Resume;
        let how = if self.suspended.is_empty() {
            "idle"
        } else {
            "busy"
        };
        self.resume().await;
        self.updater.set_phase(&self.host, HostPhase::Done);
        let first_connected_at = lock(&self.host.progress).first_connected_at;
        self.log(&format!(
            "host {} updated its program from {old_version} to {}: {how} swap, {} ms from the start of the swap and {} ms from the first connection to agents back",
            self.short_id(),
            app_version.unwrap_or_default(),
            self.updater.elapsed_since(self.started_at),
            self.updater.elapsed_since(first_connected_at)
        ));
        Ok(())
    }

    async fn wait_for_link(&self, goal: LinkGoal, bound: std::time::Duration) -> bool {
        self.updater.wait_for_link(&self.host_id, goal, bound).await
    }

    /// Stops every session on the host and waits until nothing runs there. `false` when one was in a turn after
    /// all, and the swap waits again.
    async fn stop_agents(
        &mut self,
        snapshot: &HelperSnapshot,
    ) -> std::result::Result<bool, SwapFailure> {
        let held = self.updater.deps.sessions.held_sessions(&self.host_id);
        if !self.is_everyone_still_idle(&held).await? {
            self.log(&format!(
                "an agent on host {} left its safe point as the program update began; waiting again",
                self.short_id()
            ));
            self.wait_again().await?;
            return Ok(false);
        }
        let is_held = |id: &str| held.iter().any(|session| session.session_id == id);
        let live = snapshot.sessions.iter().filter(|record| record.alive);
        let shell_pids = live
            .filter(|record| is_held(&record.session_id))
            .map(|record| record.pid)
            .filter(|pid| is_safe_pid(*pid));
        let agent_pids = self.list_agent_pids(shell_pids.collect()).await;
        for session in &held {
            if let Some(left) = self.stop_session(session).await? {
                self.log(&left);
                self.wait_again().await?;
                return Ok(false);
            }
        }
        if !self.wait_until_empty().await {
            return Err(step_failed(
                self.stage,
                "a terminal was still running after the suspend",
            ));
        }
        self.wait_for_agent_exit(agent_pids).await;
        if !self.is_empty().await {
            return Err(step_failed(
                self.stage,
                "a terminal started on the host before the stop",
            ));
        }
        Ok(true)
    }

    async fn is_everyone_still_idle(&self, held: &[HeldRemoteSession]) -> Result<bool> {
        let sessions = &self.updater.deps.sessions;
        if sessions.has_start_in_flight() {
            return Ok(false);
        }
        for session in held {
            if !self.updater.is_stoppable(session) || !sessions.is_at_safe_point(session)? {
                return Ok(false);
            }
            if sessions.has_fresh_draft(&session.session_id).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Stops one session. The answer is what to log when it left its safe point instead.
    async fn stop_session(
        &mut self,
        session: &HeldRemoteSession,
    ) -> std::result::Result<Option<String>, SwapFailure> {
        let sessions = self.updater.deps.sessions.clone();
        let (asked, asking) = (session.clone(), sessions.clone());
        let still_eligible: StillEligible = Arc::new(move || asking.is_at_safe_point(&asked));
        if session.kind == HeldSessionKind::Shell {
            sessions.end_shell(session).await?;
            return Ok(None);
        }
        if session.kind == HeldSessionKind::CommandTerminal {
            if sessions.terminal_restartability(session) == Restartability::Unused {
                sessions.end_unused_terminal(session);
                return Ok(None);
            }
            return match sessions.end_terminal(session, still_eligible)? {
                TerminalEnd::Ended(terminal) => {
                    self.suspended.terminals.push(terminal);
                    Ok(None)
                }
                TerminalEnd::Deferred => Ok(Some(format!(
                    "a Command Terminal on host {} left its safe point while the agents stopped; waiting again",
                    self.short_id()
                ))),
                TerminalEnd::Failed => Err(step_failed(
                    ProgramUpdateStage::Suspend,
                    "a Command Terminal could not be ended for a restart",
                )),
            };
        }
        match sessions.suspend_task(session, still_eligible).await? {
            SuspendOutcome::Declined => {
                return Ok(Some(format!(
                    "a turn began on host {} while its program update stopped the agents; waiting again",
                    self.short_id()
                )));
            }
            SuspendOutcome::Paused => {
                let of_project = self.suspended.tasks.entry(session.project_id.clone());
                of_project.or_default().insert(session.session_id.clone());
            }
            SuspendOutcome::NotLive => {}
        }
        Ok(None)
    }

    async fn run_script(&self, request: HostCommandRequest) -> Result<HostCommandResult> {
        self.updater
            .deps
            .host
            .run_command(&self.host_id, request)
            .await
    }

    /// The agents under these shells. `None` when the host could not say.
    async fn list_agent_pids(&self, shell_pids: Vec<i64>) -> Option<Vec<i64>> {
        if shell_pids.is_empty() {
            return Some(Vec::new());
        }
        let pids = shell_pids.iter().map(ToString::to_string);
        let request = script(LIST_CHILDREN_SCRIPT, "kangentic-list", pids);
        let result = self.run_script(request).await.ok()?;
        if result.code != Some(0) {
            return None;
        }
        let words = result
            .stdout
            .split(is_space)
            .filter_map(|word| word.parse().ok());
        Some(words.filter(|pid| is_safe_pid(*pid)).collect())
    }

    async fn wait_for_agent_exit(&self, agent_pids: Option<Vec<i64>>) {
        let result = match agent_pids {
            Some(pids) if pids.is_empty() => return,
            Some(pids) => {
                let pids = pids.iter().map(ToString::to_string);
                let request = script(WAIT_FOR_EXIT_SCRIPT, "kangentic-wait", pids);
                self.run_script(request).await.ok()
            }
            None => None,
        };
        let Some(result) = result else {
            tokio::time::sleep(self.updater.deps.timing.agent_exit_fallback).await;
            return;
        };
        let left = trim(&result.stdout).parse::<f64>().unwrap_or(0.0);
        if left > 0.0 {
            self.log(&format!(
                "{} agent process(es) on host {} still ran after the wait",
                Number::new(left),
                self.short_id()
            ));
        }
    }

    async fn is_empty(&self) -> bool {
        let deps = &self.updater.deps;
        let info = deps.host.program_info(&self.host_id).await;
        info.is_ok_and(|info| info.live_sessions == 0)
            && deps.sessions.live_remote_ptys(&self.host_id).is_empty()
    }

    async fn wait_until_empty(&self) -> bool {
        let timing = self.updater.deps.timing;
        let asked_at = (self.updater.deps.clock)();
        loop {
            if self.is_empty().await {
                return true;
            }
            if u128::from(self.updater.elapsed_since(asked_at)) >= timing.empty_bound.as_millis() {
                return false;
            }
            tokio::time::sleep(timing.empty_poll).await;
        }
    }

    async fn stop_program(
        &self,
        snapshot: &HelperSnapshot,
        version: &str,
    ) -> std::result::Result<(), SwapFailure> {
        let host = &self.updater.deps.host;
        let failed = |message: String| Err(step_failed(ProgramUpdateStage::Stop, message));
        let pid = snapshot.daemon_pid;
        if host.supports(&self.host_id, HelperMethod::RetireIfIdle) {
            let answer = host.retire_if_idle(&self.host_id, pid).await?;
            if !answer.retired {
                return failed(format!(
                    "the program still held {} terminal(s)",
                    answer.live_sessions
                ));
            }
            return Ok(());
        }
        if !is_safe_pid(pid) {
            return failed("the host reported no usable daemon pid".to_owned());
        }
        if !names_a_program_folder(version) {
            return failed("the host reported a version that names no program folder".to_owned());
        }
        let args = [pid.to_string(), version.to_owned()];
        let result = self
            .run_script(script(STOP_DAEMON_SCRIPT, "kangentic-stop", args))
            .await?;
        if result.code != Some(0) || !result.stdout.contains("kangentic-stop:scheduled") {
            // The original means to say "no answer" for an empty one, and says nothing between the brackets.
            let last = trim(&result.stdout)
                .rsplit(is_space)
                .next()
                .unwrap_or_default();
            return failed(format!("the stop was refused ({last})"));
        }
        Ok(())
    }
}
