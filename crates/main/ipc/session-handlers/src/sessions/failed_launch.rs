//! A launch that came to nothing: what the user is told, what its row says, and the one try after it.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_agent_core::adapter::Conversation;
use kangentic_automations::AbortController;
use kangentic_error_reporting::refusal::is_refusal;
use kangentic_ipc_task_lifecycle::agents::resume_miss::{FailedResume, ResumeMissOutcome};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_pty_lifecycle::spawn::agent_start_refused::AgentStartRefusedError;
use kangentic_pty_sessions::reports::launch::LaunchRetryOutcome;
use kangentic_pty_sessions::reports::launch::facts::is_user_setup_failure_class;
use kangentic_pty_sessions::reports::output_class::{LaunchOutputClass, line_too_long_sentence};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    LaunchStartPath, Session, SessionStatus, StartBlockedReason, SuspendedBy,
};
use kangentic_transition_engine::sessions::session_lifecycle::SessionRows;
use kangentic_workflows::service::service_app::PauseOutcome;

use super::AppSessions;
use super::parts::{NothingStarted, PauseRequest, ResumeRequest, StartedAgent};
use crate::app::{Failure, ProjectRepos};
use crate::task_parts::Work;

/// A session whose agent did not start.
#[derive(Clone)]
struct FailedLaunch {
    session_id: String,
    session: Session,
    project_id: String,
    kind: FailedLaunchKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FailedLaunchKind {
    /// The terminal still runs.
    NeverStarted,
    /// The shell itself ended.
    ShellDied,
}

impl FailedLaunchKind {
    /// `failureStage`
    const fn stage(self) -> &'static str {
        match self {
            Self::NeverStarted => "launch_failure_pause",
            Self::ShellDied => "launch_failure_park",
        }
    }
}

/// `markFreshLaunchFailed`: a conversation that never began is no reason to resume.
fn mark_fresh_launch_failed(
    repos: &ProjectRepos,
    project_id: &str,
    session: &Session,
    session_id: &str,
) -> Result<(), Failure> {
    let repos = repos.of(Some(project_id))?;
    if !session.resuming {
        repos.sessions().mark_launch_failed(session_id)?;
    }
    Ok(())
}

impl AppSessions {
    /// `notifyStartupFailureIfNamed`: tells the user why an agent did not start, when its output says so or a
    /// reason is given for when it does not.
    pub(super) fn notify_startup_failure(
        self: &Rc<Self>,
        session: &Session,
        project_id: &str,
        fallback_reason: Option<&'static str>,
    ) {
        if session.transient == Some(true) {
            return;
        }
        let agent_name = self.parts.sessions.agent_name(&session.id);
        let agent = agent_name.filter(|name| !name.is_empty());
        let agent = agent.and_then(|name| self.parts.agents.get(&name));
        let describes = agent
            .as_ref()
            .is_some_and(|agent| agent.describes_startup_failure());
        if !describes && fallback_reason.is_none() {
            return;
        }
        let reading = self.parts.sessions.raw_scrollback(&session.id);
        let (app, session, project_id) = (self.clone(), session.clone(), project_id.to_owned());
        self.spawn(async move {
            let told = async {
                let output = reading.await?;
                app.tell_startup_failure(
                    &output,
                    agent.as_deref(),
                    &session,
                    &project_id,
                    fallback_reason,
                )
                .await
            };
            if let Err(error) = told.await {
                app.report("startup_failure_read", &*error);
            }
        });
    }

