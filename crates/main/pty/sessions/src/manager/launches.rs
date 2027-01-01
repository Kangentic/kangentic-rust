//! Whether an agent started, and what follows when it did not or is gone.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_host::processes::agent_presence::{
    AgentProcessPresence, agent_process_presence_of,
};
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::{
    AGENT_START_CEILING_MS, UNRUN_LINE_CEILING_MS,
};
use kangentic_pty_lifecycle::session_host::PtyExit;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_domain::pty::PTY_HOST_LOST_EXIT_CODE;
use kangentic_shared_domain::sessions::{is_command_terminal_session, is_workflow_agent_session};
use kangentic_shared_types::{EventType, LaunchStartPath, SessionEvent, SessionStatus};

mod unrun_line;

use super::SessionManager;
use crate::events::ManagerEvent;
use crate::registry::{AgentRanBy, ManagedSession};
use crate::reports::launch::facts::{
    PutTag, ended_on_its_own, exit_fact_tags, has_agent_own_run_evidence, has_agent_run_evidence,
    is_identified_failure_class, is_launch_retry_pointless, label_of, launch_never_started,
    launch_owes_agent_sign, launch_showed_no_agent, typed_line_unseen,
};
use crate::reports::launch::{
    LAUNCH_ABANDON_MS, LaunchEndedBy, LaunchRetryOutcome, LaunchStage, LaunchStep, OutputReader,
    OutputUnreadable, SessionLaunchFailure,
};
use crate::reports::output_class::{LaunchOutputClass, shell_at_bare_prompt};
use crate::turns::{Answer, begin, settled};

/// An agent gets this long to start before anybody looks whether it did.
pub(super) const AGENT_SPAWN_GRACE_MS: f64 = 30_000.0;
/// An agent whose line ran late gets this long after it.
const LATE_LINE_START_GRACE_MS: f64 = 60_000.0;
const OUTPUT_CHECK_INTERVAL_MS: f64 = 2_000.0;
/// How long an agent that was just started may stay without a process.
const AGENT_PROCESS_WAIT_MS: f64 = 5_000.0;
const AGENT_PROCESS_POLL: Duration = Duration::from_millis(250);
/// A Command Terminal whose agent said that it ends stays open for this long.
const AGENT_END_SETTLE: Duration = Duration::from_secs(5);

/// One look at the output of a start that takes long, with the pause after it.
#[derive(Default)]
pub(super) struct OutputCheck {
    output_since_read: Cell<bool>,
}

/// What a report of a failed start says beyond its row.
#[derive(Default)]
struct ReportOptions {
    extra_tags: Tags,
    only_when_identified: bool,
    agent_process: Option<crate::turns::Answer<AgentProcessPresence>>,
    /// In place of what the terminal shows now.
    read_output: Option<OutputReader>,
    is_unwatched: bool,
}

fn tags<const N: usize>(tags: [(&str, &str); N]) -> Tags {
    let owned = tags.map(|(name, value)| (name.to_owned(), value.to_owned()));
    owned.into_iter().collect()
}

pub(super) fn milliseconds(milliseconds: f64) -> Duration {
    Duration::from_secs_f64((milliseconds / 1000.0).max(0.0))
}

/// `launchStartedAtMs(session)`
fn started_at(session: &ManagedSession) -> Option<f64> {
    Some(session.started_at_ms()).filter(|at| at.is_finite())
}

/// `launchStartBoundMs(session)`: an agent that has not shown itself by then did not start. It moves when the
/// shell runs the typed line, and when the wait for that line is over.
fn start_bound_ms(session: &ManagedSession) -> f64 {
    let unrun_line_bound = if session.line_wait_over.get() {
        AGENT_START_CEILING_MS
    } else {
        UNRUN_LINE_CEILING_MS
    };
    let (Some(started_at), Some(line_ran_at)) =
        (started_at(session), session.agent_output_at.get())
    else {
        return unrun_line_bound;
    };
    let line_ran_after = line_ran_at - started_at;
    // A line that ran once the wait was over moves nothing, so a start that was judged stays judged.
    if line_ran_after >= unrun_line_bound {
        return unrun_line_bound;
    }
    AGENT_START_CEILING_MS.max(line_ran_after + LATE_LINE_START_GRACE_MS)
}