    async fn tell_startup_failure(
        &self,
        output: &str,
        agent: Option<&dyn StartedAgent>,
        session: &Session,
        project_id: &str,
        fallback_reason: Option<&'static str>,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let named_by_cli = agent.and_then(|agent| agent.describe_startup_failure(output));
        let output_class = match fallback_reason {
            Some(_) => parts.sessions.output_class(&session.id).await?,
            None => None,
        };
        let account_id = session.account_id.as_deref();
        parts.accounts.note_output_class(output_class, account_id)?;
        let setup_line = agent
            .filter(|_| output_class.is_some_and(is_user_setup_failure_class))
            .and_then(|agent| agent.user_setup_line(output));
        let shell_refusal = if output_class == Some(LaunchOutputClass::LineTooLong) {
            line_too_long_sentence(output)
        } else {
            None
        };
        let is_named_by_cli = named_by_cli.as_ref().is_some_and(|text| !text.is_empty());
        let reason = named_by_cli
            .or(setup_line)
            .or(shell_refusal)
            .or_else(|| fallback_reason.map(str::to_owned));
        // An agent that names an empty reason hides the others, as in the original.
        let Some(reason) = reason.filter(|reason| !reason.is_empty()) else {
            return Ok(());
        };
        if is_named_by_cli {
            parts.sessions.note_exited_at_start(&session.id);
        }
        if let Err(error) =
            self.notify_blocked(&session.task_id, project_id, &*Failure::from(reason))
        {
            self.report("startup_failure_notice", &*error);
        }
        Ok(())
    }

    /// Tells the user that the task's agent does not start.
    fn notify_blocked(
        &self,
        task_id: &str,
        project_id: &str,
        error: &(dyn std::error::Error + 'static),
    ) -> Result<(), Failure> {
        let task = self
            .parts
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        match task {
            Some(task) => {
                self.parts
                    .notices
                    .blocked(&task, SpawnFailureStep::Agent, error, project_id)
            }
            None => Ok(()),
        }
    }

    /// `recordStartBlocked`
    fn record_start_blocked(&self, session_id: &str, project_id: &str, reason: StartBlockedReason) {
        self.parts.sessions.mark_start_blocked(session_id, reason);
        let written = self.parts.repos.of(Some(project_id)).and_then(|repos| {
            repos
                .sessions()
                .set_start_blocked_reason(session_id, reason)?;
            Ok(())
        });
        if let Err(error) = written {
            self.report("start_blocked_record", &*error);
            tracing::warn!("[SESSION_START] Could not record why a start failed: {error}");
        }
    }

    /// Writes down that the session's agent never ran, so that a resume of it starts anew.
    fn mark_agent_never_ran(
        &self,
        session_id: &str,
        project_id: &str,
        task_id: &str,
        what: &str,
    ) -> Result<(), Failure> {
        let repos = self.parts.repos.of(Some(project_id))?;
        if repos.sessions().mark_agent_never_ran(session_id)? {
            let (session, task) = (js::first_units(session_id, 8), js::first_units(task_id, 8));
            tracing::info!(
                "[AGENT-LAUNCH] session={session} task={task} ended {what}, so a resume of it starts fresh"
            );
        }
        Ok(())
    }

    /// `launch-ended-before-agent-ran`
    pub(super) fn ended_before_agent_ran(&self, session_id: &str, project_id: &str, task_id: &str) {
        if self.parts.app.is_shutting_down() {
            return;
        }
        let marked =
            self.mark_agent_never_ran(session_id, project_id, task_id, "before its agent ran");
        if let Err(error) = marked {
            self.report("agent_never_ran_mark", &*error);
        }
    }

    /// `launch-ended-agent-unseen`
    pub(super) fn ended_with_agent_unseen(
        self: &Rc<Self>,
        session_id: &str,
        project_id: &str,
        task_id: &str,
    ) {
        let locking = self.parts.locks.lock(task_id);
        let app = self.clone();
        let [session_id, project_id, task_id] =
            [session_id, project_id, task_id].map(str::to_owned);
        self.spawn(async move {
            let lock = locking.await;
            let judged = app
                .judge_unseen_agent(&session_id, &project_id, &task_id)
                .await;
            drop(lock);
            if let Err(error) = judged {
                app.report("agent_never_ran_mark", &*error);
            }
        });
    }

    /// The agent never ran when it left no conversation anywhere.
    async fn judge_unseen_agent(
        &self,
        session_id: &str,
        project_id: &str,
        task_id: &str,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        if parts.app.is_shutting_down() {
            return Ok(());
        }
        let record = parts
            .repos
            .of(Some(project_id))?
            .sessions()
            .find_by_any_id(session_id)?;
        let Some(record) = record.filter(|record| record.id == session_id) else {
            return Ok(());
        };
        let agent_session_id = record.agent_session_id.filter(|id| !id.is_empty());
        let agent = parts.agents.get_by_session_type(&record.session_type);
        let Some((agent_session_id, agent)) = agent_session_id.zip(agent) else {
            return Ok(());
        };
        let place = place_of_record(record.cli_target.as_deref());
        let conversation = |reported_path| Conversation {
            agent_session_id: agent_session_id.clone(),
            cwd: record.cwd.clone(),
            place: place.clone(),
            reported_path,
        };
        let located = agent.locate_history(conversation(record.transcript_path.clone()));
        if located.await?.is_some() {
            return Ok(());
        }
        if let Some(locating) = agent.locate_resume_history(conversation(None))
            && locating.await?.is_some_and(|path| !path.is_empty())
        {
            return Ok(());
        }
        if let Some(asking) = agent.running_home_may_hold(&agent_session_id, place.as_ref())
            && asking.await?
        {
            return Ok(());
        }
        if parts.app.is_shutting_down() {
            return Ok(());
        }
        let what = "before its agent showed and left no transcript";
        self.mark_agent_never_ran(session_id, project_id, task_id, what)
    }

    /// `agent-absent`
    pub(super) fn agent_absent(self: &Rc<Self>, session_id: &str, session: &Session) {
        if let Some(project_id) = self.project_of(session_id) {
            self.notify_startup_failure(session, &project_id, None);
        }
    }

    /// Pauses a session whose agent did not start, unless the task has another by then.
    fn pause_failed_start(
        &self,
        session_id: &str,
        session: &Session,
        project_id: &str,
    ) -> Work<'static, PauseOutcome> {
        let (repos, session) = (self.parts.repos.clone(), session.clone());
        let (paused, project) = (session_id.to_owned(), project_id.to_owned());
        let task_id = session.task_id.clone();
        let request = PauseRequest {
            project_id: Some(project_id.to_owned()),
            suspended_by: Some(SuspendedBy::System),
            still_eligible: Some(Box::new({
                let session_id = session_id.to_owned();
                move |live| live.id == session_id
            })),
            on_accepted: Some(Box::new(move || {
                mark_fresh_launch_failed(&repos, &project, &session, &paused)
            })),
        };
        self.parts.pauses.pause(&task_id, request)
    }