/// `isOnSshHost(session)`
pub(super) fn is_on_ssh_host(session: &ManagedSession) -> bool {
    let has_no_pid_here =
        |pty: &Rc<dyn kangentic_pty_lifecycle::pty_handle::PtyHandle>| pty.pid().is_none();
    session.host_id.is_some() || session.pty.borrow().as_ref().is_some_and(has_no_pid_here)
}

/// `session.pty?.pid`, with none for a terminal that has no process here.
fn shell_pid_of(session: &ManagedSession) -> Option<u32> {
    let pty = session.pty.borrow();
    pty.as_ref()?.pid().filter(|pid| *pid > 0)
}

fn runs(session: &ManagedSession) -> bool {
    session.status.get() == SessionStatus::Running && session.pty.borrow().is_some()
}

impl SessionManager {
    pub(super) fn launch_elapsed_ms(&self, session: &ManagedSession) -> Option<f64> {
        started_at(session).map(|started_at| self.now() - started_at)
    }

    fn is_current(&self, session: &Rc<ManagedSession>) -> bool {
        let row = self.registry.get(&session.id);
        row.is_some_and(|row| Rc::ptr_eq(&row, session))
    }

    /// `armUnjudgedLaunchCheck(sessionId)`: for an agent whose processes nobody can see.
    pub(super) fn arm_unjudged_launch_check(&self, session_id: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        if session.agent.is_some()
            && !self.can_tree_judge(&session)
            && launch_never_started(&session)
        {
            self.check_unjudged_launch_after(session, AGENT_START_CEILING_MS);
        }
    }

    fn check_unjudged_launch_after(&self, session: Rc<ManagedSession>, delay_ms: f64) {
        self.after(milliseconds(delay_ms), move |manager| {
            if !manager.is_current(&session) || !runs(&session) {
                return;
            }
            if manager.is_hidden(&session.id) || !launch_never_started(&session) {
                return;
            }
            let elapsed = manager.launch_elapsed_ms(&session).unwrap_or(f64::INFINITY);
            let remaining = start_bound_ms(&session) - elapsed;
            if remaining > 0.0 {
                let delay = remaining.min(unrun_line::LOOK_INTERVAL_MS);
                manager.check_unjudged_launch_after(session, delay);
                return;
            }
            if manager.is_on_host_with_link_down(&session) {
                return;
            }
            let options = ReportOptions {
                extra_tags: tags([("judge", "timer")]),
                ..ReportOptions::default()
            };
            manager.report_launch_of(&session, LaunchStage::NeverStarted, options);
        });
    }