    /// `agent-never-started`
    pub(super) fn agent_never_started(self: &Rc<Self>, session_id: &str, session: &Session) {
        let Some(project_id) = self.project_of(session_id) else {
            self.parts.sessions.retire(session_id);
            return;
        };
        self.recover_failed_launch(FailedLaunch {
            session_id: session_id.to_owned(),
            session: session.clone(),
            project_id,
            kind: FailedLaunchKind::NeverStarted,
        });
    }

    /// The shell of a session ended before the agent's line ran in it.
    pub(super) fn shell_died(self: &Rc<Self>, session: Session, project_id: &str) {
        self.recover_failed_launch(FailedLaunch {
            session_id: session.id.clone(),
            session,
            project_id: project_id.to_owned(),
            kind: FailedLaunchKind::ShellDied,
        });
    }

    /// `parkExitedLaunch`: shows a session that is over as a paused one, which a try after it can resume.
    fn park_exited_launch(self: &Rc<Self>, launch: &FailedLaunch) -> Work<'static, PauseOutcome> {
        let locking = self.parts.locks.lock(&launch.session.task_id);
        let (app, launch) = (self.clone(), launch.clone());
        Box::pin(async move {
            let _lock = locking.await;
            let parts = &app.parts;
            let FailedLaunch {
                session_id,
                session,
                project_id,
                ..
            } = &launch;
            let live = parts.session_refs.reconcile(project_id, &session.task_id)?;
            let now = parts.sessions.get(session_id);
            if live.is_some() || now.is_none_or(|now| now.status != SessionStatus::Exited) {
                return Ok(PauseOutcome::Declined);
            }
            let repos = parts.repos.of(Some(project_id))?;
            let records = repos.sessions();
            let rows = SessionRows {
                sessions: &records,
                stamps: &*parts.repos.stamps,
            };
            if !rows.mark_suspended(session_id, SuspendedBy::System)? {
                return Ok(PauseOutcome::Declined);
            }
            if !session.resuming {
                records.mark_launch_failed(session_id)?;
            }
            Ok(if parts.sessions.park_failed_launch(session_id) {
                PauseOutcome::Paused
            } else {
                PauseOutcome::Declined
            })
        })
    }

    /// `recoverFailedLaunch`: puts the session away and tries once more in a new terminal. A session that cannot
    /// be put away and still has a terminal is retired.
    fn recover_failed_launch(self: &Rc<Self>, launch: FailedLaunch) {
        let parts = &self.parts;
        let note_retry = parts.sessions.retry_reporter(&launch.session_id);
        let retry_window = AbortController::new();
        let registered = parts
            .running_resumes
            .register(&launch.session.task_id, &retry_window);
        let parking = match launch.kind {
            FailedLaunchKind::NeverStarted => {
                self.pause_failed_start(&launch.session_id, &launch.session, &launch.project_id)
            }
            FailedLaunchKind::ShellDied => self.park_exited_launch(&launch),
        };
        let app = self.clone();
        self.spawn(async move {
            let retire = || {
                if launch.kind == FailedLaunchKind::NeverStarted {
                    app.parts.sessions.retire(&launch.session_id);
                }
            };
            match parking.await {
                Ok(PauseOutcome::Paused) => {}
                Ok(_) => {
                    note_retry(LaunchRetryOutcome::PauseDeclined);
                    retire();
                    return;
                }
                Err(error) => {
                    app.pause_failed(&launch, &error);
                    note_retry(LaunchRetryOutcome::PauseFailed);
                    retire();
                    return;
                }
            }
            let may_retry = match app.may_try_again(&launch).await {
                Ok(may_retry) => may_retry,
                Err(error) => {
                    app.pause_failed(&launch, &error);
                    note_retry(LaunchRetryOutcome::PauseFailed);
                    retire();
                    return;
                }
            };
            // From here on another resume of the task counts as one, and this no longer does.
            drop(registered);
            if app
                .parts
                .running_resumes
                .is_in_flight(&launch.session.task_id)
            {
                note_retry(LaunchRetryOutcome::OtherStart);
                return;
            }
            let refused = match may_retry {
                Err(outcome) => Some(outcome),
                Ok(()) if retry_window.signal().is_aborted() => Some(LaunchRetryOutcome::Stopped),
                Ok(()) => None,
            };
            if let Some(outcome) = refused {
                note_retry(outcome);
                app.notify_never_started(&launch);
                return;
            }
            let session = js::first_units(&launch.session_id, 8);
            tracing::warn!("[AGENT-LAUNCH] session={session} retrying on a fresh PTY");
            app.try_again(launch, note_retry).await;
        });
    }

    fn pause_failed(&self, launch: &FailedLaunch, error: &Failure) {
        tracing::warn!("[AGENT-LAUNCH] Pause after a failed launch failed: {error}");
        self.report(launch.kind.stage(), &**error);
    }

    /// Whether the launch may run once more, and otherwise why not.
    async fn may_try_again(
        &self,
        launch: &FailedLaunch,
    ) -> Result<Result<(), LaunchRetryOutcome>, Failure> {
        let missing = FailedResume {
            session_id: &launch.session_id,
            task_id: &launch.session.task_id,
            project_id: &launch.project_id,
        };
        let miss = self.parts.resume_misses.mark(missing).await?;
        if launch.session.resuming && miss == ResumeMissOutcome::LeftUnmarked {
            return Ok(Err(LaunchRetryOutcome::ResumeMiss));
        }
        Ok(
            if self.parts.sessions.may_retry(&launch.session_id).await? {
                Ok(())
            } else {
                Err(LaunchRetryOutcome::NotAllowed)
            },
        )
    }

    fn notify_never_started(self: &Rc<Self>, launch: &FailedLaunch) {
        self.record_start_blocked(
            &launch.session_id,
            &launch.project_id,
            StartBlockedReason::NeverStarted,
        );
        let reason = "The agent never reported that it started.";
        self.notify_startup_failure(&launch.session, &launch.project_id, Some(reason));
    }

    async fn try_again(
        self: &Rc<Self>,
        launch: FailedLaunch,
        note_retry: Rc<dyn Fn(LaunchRetryOutcome)>,
    ) {
        let launch = Rc::new(launch);
        let has_failed = Rc::new(Cell::new(false));
        let without_start = Rc::new(Cell::new(None));
        let request = ResumeRequest {
            project_id: Some(launch.project_id.clone()),
            start_path: Some(LaunchStartPath::Retry),
            on_failed: Some(Rc::new({
                let (app, launch, has_failed) = (self.clone(), launch.clone(), has_failed.clone());
                move || {
                    has_failed.set(true);
                    app.notify_never_started(&launch);
                }
            })),
            on_nothing_started: Some(Rc::new({
                let without_start = without_start.clone();
                move |reason| without_start.set(Some(reason))
            })),
            ..ResumeRequest::default()
        };
        let resumed = self
            .parts
            .resumes
            .resume(&launch.session.task_id, request)
            .await;
        let outcome = match resumed {
            Ok(_) if without_start.get() == Some(NothingStarted::Live) => {
                LaunchRetryOutcome::OtherStart
            }
            Ok(_) if has_failed.get() || without_start.get().is_some() => {
                LaunchRetryOutcome::StartFailed
            }
            Ok(Some(_)) => LaunchRetryOutcome::Made,
            Ok(None) => LaunchRetryOutcome::Overtaken,
            Err(error) => {
                tracing::warn!("[AGENT-LAUNCH] The retry could not start: {error}");
                if has_failed.get() {
                    LaunchRetryOutcome::StartFailed
                } else if is_refusal(&*error) {
                    LaunchRetryOutcome::Refused
                } else {
                    self.report("launch_retry", &*error);
                    self.notify_never_started(&launch);
                    LaunchRetryOutcome::StartFailed
                }
            }
        };
        note_retry(outcome);
    }

    /// `agent-start-refused`: a start from the queue that cannot work.
    pub(super) fn start_refused(
        self: &Rc<Self>,
        session_id: &str,
        session: &Session,
        refused: &Rc<AgentStartRefusedError>,
    ) {
        let Some(project_id) = self.project_of(session_id) else {
            self.parts.sessions.retire_refused(session_id);
            return;
        };
        let pausing = self.pause_failed_start(session_id, session, &project_id);
        let (app, refused) = (self.clone(), refused.clone());
        let (session_id, task_id) = (session_id.to_owned(), session.task_id.clone());
        self.spawn(async move {
            let told = match pausing.await {
                Ok(PauseOutcome::Paused) => {
                    app.record_start_blocked(&session_id, &project_id, refused.reason());
                    app.notify_blocked(&task_id, &project_id, &*refused)
                }
                Ok(_) => {
                    app.parts.sessions.retire_refused(&session_id);
                    return;
                }
                Err(error) => Err(error),
            };
            if let Err(error) = told {
                tracing::warn!("[SESSION_QUEUE] Pause after a refused start failed: {error}");
                app.report("refused_start_pause", &*error);
                app.parts.sessions.retire_refused(&session_id);
            }
        });
    }
}