    /// `mayRetryLaunch(sessionId)`
    pub fn may_retry_launch(
        self: &Rc<Self>,
        session_id: &str,
    ) -> impl Future<Output = bool> + 'static {
        let session = self
            .registry
            .get(session_id)
            .filter(|session| session.start_path != Some(LaunchStartPath::Retry))
            // The same shell would take the same four minutes again.
            .filter(|session| !session.unrun_line_ceiling_passed.get());
        let manager = self.clone();
        async move {
            let Some(session) = session else {
                return false;
            };
            let output_read = session.launch_output_read.borrow().clone();
            if let Some(output_read) = output_read
                && is_launch_retry_pointless(output_read.await)
            {
                return false;
            }
            !manager.is_shutting_down()
                && (launch_owes_agent_sign(&session)
                    || (session.shell_died_before_launch.get()
                        && !has_agent_run_evidence(&session)))
        }
    }

    /// `agentNeverRan(sessionId)`: nothing can hold the conversation that was made for it.
    #[must_use]
    pub fn agent_never_ran(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| self.agent_never_ran_in(&session))
    }

    fn agent_never_ran_in(&self, session: &ManagedSession) -> bool {
        self.is_minted_launch_with_no_sign(session)
            && (session.first_output_at.get().is_none()
                || (session.reports_agent_start && session.agent_output_at.get().is_none()))
    }

    fn is_minted_launch_with_no_sign(&self, session: &ManagedSession) -> bool {
        let agent_session_id = session.agent_session_id.borrow();
        session.minted_agent_session_id
            && agent_session_id.as_ref().is_some_and(|id| !id.is_empty())
            && !session.transient
            && !is_workflow_agent_session(session)
            && !self.is_hidden(&session.id)
            && !is_on_ssh_host(session)
            && !has_agent_run_evidence(session)
    }

    fn agent_unseen_after_line_ran(&self, session: &ManagedSession) -> bool {
        use kangentic_agent_launch::hooks::HookNodeState;

        if !self.is_minted_launch_with_no_sign(session)
            || !session.reports_agent_start
            || session.agent_output_at.get().is_none()
            || session.has_user_input.get()
        {
            return false;
        }
        let hooks_could_run = !session.hooks_run_node
            || matches!(
                session.node_on_path_at_spawn,
                Some(HookNodeState::Yes | HookNodeState::LoginShell)
            );
        let elapsed = self.launch_elapsed_ms(session);
        hooks_could_run && elapsed.is_some_and(|elapsed| elapsed <= start_bound_ms(session))
    }

    #[must_use]
    pub fn shell_died_before_launch(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| session.shell_died_before_launch.get())
    }

    /// `parkFailedLaunch(sessionId)`: a session whose shell died at once shows as paused.
    pub fn park_failed_launch(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id).filter(|session| {
            session.status.get() == SessionStatus::Exited && session.shell_died_before_launch.get()
        });
        let Some(session) = session else {
            return false;
        };
        session.status.set(SessionStatus::Suspended);
        session.exit_code.set(None);
        self.session_changed(&session);
        true
    }

    /// `launchOutputClass(sessionId)`: what the output of a failed start said. `None` when nobody read it.
    pub fn launch_output_class(
        &self,
        session_id: &str,
    ) -> impl Future<Output = Option<LaunchOutputClass>> + 'static {
        let session = self.registry.get(session_id);
        let output_read = session.and_then(|session| session.launch_output_read.borrow().clone());
        async move {
            match output_read {
                Some(output_read) => Some(output_read.await),
                None => None,
            }
        }
    }

    #[must_use]
    pub fn agent_start_pending(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| launch_owes_agent_sign(&session))
    }

    /// `noteAgentExitedAtStart(sessionId)`
    pub fn note_agent_exited_at_start(&self, session_id: &str) {
        if let Some(session) = self.registry.get(session_id) {
            let options = ReportOptions {
                extra_tags: tags([("retry", "not_considered")]),
                ..ReportOptions::default()
            };
            self.report_launch_of(&session, LaunchStage::AgentExited, options);
        }
    }

    /// `launchRetryReporter(sessionId)`: takes how the second try went.
    pub fn launch_retry_reporter(&self, session_id: &str) -> Box<dyn Fn(LaunchRetryOutcome)> {
        match self.registry.get(session_id) {
            Some(session) => Box::new(self.parts.launches.launch_retry_reporter_of(&session)),
            None => Box::new(|_| {}),
        }
    }

    pub fn note_design_agent_exited_at_start(&self, session_id: &str, is_unwatched: bool) {
        let Some(session) = self
            .registry
            .get(session_id)
            .filter(|_| !self.is_shutting_down())
        else {
            return;
        };
        let has_shell_exited = session.status.get() == SessionStatus::Exited;
        let is_host_lost = session.exit_code.get() == Some(i64::from(PTY_HOST_LOST_EXIT_CODE));
        if has_shell_exited && (is_host_lost || !ended_on_its_own(&session)) {
            return;
        }
        let extra_tags = if has_shell_exited {
            exit_fact_tags(&session)
        } else {
            tags([("exit_by", "agent")])
        };
        let options = ReportOptions {
            extra_tags,
            is_unwatched,
            ..ReportOptions::default()
        };
        self.report_launch_of(&session, LaunchStage::AgentExited, options);
    }

    pub fn note_design_agent_stalled_at_start(&self, session_id: &str, is_unwatched: bool) {
        let session = self.registry.get(session_id);
        if let Some(session) = session.filter(|_| !self.is_shutting_down()) {
            let read_output = self.launch_output_reader_of(&session);
            self.parts
                .launches
                .report_stalled_start(&session, read_output, is_unwatched);
        }
    }

    /// `abandonedLaunchTags(now, quitBy)`: the starts that the end of the app cuts off.
    #[must_use]
    pub fn abandoned_launch_tags(&self, quit_by: &str) -> Vec<Tags> {
        let is_abandoned = |session: &Rc<ManagedSession>| {
            session.status.get() == SessionStatus::Running && self.may_report_abandoned(session)
        };
        let sessions = self.registry.values().into_iter().filter(is_abandoned);
        let tags_of = |session: Rc<ManagedSession>| {
            let mut tags = self.parts.launches.launch_tags_of(&session);
            let seen = session.launch_output_seen.borrow().clone();
            let (output_class, detail_tags) =
                seen.unwrap_or((LaunchOutputClass::NotRead, Tags::new()));
            tags.put("ended_by", LaunchEndedBy::Quit.as_str());
            tags.put("quit_by", quit_by);
            tags.put("agent_process", AgentProcessPresence::Unknown.as_str());
            tags.put("output_class", output_class.as_str());
            tags.extend(detail_tags);
            tags
        };
        sessions.map(tags_of).collect()
    }

    fn may_report_abandoned(&self, session: &ManagedSession) -> bool {
        #[expect(clippy::cast_precision_loss, reason = "a small constant")]
        let abandoned_after = LAUNCH_ABANDON_MS as f64;
        session.agent.is_some()
            && !session.launch_failure_noted.get()
            && !self.is_hidden(&session.id)
            && launch_never_started(session)
            && self.now() - session.started_at_ms() >= abandoned_after
    }

    /// `noteAgentProcessBeforeEnd(session, shellPid)`: the facts that are gone once the terminal is.
    pub(super) fn note_agent_before_end(
        &self,
        session: &Rc<ManagedSession>,
        shell_pid: Option<u32>,
    ) {
        if self.is_shutting_down() || !self.may_report_abandoned(session) {
            return;
        }
        let main = &self.parts.main;
        let launcher = self.parts.launches.launcher_tag(session);
        session.launcher_at_end.set(Some(launcher));
        if let Some(read_output) = self.launch_output_reader_of(session) {
            *session.launch_output_at_end.borrow_mut() = Some(begin(main, read_output()));
        }
        let shell_pid =
            shell_pid.filter(|pid| *pid > 0 && parse_wsl_shell_spec(&session.shell).is_none());
        let presence = match shell_pid {
            None => settled(AgentProcessPresence::Unknown),
            Some(shell_pid) => {
                let rows = self.parts.host.transport().list_processes(Some(shell_pid));
                begin(main, async move {
                    rows.await.map_or(AgentProcessPresence::Unknown, |rows| {
                        agent_process_presence_of(&rows, shell_pid)
                    })
                })
            }
        };
        *session.agent_process_at_end.borrow_mut() = Some(presence);
    }

    pub(super) fn note_agent_ran(&self, session: &Rc<ManagedSession>, by: AgentRanBy) {
        if !typed_line_unseen(session) {
            self.set_start_slow(session, false);
        }
        if session.agent_ran_at.get().is_some() {
            return;
        }
        session.agent_ran_at.set(Some(self.now()));
        session.agent_ran_by.set(Some(by));
        self.parts.launches.log_step(session, LaunchStep::AgentRan);
        if session.start_path == Some(LaunchStartPath::Retry) {
            self.parts.launches.report_launch_recovered(session);
        }
        self.emit(&ManagerEvent::AgentRan {
            session_id: session.id.clone(),
        });
    }

    /// `launchOutputReaderOf(session)`: `None` when what the host has kept is not of this start.
    pub(super) fn launch_output_reader_of(&self, session: &ManagedSession) -> Option<OutputReader> {
        let row = self.registry.get(&session.id)?;
        if !std::ptr::eq(&raw const *row, session) || session.first_output_at.get().is_none() {
            return None;
        }
        let (this, id) = (self.this.clone(), session.id.clone());
        Some(Rc::new(move || match this.upgrade() {
            Some(manager) => manager.launch_output(&id),
            None => {
                let gone = OutputUnreadable("the terminals are gone".to_owned());
                std::future::ready(Err(gone)).boxed_local()
            }
        }))
    }

    fn report_launch_of(
        &self,
        session: &Rc<ManagedSession>,
        stage: LaunchStage,
        options: ReportOptions,
    ) {
        let read_output = options
            .read_output
            .or_else(|| self.launch_output_reader_of(session));
        self.parts
            .launches
            .report_session_launch_failure(SessionLaunchFailure {
                session: session.clone(),
                stage,
                read_output,
                extra_tags: options.extra_tags,
                only_when_identified: options.only_when_identified,
                agent_process: options.agent_process,
                is_unwatched: options.is_unwatched,
            });
    }

    /// `noteLaunchEnded(session, exit)`
    pub(super) fn note_launch_ended(
        &self,
        session: &Rc<ManagedSession>,
        exit: PtyExit,
        intentional: bool,
    ) {
        let output_at_end = session.launch_output_at_end.take();
        if session.agent.is_none() {
            return;
        }
        self.parts.launches.log_step(session, LaunchStep::Exited);
        let is_host_lost = exit.exit_code == i64::from(PTY_HOST_LOST_EXIT_CODE);
        if self.is_shutting_down()
            || is_host_lost
            || self.is_hidden(&session.id)
            || has_agent_run_evidence(session)
        {
            return;
        }
        let (session_id, project_id, task_id) = (
            session.id.clone(),
            session.project_id.clone(),
            session.task_id.clone(),
        );
        if self.agent_never_ran_in(session) {
            self.emit(&ManagerEvent::LaunchEndedBeforeAgentRan {
                session_id,
                project_id,
                task_id,
            });
        } else if self.agent_unseen_after_line_ran(session) {
            self.emit(&ManagerEvent::LaunchEndedAgentUnseen {
                session_id,
                project_id,
                task_id,
            });
        }
        let line_never_ran = session.agent_output_at.get().is_none();
        let printed_nothing = session.first_output_at.get().is_none();
        if !intentional && line_never_ran && printed_nothing && !session.transient {
            session.shell_died_before_launch.set(true);
        }
        if session.launch_failure_noted.get() {
            return;
        }
        let signal = exit
            .signal
            .map_or_else(|| "none".to_owned(), |signal| signal.to_string());
        let mut extra_tags = tags([
            ("exit_code", &exit.exit_code.to_string()),
            ("exit_signal", &signal),
        ]);
        if !intentional {
            if session.reports_agent_start || line_never_ran {
                let options = ReportOptions {
                    extra_tags,
                    ..ReportOptions::default()
                };
                self.report_launch_of(session, LaunchStage::ShellExit, options);
            }
            return;
        }
        if !self.may_report_abandoned(session) {
            return;
        }
        let ended_by = if session.status.get() == SessionStatus::Suspended {
            LaunchEndedBy::Pause
        } else {
            LaunchEndedBy::Kill
        };
        if self
            .parts
            .launches
            .stopped_before_shells_usual_line(session)
        {
            session.launch_failure_noted.set(true);
            self.parts
                .launches
                .count_stop_before_shells_usual_line(session, ended_by);
            return;
        }
        let paused_by = session
            .suspended_by
            .get()
            .filter(|_| ended_by == LaunchEndedBy::Pause);
        extra_tags.put("ended_by", ended_by.as_str());
        extra_tags.put("paused_by", paused_by.map_or("none", |by| by.as_str()));
        let agent_process = session.agent_process_at_end.borrow().clone();
        let read_output = output_at_end.map(|output| {
            let read: OutputReader = Rc::new(move || output.clone().boxed_local());
            read
        });
        let options = ReportOptions {
            extra_tags,
            agent_process: Some(
                agent_process.unwrap_or_else(|| settled(AgentProcessPresence::Unknown)),
            ),
            read_output,
            ..ReportOptions::default()
        };
        self.report_launch_of(session, LaunchStage::Abandoned, options);
    }

    /// `isAgentAbsenceCandidate(sessionId)`
    pub(super) fn is_agent_absence_candidate(&self, session_id: &str) -> bool {
        let Some(session) = self
            .registry
            .get(session_id)
            .filter(|session| session.agent.is_some())
        else {
            return false;
        };
        if judges_by_output(&session) {
            return self.is_host_launch_failure_identified(&session);
        }
        if !self.can_tree_judge(&session) || !runs(&session) {
            return false;
        }
        if is_command_terminal_session(&*session) && session.agent_end_signaled_at.get().is_some() {
            return true;
        }
        let Some(elapsed) = self
            .launch_elapsed_ms(&session)
            .filter(|elapsed| *elapsed >= AGENT_SPAWN_GRACE_MS)
        else {
            return false;
        };
        has_agent_own_run_evidence(&session)
            || elapsed >= start_bound_ms(&session)
            || session.launch_failure_identified_at.get().is_some()
    }

    pub(super) fn awaits_launch_start(&self, session: &ManagedSession) -> bool {
        if session.agent.is_none()
            || !runs(session)
            || has_agent_own_run_evidence(session)
            || session.launch_failure_identified_at.get().is_some()
        {
            return false;
        }
        let is_due = self.launch_elapsed_ms(session).is_some_and(|elapsed| {
            elapsed >= AGENT_SPAWN_GRACE_MS && elapsed < start_bound_ms(session)
        });
        is_due && (self.can_tree_judge(session) || judges_by_output(session))
    }

    /// `armLaunchStartBound(sessionId)`
    pub(super) fn arm_launch_start_bound(&self, session_id: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        if session.agent.is_none() || has_agent_own_run_evidence(&session) {
            return;
        }
        let is_tree_judged = self.can_tree_judge(&session);
        if !is_tree_judged && !judges_by_output(&session) {
            return;
        }
        let Some(started_at) = started_at(&session) else {
            return;
        };
        self.look_at(
            session.clone(),
            started_at + AGENT_SPAWN_GRACE_MS,
            |manager, session| {
                manager.check_pending_launch_output(&session.id);
            },
        );
        if is_tree_judged {
            self.look_at(
                session,
                started_at + AGENT_START_CEILING_MS,
                Self::look_at_bound,
            );
        }
    }

    /// Calls `look` at that moment, if the row is still there.
    fn look_at(
        &self,
        session: Rc<ManagedSession>,
        at_ms: f64,
        look: fn(&Rc<Self>, &Rc<ManagedSession>),
    ) {
        self.after(milliseconds(at_ms - self.now()), move |manager| {
            if !manager.is_current(&session) {
                return;
            }
            if manager.now() < at_ms {
                manager.look_at(session, at_ms, look);
                return;
            }
            look(manager, &session);
        });
    }

    fn look_at_bound(self: &Rc<Self>, session: &Rc<ManagedSession>) {
        if !runs(session) || has_agent_own_run_evidence(session) {
            return;
        }
        let Some(started_at) = started_at(session) else {
            return;
        };
        let bound_at = started_at + start_bound_ms(session);
        if self.now() < bound_at {
            let look_again_at = bound_at.min(self.now() + unrun_line::LOOK_INTERVAL_MS);
            self.look_at(session.clone(), look_again_at, Self::look_at_bound);
            return;
        }
        self.telemetry.request_agent_absence_check(&session.id);
    }

    /// `checkPendingLaunchOutput(sessionId)`: reads what a start that takes long has printed. One read at a
    /// time, with a pause after each that grows.
    pub(super) fn check_pending_launch_output(self: &Rc<Self>, session_id: &str) {
        let session = self.registry.get(session_id).filter(|session| {
            self.awaits_launch_start(session) && session.first_output_at.get().is_some()
        });
        let Some(session) = session else {
            self.output_checks.borrow_mut().remove(session_id);
            return;
        };
        if let Some(existing) = self.output_checks.borrow().get(session_id) {
            existing.output_since_read.set(true);
            return;
        }
        let check = Rc::new(OutputCheck::default());
        self.output_checks
            .borrow_mut()
            .insert(session_id.to_owned(), check.clone());
        let output = self.launch_output(session_id);
        let manager = self.clone();
        self.parts.main.spawn(async move {
            match output.await {
                Ok(raw) => manager.judge_pending_output(&session, &raw),
                Err(error) => tracing::warn!(
                    "[START_BOUND] Launch output check failed for {}: {error}",
                    label_of(&session.id)
                ),
            }
            manager.pause_output_checks(session, check);
        });
    }

    fn pause_output_checks(&self, session: Rc<ManagedSession>, check: Rc<OutputCheck>) {
        let interval =
            self.launch_elapsed_ms(&session)
                .map_or(OUTPUT_CHECK_INTERVAL_MS, |elapsed| {
                    let until_ceiling = elapsed.min(AGENT_START_CEILING_MS);
                    OUTPUT_CHECK_INTERVAL_MS.max((until_ceiling - AGENT_SPAWN_GRACE_MS) / 2.0)
                });
        self.after(milliseconds(interval), move |manager| {
            let current = manager.output_checks.borrow().get(&session.id).cloned();
            if !current.is_some_and(|current| Rc::ptr_eq(&current, &check)) {
                return;
            }
            manager.output_checks.borrow_mut().remove(&session.id);
            if check.output_since_read.get() {
                manager.check_pending_launch_output(&session.id);
            }
        });
    }

    fn judge_pending_output(&self, session: &Rc<ManagedSession>, raw: &str) {
        if !self.is_current(session) || !self.awaits_launch_start(session) {
            return;
        }
        let (output_class, detail_tags) = self.parts.launches.classified_output_of(session, raw);
        *session.launch_output_seen.borrow_mut() = Some((output_class, detail_tags));
        let is_identified = is_identified_failure_class(output_class);
        if !is_identified && !self.is_host_prompt_back(session, output_class, raw) {
            return;
        }
        session.launch_failure_identified_at.set(Some(self.now()));
        session.launch_failure_by_prompt.set(!is_identified);
        if !is_identified || judges_by_output(session) {
            self.retire_agentless_session(&session.id);
        } else {
            self.telemetry.request_agent_absence_check(&session.id);
        }
    }

    /// `canTreeJudgeAgent(session)`: the agent's processes are on this computer, where they can be seen.
    pub(super) fn can_tree_judge(&self, session: &ManagedSession) -> bool {
        self.telemetry.has_agent_absence_sweep()
            && parse_wsl_shell_spec(&session.shell).is_none()
            && !is_on_ssh_host(session)
    }

    /// `hasAgentLeft(sessionId)`: the terminal is open, and no process of its agent is in it. A slow shell that has
    /// not started the agent yet looks the same, so whoever acts on it asks `is_launch_line_pending` first. The
    /// line can run during this look.
    pub fn has_agent_left(self: &Rc<Self>, session_id: &str) -> Answer<bool> {
        let judged = self.registry.get(session_id).filter(|session| {
            session.agent.is_some()
                && session.status.get() == SessionStatus::Running
                && self.can_tree_judge(session)
                && (has_agent_run_evidence(session) || self.is_agent_absence_candidate(session_id))
        });
        let shell_pid = judged.as_ref().and_then(|session| shell_pid_of(session));
        let (Some(session), Some(shell_pid)) = (judged, shell_pid) else {
            return settled(false);
        };
        let may_still_start = !has_agent_own_run_evidence(&session)
            && self
                .launch_elapsed_ms(&session)
                .is_some_and(|elapsed| elapsed < start_bound_ms(&session));
        let wait = if may_still_start {
            AGENT_PROCESS_WAIT_MS
        } else {
            0.0
        };
        let deadline = self.now() + wait;
        let (manager, id) = (self.clone(), session_id.to_owned());
        begin(&self.parts.main, async move {
            loop {
                let rows = manager.list_processes().await;
                if agent_process_presence_of(&rows, shell_pid) != AgentProcessPresence::Absent {
                    return false;
                }
                if manager.now() >= deadline {
                    return true;
                }
                manager.parts.main.sleep(AGENT_PROCESS_POLL).await;
                let row = manager.registry.get(&id);
                if row.and_then(|row| shell_pid_of(&row)) != Some(shell_pid) {
                    return false;
                }
            }
        })
    }

    fn is_host_prompt_back(
        &self,
        session: &ManagedSession,
        output_class: LaunchOutputClass,
        raw: &str,
    ) -> bool {
        let is_other_after_agent = || {
            let seen = session.launch_output_seen.borrow();
            let from = seen.as_ref().and_then(|(_, tags)| tags.get("other_from"));
            from.is_some_and(|from| from == "agent_exited")
        };
        output_class == LaunchOutputClass::Other
            && judges_by_output(session)
            && !self.is_on_host_with_link_down(session)
            && launch_showed_no_agent(session)
            && is_other_after_agent()
            && shell_at_bare_prompt(raw)
    }

    fn is_host_launch_failure_identified(&self, session: &ManagedSession) -> bool {
        runs(session)
            && !self.is_on_host_with_link_down(session)
            && launch_showed_no_agent(session)
            && session.launch_failure_identified_at.get().is_some()
            && self
                .launch_elapsed_ms(session)
                .is_some_and(|elapsed| elapsed >= AGENT_SPAWN_GRACE_MS)
    }

    /// `noteCommandTerminalAgentEvent(sessionId, event)`: a Command Terminal closes when its agent ends.
    pub(super) fn note_command_terminal_event(&self, session_id: &str, event: &SessionEvent) {
        let is_start = event.r#type == EventType::SessionStart;
        if !is_start && event.r#type != EventType::SessionEnd {
            return;
        }
        let session = self.registry.get(session_id);
        let Some(session) = session.filter(|session| is_command_terminal_session(&**session))
        else {
            return;
        };
        if is_start {
            session.agent_end_signaled_at.set(None);
            self.telemetry.cancel_agent_absence_check(session_id);
            self.cancel_agent_end(session_id);
            return;
        }
        if !runs(&session) {
            return;
        }
        session.agent_end_signaled_at.set(Some(self.now()));
        if self.can_tree_judge(&session) {
            self.telemetry.request_agent_absence_check(session_id);
            return;
        }
        self.cancel_agent_end(session_id);
        let id = session_id.to_owned();
        let timer = self.after(AGENT_END_SETTLE, move |manager| {
            manager.agent_end_timers.borrow_mut().shift_remove(&id);
            let session = manager.registry.get(&id);
            let ended =
                session.filter(|session| is_command_terminal_session(&**session) && runs(session));
            if let Some(session) = ended {
                manager.end_command_terminal_of_gone_agent(&session, false);
            }
        });
        self.agent_end_timers
            .borrow_mut()
            .insert(session_id.to_owned(), timer);
    }

    pub(super) fn cancel_agent_end(&self, session_id: &str) {
        let timer = self.agent_end_timers.borrow_mut().shift_remove(session_id);
        if let Some(timer) = timer {
            self.parts.main.timers.clear(timer);
        }
    }

    fn emit_agent_absent(&self, session: &ManagedSession) {
        self.emit(&ManagerEvent::AgentAbsent {
            session_id: session.id.clone(),
            session: Box::new(session.to_session()),
        });
    }

    pub(super) fn end_command_terminal_of_gone_agent(
        &self,
        session: &ManagedSession,
        immediate: bool,
    ) {
        self.emit_agent_absent(session);
        self.end_command_terminal(
            &session.id,
            super::EndCommandTerminal {
                immediate,
                ..super::EndCommandTerminal::default()
            },
        );
    }

    /// `retireAgentlessSession(sessionId)`: the terminal is open and its agent is not there, so it ends.
    pub fn retire_agentless_session(&self, session_id: &str) {
        if !self.is_agent_absence_candidate(session_id) {
            return;
        }
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let is_past_longest_wait = || {
            let elapsed = self.launch_elapsed_ms(&session);
            elapsed.is_some_and(|elapsed| elapsed >= UNRUN_LINE_CEILING_MS)
        };
        if !session.line_wait_over.get() && typed_line_unseen(&session) && is_past_longest_wait() {
            session.unrun_line_ceiling_passed.set(true);
        }
        // A start with a stand-in is left out: this takes its one report even when it sends nothing.
        if !session.reports_agent_start && !has_agent_run_evidence(&session) {
            let options = ReportOptions {
                extra_tags: tags([("judge", "sweep")]),
                only_when_identified: true,
                ..ReportOptions::default()
            };
            self.report_launch_of(&session, LaunchStage::NeverStarted, options);
        }
        if launch_showed_no_agent(&session) && !session.launch_failure_noted.get() {
            let judge = if session.launch_failure_by_prompt.get() {
                "prompt_back"
            } else {
                "sweep"
            };
            let options = ReportOptions {
                extra_tags: tags([("judge", judge)]),
                ..ReportOptions::default()
            };
            self.report_launch_of(&session, LaunchStage::NeverStarted, options);
            // Whoever hears of it decides what becomes of the session.
            let is_taken_on = !session.transient
                && self.emit(&ManagerEvent::AgentNeverStarted {
                    session_id: session_id.to_owned(),
                    session: Box::new(session.to_session()),
                });
            if is_taken_on {
                return;
            }
        }
        if is_command_terminal_session(&*session) {
            self.end_command_terminal_of_gone_agent(&session, true);
            return;
        }
        self.emit_agent_absent(&session);
        session.override_exit_code.set(Some(0));
        self.kill_now(session_id);
        session.status.set(SessionStatus::Exited);
        session.exit_code.set(Some(0));
        self.session_changed(&session);
    }
}

/// `judgesByIdentifiedOutput(session)`: nobody here sees the processes of an SSH host, so only its output
/// can tell.
fn judges_by_output(session: &ManagedSession) -> bool {
    is_on_ssh_host(session) && session.reports_agent_start
}
