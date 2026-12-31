//! `src/main/design-serve/design-serve.ts`: runs a project's serve command in a task's worktree, so the task's
//! Design agent has the real page to draw from.
//!
//! The original's promises run whether or not anybody waits for them. So a start and a stop are tasks of their
//! own here, and both have to be asked for inside a tokio runtime. [`Settled`] waits for one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use futures_util::future::{BoxFuture, join_all};
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportLevel,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_escapes;
use kangentic_shared_domain::utils::{
    is_cmd_shell, is_fish_shell, is_nushell_shell, is_powershell_shell,
};
use kangentic_shared_types::{BoardServeConfig, SpawnRemote, SpawnSessionInput};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use kangentic_git_core::error::Cause;
use kangentic_git_core::git::blocking;
use kangentic_git_core::git_worktree_report::report;
use kangentic_shared_types::text_enum;

pub mod app_deps;
// The tests share stand-ins with kangentic-git-core, which look for its modules here.
#[cfg(test)]
use kangentic_git_core::{error, git, git_object_reader, line_count, remote_git, spawn_with_abort};
#[cfg(test)]
#[path = "../../git/core/src/test_support.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod test_support;

/// How long a server has to listen.
pub const SERVE_LISTEN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How often it is looked whether it does.
pub const SERVE_LISTEN_POLL: Duration = Duration::from_millis(1000);
/// How much of its output is kept.
pub const SERVE_OUTPUT_TAIL_LINES: usize = 20;
/// The most that is kept of a line with no end, in UTF-16 units.
const MAX_PARTIAL_LINE_CHARS: usize = 4096;

/// `serveLedgerKey(taskId)`: whose port it is. Not the task's own, whose ports its agent uses.
#[must_use]
pub fn serve_ledger_key(task_id: &str) -> String {
    format!("design-serve:{task_id}")
}

text_enum! {
    /// How far a server is.
    pub enum ServeState {
        Starting = "starting",
        Ready = "ready",
        Failed = "failed",
    }
}

/// `ServedBuild`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServedBuild {
    pub task_id: String,
    pub url: String,
    /// 0 when there was none to be had.
    pub port: u16,
    pub build_key: String,
    pub commit: String,
    pub dirty: bool,
    pub started_at: String,
    pub state: ServeState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<ServeFailure>,
}

/// `ServedBuild['failure']`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServeFailure {
    pub exit_code: Option<i64>,
    pub output_tail: String,
    /// It had served the page before.
    pub after_ready: bool,
}

/// `ServeTarget`: what to run for a task, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct ServeTarget {
    pub project_id: String,
    pub project_path: String,
    pub task_id: String,
    pub swimlane_id: String,
    pub cwd: String,
    pub serve: BoardServeConfig,
}

/// `WorktreeBuild`: what is in a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeBuild {
    pub commit: String,
    pub dirty: bool,
    pub diff_hash: Option<String>,
}

/// The shell a command is typed into.
#[derive(Debug, Clone, PartialEq)]
pub struct ServeShell {
    pub shell_name: String,
    /// The other computer it is on.
    pub remote: Option<SpawnRemote>,
}

/// An answer that takes a while, or why there is none.
pub type Answer<'a, T> = BoxFuture<'a, Result<T, Cause>>;

/// Ends a subscription to a session's output.
pub type ReleaseOutput = Box<dyn FnOnce() + Send>;

/// `DesignServeDeps`. [`app_deps::AppDeps`] is the app's.
pub trait DesignServeDeps: Send + Sync {
    /// The project's serve command.
    fn serve_for(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause>;
    /// `None` for a task that gets no server. It reads the database, so it can block.
    fn target(&self, project_id: &str, task_id: &str) -> Result<Option<ServeTarget>, Cause>;
    /// `None` when no port is free.
    fn reserve_port<'a>(&'a self, project_id: &'a str, task_id: &'a str)
    -> Answer<'a, Option<u16>>;
    fn release_port<'a>(&'a self, task_id: &'a str) -> BoxFuture<'a, ()>;
    fn read_build<'a>(&'a self, cwd: &'a str) -> Answer<'a, WorktreeBuild>;
    fn shell_for<'a>(&'a self, project_path: &'a str, cwd: &'a str) -> Answer<'a, ServeShell>;
    fn spawn(&self, input: SpawnSessionInput) -> Answer<'_, ()>;
    /// From here on the session's output comes to [`DesignServes::note_serve_output`].
    fn subscribe_output(&self, session_id: &str) -> ReleaseOutput;
    fn end_session<'a>(&'a self, session_id: &'a str) -> Answer<'a, ()>;
    fn is_listening<'a>(&'a self, project_id: &'a str, port: u16) -> Answer<'a, bool>;
    /// Closes the Design agent's page, if it shows this server.
    fn close_browser(&self, task_id: &str, served_url: &str);
    fn now_ms(&self) -> i64;
    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()>;
}

/// The end of a start or a stop, which goes on whether or not this is waited for.
#[derive(Debug, Clone, Default)]
pub struct Settled(Arc<CancellationToken>);

impl Settled {
    fn already() -> Self {
        let settled = Self::default();
        settled.0.cancel();
        settled
    }

    /// Waits until it is over.
    pub async fn wait(&self) {
        self.0.cancelled().await;
    }

    fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// `ServeRecord`
struct ServeRecord {
    build: ServedBuild,
    project_id: String,
    swimlane_id: String,
    /// The session of the command, also when it is over. It tells one start of a task from the next.
    session_id: Option<String>,
    /// Whether that session is one to listen to and to end.
    is_session_open: bool,
    release_output: Option<ReleaseOutput>,
    output_lines: Vec<String>,
    partial_line: String,
}

impl ServeRecord {
    fn new(target: &ServeTarget, build: ServedBuild, session_id: Option<String>) -> Self {
        Self {
            build,
            project_id: target.project_id.clone(),
            swimlane_id: target.swimlane_id.clone(),
            is_session_open: session_id.is_some(),
            session_id,
            release_output: None,
            output_lines: Vec::new(),
            partial_line: String::new(),
        }
    }

    /// `outputTailOf(record)`
    fn output_tail(&self) -> String {
        let partial = Some(&self.partial_line).filter(|line| !js::trim(line).is_empty());
        let lines: Vec<&str> = self
            .output_lines
            .iter()
            .chain(partial)
            .map(String::as_str)
            .collect();
        lines[lines.len().saturating_sub(SERVE_OUTPUT_TAIL_LINES)..].join("\n")
    }

    /// `markFailed(record, exitCode, fallbackReason)`
    fn mark_failed(&mut self, exit_code: Option<i64>, fallback_reason: &str) {
        let tail = self.output_tail();
        self.build.failure = Some(ServeFailure {
            exit_code,
            output_tail: if tail.is_empty() {
                fallback_reason.to_owned()
            } else {
                tail
            },
            after_ready: self.build.state == ServeState::Ready,
        });
        self.build.state = ServeState::Failed;
    }

    /// `forgetSession(record)`. The answer has to be called once the state is let go of.
    fn forget_session(&mut self) -> ForgottenSession {
        ForgottenSession {
            release_output: self.release_output.take(),
            open_session: self
                .session_id
                .clone()
                .filter(|_| std::mem::take(&mut self.is_session_open)),
        }
    }
}

#[derive(Default)]
struct ForgottenSession {
    release_output: Option<ReleaseOutput>,
    /// The session, when it was open until now.
    open_session: Option<String>,
}

impl ForgottenSession {
    fn release(self) -> Option<String> {
        if let Some(release_output) = self.release_output {
            release_output();
        }
        self.open_session
    }
}

/// A start that is on its way.
#[derive(Default)]
struct Start {
    settled: Settled,
    /// `cancelledStarts.has(taskId)`
    cancelled: CancellationToken,
    /// There is a build to tell of, or there will be none.
    published: CancellationToken,
    /// The column the task was in, once it was read.
    swimlane_id: OnceLock<String>,
    lane_was_read: CancellationToken,
}

impl Start {
    /// `serveDeps.target(projectId, taskId)`, and the column the start was made in. Called once.
    fn read_target(
        &self,
        deps: &dyn DesignServeDeps,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<ServeTarget>, Cause> {
        let target = deps.target(project_id, task_id)?;
        if let Some(target) = &target {
            let _ = self.swimlane_id.set(target.swimlane_id.clone());
            self.lane_was_read.cancel();
        }
        Ok(target)
    }
}

#[derive(Default)]
struct State {
    deps: Option<Arc<dyn DesignServeDeps>>,
    records: IndexMap<String, ServeRecord>,
    starts: HashMap<String, Arc<Start>>,
    stops: HashMap<String, Settled>,
}

impl State {
    /// The record of this one start. `None` when it was stopped.
    fn record_of(&mut self, task_id: &str, session_id: &str) -> Option<&mut ServeRecord> {
        let record = self.records.get_mut(task_id)?;
        (record.session_id.as_deref() == Some(session_id)).then_some(record)
    }

    /// `taskOfSession.get(sessionId)`, with its record.
    fn record_of_session(&mut self, session_id: &str) -> Option<&mut ServeRecord> {
        let is_its = |record: &&mut ServeRecord| {
            record.is_session_open && record.session_id.as_deref() == Some(session_id)
        };
        self.records.values_mut().find(is_its)
    }

    /// Calls off what runs for a task, and takes it out.
    fn take(&mut self, task_id: &str) -> Taken {
        let in_flight = self.starts.get(task_id).cloned();
        if let Some(start) = &in_flight {
            start.cancelled.cancel();
        }
        Taken {
            record: self.records.shift_remove(task_id),
            in_flight,
        }
    }
}

struct Taken {
    record: Option<ServeRecord>,
    in_flight: Option<Arc<Start>>,
}

struct Inner {
    reporter: ChokepointReporter,
    state: Mutex<State>,
}

/// Every server that runs for a Design agent. The app has one, and every clone is that one.
#[derive(Clone)]
pub struct DesignServes {
    inner: Arc<Inner>,
}

impl DesignServes {
    /// None yet, and none until [`Self::set_deps`].
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            inner: Arc::new(Inner {
                reporter: ChokepointReporter::new("design_serve", reports),
                state: Mutex::default(),
            }),
        }
    }

    /// Nothing outside this module is ever called while this is held.
    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn deps(&self) -> Option<Arc<dyn DesignServeDeps>> {
        self.state().deps.clone()
    }

    fn report(&self, error: &Cause, stage: &'static str) {
        report(
            &self.inner.reporter,
            &**error,
            &[("stage", stage)],
            ReportLevel::Error,
        );
    }

    /// `setDesignServeDeps(next)`. `None` forgets every server and ends none.
    pub fn set_deps(&self, next: Option<Arc<dyn DesignServeDeps>>) {
        let forgotten = {
            let mut state = self.state();
            if next.is_some() {
                state.deps = next;
                return;
            }
            std::mem::take(&mut *state)
        };
        for start in forgotten.starts.values() {
            start.published.cancel();
        }
        for mut record in forgotten.records.into_values() {
            record.forget_session().release();
        }
    }

    /// `servedBuildFor(taskId)`
    #[must_use]
    pub fn served_build_for(&self, task_id: &str) -> Option<ServedBuild> {
        self.state()
            .records
            .get(task_id)
            .map(|record| record.build.clone())
    }

    /// `servedBuilds()`: the ones that did not fail.
    #[must_use]
    pub fn served_builds(&self) -> Vec<ServedBuild> {
        let state = self.state();
        let builds = state.records.values().map(|record| &record.build);
        builds
            .filter(|build| build.state != ServeState::Failed)
            .cloned()
            .collect()
    }

    /// `hasServeCommand(projectPath)`. It reads the board's settings, so it can block.
    #[must_use]
    pub fn has_serve_command(&self, project_path: &str) -> bool {
        let Some(deps) = self.deps() else {
            return false;
        };
        match deps.serve_for(project_path) {
            Ok(serve) => serve.is_some(),
            Err(error) => {
                self.report(&error, "read_config");
                false
            }
        }
    }

    /// `ensureDesignServe(projectId, taskId)`: starts the task's server unless it runs or is starting. One
    /// that failed starts again.
    ///
    /// The task is read before this returns, so it can block: a move that comes next has to find the column the
    /// start was made in, and not the one it moved to.
    pub fn ensure_design_serve(&self, project_id: &str, task_id: &str) -> Settled {
        let mut state = self.state();
        let Some(deps) = state.deps.clone() else {
            return Settled::already();
        };
        if let Some(start) = state.starts.get(task_id) {
            return start.settled.clone();
        }
        let was_stopping = state.stops.contains_key(task_id);
        let before = match state.records.get(task_id) {
            Some(record) if record.build.state != ServeState::Failed => return Settled::already(),
            // Before the start is noted: a stop calls off a start it finds, and waits for it.
            Some(_) => Some(self.stop(&mut state, task_id)),
            None => None,
        };
        let start = Arc::new(Start::default());
        state.starts.insert(task_id.to_owned(), Arc::clone(&start));
        drop(state);

        let settled = start.settled.clone();
        let finish = FinishStart {
            serves: self.clone(),
            task_id: task_id.to_owned(),
            start,
        };
        // The original reads it after the stop. One made here has no session to end, so there it is over at once.
        let waits_for_older_stop = before.is_some() && was_stopping;
        let read =
            (!waits_for_older_stop).then(|| finish.start.read_target(&*deps, project_id, task_id));
        let project_id = project_id.to_owned();
        tokio::spawn(async move {
            let FinishStart {
                serves,
                task_id,
                start,
            } = &finish;
            if let Some(stop) = before {
                if waits_for_older_stop {
                    // It may be waiting for this very start.
                    tokio::select! {
                        () = stop.wait() => {}
                        () = start.cancelled.cancelled() => {}
                    }
                } else {
                    stop.wait().await;
                }
                if start.cancelled.is_cancelled() {
                    return;
                }
            }
            let target = match read {
                Some(target) => target,
                None => {
                    let (deps, start, task_id) =
                        (Arc::clone(&deps), Arc::clone(start), task_id.clone());
                    blocking(move || start.read_target(&*deps, &project_id, &task_id)).await
                }
            };
            let started = match target {
                Ok(Some(target)) => serves.start_serve(&*deps, start, target).await,
                Ok(None) => Ok(()),
                Err(error) => Err(error),
            };
            // Kept: the original only reports this, so the agent is not told that nothing was started.
            if let Err(error) = started {
                serves.report(&error, "start");
            }
        });
        settled
    }

    /// `publishRecord(taskId, record)`
    fn publish(state: &mut State, start: &Start, task_id: &str, record: ServeRecord) {
        state.records.insert(task_id.to_owned(), record);
        start.published.cancel();
    }

    /// `startServe(serveDeps, projectId, taskId)`, from where the target is known.
    async fn start_serve(
        &self,
        deps: &dyn DesignServeDeps,
        start: &Start,
        target: ServeTarget,
    ) -> Result<(), Cause> {
        let task_id = target.task_id.as_str();
        let port = deps.reserve_port(&target.project_id, task_id).await?;
        if start.cancelled.is_cancelled() {
            if port.is_some() {
                deps.release_port(task_id).await;
            }
            return Ok(());
        }
        let mut build = ServedBuild {
            task_id: task_id.to_owned(),
            url: port.map_or_else(
                || target.serve.url.clone(),
                |port| fill_serve_template(&target.serve.url, port),
            ),
            port: port.unwrap_or(0),
            build_key: String::new(),
            commit: String::new(),
            dirty: false,
            started_at: js::to_iso_string(
                Timestamp::from_millisecond(deps.now_ms()).unwrap_or_default(),
            ),
            state: ServeState::Starting,
            failure: None,
        };
        let publish_failed = |build: ServedBuild, reason: &str| {
            let mut record = ServeRecord::new(&target, build, None);
            record.mark_failed(None, reason);
            Self::publish(&mut self.state(), start, task_id, record);
        };
        let Some(port) = port else {
            let reason = "No port in the dev-port range was free for the serve command.";
            publish_failed(build, reason);
            return Ok(());
        };
        let worktree = match deps.read_build(&target.cwd).await {
            Ok(worktree) => worktree,
            Err(error) => {
                let reason = format!("git could not read the worktree's commit: {error}");
                publish_failed(build, &reason);
                return Ok(());
            }
        };
        build.build_key = build_key_of(&worktree);
        build.commit = worktree.commit;
        build.dirty = worktree.dirty;
        let session_id = Uuid::new_v4().to_string();
        let is_published = {
            let mut state = self.state();
            // A stop calls the start off under the same lock, so it finds the record or this finds the stop.
            let is_wanted = !start.cancelled.is_cancelled();
            if is_wanted {
                let record = ServeRecord::new(&target, build, Some(session_id.clone()));
                Self::publish(&mut state, start, task_id, record);
            }
            is_wanted
        };
        if !is_published {
            deps.release_port(task_id).await;
            return Ok(());
        }
        self.keep_output_subscription(task_id, &session_id, deps.subscribe_output(&session_id));

        match self.run_command(deps, &target, port, &session_id).await {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(error) => {
                self.report(&error, "spawn");
                self.fail(
                    task_id,
                    &session_id,
                    "The serve command could not be started.",
                );
                self.end_serve_session(deps, &session_id).await;
                return Ok(());
            }
        }
        if self.state().record_of(task_id, &session_id).is_none() {
            self.end_serve_session(deps, &session_id).await;
            return Ok(());
        }
        // Kept: when it cannot be asked, the original only reports it, and the build stays as one that starts.
        self.wait_for_listen(deps, &target, port, &session_id).await
    }

    /// Listens to the output of a serve until it ends.
    ///
    /// One that ended before this lets go at once, on purpose. 0.74.0 went on listening until the serve was
    /// stopped. Nobody sees a difference, because output that comes after the end is dropped either way.
    fn keep_output_subscription(
        &self,
        task_id: &str,
        session_id: &str,
        release_output: ReleaseOutput,
    ) {
        let not_wanted = {
            let mut state = self.state();
            match state
                .record_of(task_id, session_id)
                .filter(|record| record.is_session_open)
            {
                Some(record) => {
                    record.release_output = Some(release_output);
                    None
                }
                None => Some(release_output),
            }
        };
        if let Some(release_output) = not_wanted {
            release_output();
        }
    }

    /// Whether the command was started. It is not when the server was stopped before that.
    async fn run_command(
        &self,
        deps: &dyn DesignServeDeps,
        target: &ServeTarget,
        port: u16,
        session_id: &str,
    ) -> Result<bool, Cause> {
        let shell = deps.shell_for(&target.project_path, &target.cwd).await?;
        if self
            .state()
            .record_of(&target.task_id, session_id)
            .is_none()
        {
            return Ok(false);
        }
        let command = fill_serve_template(&target.serve.command, port);
        let command = wrap_serve_command(&command, &shell.shell_name);
        let input = serve_spawn_input(session_id, target, &command, shell.remote.as_ref());
        deps.spawn(input).await?;
        Ok(true)
    }

    /// Marks a start as failed, unless it was stopped. The session that was open for it until now.
    fn fail(&self, task_id: &str, session_id: &str, reason: &str) -> Option<String> {
        let forgotten = {
            let mut state = self.state();
            let record = state.record_of(task_id, session_id)?;
            record.mark_failed(None, reason);
            record.forget_session()
        };
        forgotten.release()
    }

    /// `waitForListen(serveDeps, record)`
    async fn wait_for_listen(
        &self,
        deps: &dyn DesignServeDeps,
        target: &ServeTarget,
        port: u16,
        session_id: &str,
    ) -> Result<(), Cause> {
        let timeout_ms = i64::try_from(SERVE_LISTEN_TIMEOUT.as_millis()).unwrap_or(i64::MAX);
        let deadline = deps.now_ms().saturating_add(timeout_ms);
        let is_starting = |record: &&mut ServeRecord| record.build.state == ServeState::Starting;
        let task_id = &target.task_id;
        while self
            .state()
            .record_of(task_id, session_id)
            .filter(is_starting)
            .is_some()
        {
            if deps.is_listening(&target.project_id, port).await? {
                let mut state = self.state();
                if let Some(record) = state.record_of(task_id, session_id).filter(is_starting) {
                    record.build.state = ServeState::Ready;
                }
                return Ok(());
            }
            if deps.now_ms() >= deadline {
                let minutes = SERVE_LISTEN_TIMEOUT.as_secs() / 60;
                let reason = format!(
                    "The serve command did not listen on port {port} within {minutes} minutes."
                );
                if let Some(open_session) = self.fail(task_id, session_id, &reason) {
                    self.end_serve_session(deps, &open_session).await;
                }
                return Ok(());
            }
            deps.sleep(SERVE_LISTEN_POLL).await;
        }
        Ok(())
    }

    async fn end_serve_session(&self, deps: &dyn DesignServeDeps, session_id: &str) {
        if let Err(error) = deps.end_session(session_id).await {
            self.report(&error, "stop");
        }
    }

    /// `noteServeOutput(sessionId, data)`
    pub fn note_serve_output(&self, session_id: &str, data: &str) {
        if self.state().record_of_session(session_id).is_none() {
            return;
        }
        let data = strip_ansi_escapes(data)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut state = self.state();
        let Some(record) = state.record_of_session(session_id) else {
            return;
        };
        let text = std::mem::take(&mut record.partial_line) + &data;
        let (lines, partial) = text.rsplit_once('\n').unwrap_or(("", &text));
        let lines = lines.split('\n').filter(|line| !js::trim(line).is_empty());
        record
            .output_lines
            .extend(lines.map(|line| js::trim_end(line).to_owned()));
        record.partial_line = js::last_units(partial, MAX_PARTIAL_LINE_CHARS).to_owned();
        let extra = record
            .output_lines
            .len()
            .saturating_sub(SERVE_OUTPUT_TAIL_LINES);
        record.output_lines.drain(..extra);
    }

    /// `noteServeExit(sessionId, exitCode)`
    pub fn note_serve_exit(&self, session_id: &str, exit_code: Option<i64>) {
        let (forgotten, build, deps) = {
            let mut state = self.state();
            let deps = state.deps.clone();
            let Some(record) = state.record_of_session(session_id) else {
                return;
            };
            record.mark_failed(exit_code, "The serve command exited with no output.");
            (record.forget_session(), record.build.clone(), deps)
        };
        forgotten.release();
        if let Some(deps) = deps {
            deps.close_browser(&build.task_id, &build.url);
        }
    }

    /// `stopDesignServe(taskId)`
    pub fn stop_design_serve(&self, task_id: &str) -> Settled {
        let mut state = self.state();
        if let Some(start) = state.starts.get(task_id) {
            start.cancelled.cancel();
        }
        self.stop(&mut state, task_id)
    }

    /// The stop that runs, or a new one.
    fn stop(&self, state: &mut State, task_id: &str) -> Settled {
        if let Some(running) = state.stops.get(task_id) {
            return running.clone();
        }
        let settled = Settled::default();
        state.stops.insert(task_id.to_owned(), settled.clone());
        let taken = state.take(task_id);
        let finish = FinishStop {
            serves: self.clone(),
            task_id: task_id.to_owned(),
            settled: settled.clone(),
        };
        tokio::spawn(async move {
            finish.serves.stop_now(&finish.task_id, taken).await;
        });
        settled
    }

    /// `stopServeNow(taskId)`. The port is free again only after the server's session has ended.
    fn stop_now<'a>(&'a self, task_id: &'a str, taken: Taken) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let had_record = taken.record.is_some();
            if let Some(mut record) = taken.record {
                let deps = self.deps();
                if let Some(deps) = &deps {
                    deps.close_browser(task_id, &record.build.url);
                }
                let open_session = record.forget_session().release();
                if let (Some(session_id), Some(deps)) = (open_session, deps) {
                    self.end_serve_session(&*deps, &session_id).await;
                }
            }
            if let Some(start) = taken.in_flight {
                start.settled.wait().await;
                let taken = {
                    let mut state = self.state();
                    state
                        .records
                        .contains_key(task_id)
                        .then(|| state.take(task_id))
                };
                if let Some(taken) = taken {
                    self.stop_now(task_id, taken).await;
                }
            }
            if had_record && let Some(deps) = self.deps() {
                deps.release_port(task_id).await;
            }
        })
    }

    /// `stopDesignServeIfLeftColumn(taskId, swimlaneId)`
    pub async fn stop_design_serve_if_left_column(&self, task_id: &str, swimlane_id: &str) {
        let (lane, start) = {
            let state = self.state();
            let lane = state
                .records
                .get(task_id)
                .map(|record| record.swimlane_id.clone());
            (lane, state.starts.get(task_id).cloned())
        };
        let started_in = match (lane, start) {
            (None, Some(start)) => {
                // Another thread may still be reading the task.
                start.lane_was_read.cancelled().await;
                start.swimlane_id.get().cloned()
            }
            (lane, _) => lane,
        };
        if started_in.is_some_and(|started_in| started_in != swimlane_id) {
            self.stop_design_serve(task_id).wait().await;
        }
    }

    /// `stopDesignServesOfProject(projectId)`
    ///
    /// Kept: the original looks at the builds only. A start that still reserves its port or reads its commit
    /// has none, so it goes on after its project was closed.
    pub async fn stop_design_serves_of_project(&self, project_id: &str) {
        let task_ids: Vec<String> = {
            let state = self.state();
            let records = state.records.values();
            records
                .filter(|record| record.project_id == project_id)
                .map(|record| record.build.task_id.clone())
                .collect()
        };
        let stops: Vec<Settled> = task_ids
            .iter()
            .map(|task_id| self.stop_design_serve(task_id))
            .collect();
        join_all(stops.iter().map(Settled::wait)).await;
    }

    /// `designServeLineFor(projectPath, taskId)`: what a Design agent is told of its page.
    pub async fn design_serve_line_for(
        &self,
        project_path: Option<&str>,
        task_id: &str,
    ) -> Option<String> {
        let project_path = project_path.filter(|path| !path.is_empty())?;
        let start = {
            let state = self.state();
            state.deps.as_ref()?;
            let start = state.starts.get(task_id).cloned();
            start.filter(|_| !state.records.contains_key(task_id))
        };
        if let Some(start) = start {
            start.published.cancelled().await;
        }
        if let Some(build) = self.served_build_for(task_id) {
            return Some(serve_line_of(&build));
        }
        let (serves, project_path) = (self.clone(), project_path.to_owned());
        let has_command = blocking(move || serves.has_serve_command(&project_path)).await;
        (!has_command).then(|| NO_SERVE_LINE.to_owned())
    }
}

/// What is left to do when a start is over, however it ended.
struct FinishStart {
    serves: DesignServes,
    task_id: String,
    start: Arc<Start>,
}

impl Drop for FinishStart {
    fn drop(&mut self) {
        self.start.published.cancel();
        self.start.lane_was_read.cancel();
        let mut state = self.serves.state();
        if state
            .starts
            .get(&self.task_id)
            .is_some_and(|start| Arc::ptr_eq(start, &self.start))
        {
            state.starts.remove(&self.task_id);
        }
        drop(state);
        self.start.settled.0.cancel();
    }
}

/// What is left to do when a stop is over.
struct FinishStop {
    serves: DesignServes,
    task_id: String,
    settled: Settled,
}

impl Drop for FinishStop {
    fn drop(&mut self) {
        let mut state = self.serves.state();
        if state
            .stops
            .get(&self.task_id)
            .is_some_and(|stop| stop.is_same(&self.settled))
        {
            state.stops.remove(&self.task_id);
        }
        drop(state);
        self.settled.0.cancel();
    }
}

/// `fillServeTemplate(text, port)`. A kept bug of [`interpolate_template`] shows here too: `{{constructor}}`
/// and the like are filled in, and not left as written.
#[must_use]
pub fn fill_serve_template(text: &str, port: u16) -> String {
    let vars = TemplateVars::from_iter([("port".to_owned(), port.to_string())]);
    interpolate_template(text, &vars)
}

/// `wrapServeCommand(command, shellName)`: has the shell end with the command, and with its exit code.
#[must_use]
pub fn wrap_serve_command(command: &str, shell_name: &str) -> String {
    if is_nushell_shell(shell_name) {
        format!("{command}; exit $env.LAST_EXIT_CODE")
    } else if is_fish_shell(shell_name) {
        format!("{command}; exit $status")
    } else if is_powershell_shell(shell_name) {
        format!(
            "$global:LASTEXITCODE = $null; {command}; \
             if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }} else {{ exit 1 }}"
        )
    } else if is_cmd_shell(shell_name) {
        format!("{command} & exit")
    } else {
        format!("{command}; exit $?")
    }
}

/// `serveSpawnInput(input)`: a shell pane that belongs to no task, so it takes no agent's place. Only its
/// process tag names the task.
#[must_use]
pub fn serve_spawn_input(
    session_id: &str,
    target: &ServeTarget,
    command: &str,
    remote: Option<&SpawnRemote>,
) -> SpawnSessionInput {
    let mut input = json!({
        "id": session_id,
        "taskId": Uuid::new_v4(),
        "projectId": target.project_id,
        "command": command,
        "cwd": target.cwd,
        "startPath": "shell_pane",
        "transient": true,
        "shellFor": { "kind": "task", "taskId": Uuid::new_v4() },
        "processTag": target.task_id,
        "exitSequence": [],
    });
    if let Some(remote) = remote {
        input["remote"] = json!(remote);
    }
    #[expect(
        clippy::expect_used,
        reason = "the keys are constants, the values are texts, and a test reads both forms"
    )]
    serde_json::from_value(input).expect("a serve session is a session")
}

/// `buildKeyOf(build)`
#[must_use]
pub fn build_key_of(build: &WorktreeBuild) -> String {
    let short = js::first_units(&build.commit, 7);
    match build.diff_hash.as_deref() {
        Some(diff_hash) if build.dirty && !diff_hash.is_empty() => format!("{short}-{diff_hash}"),
        _ => short.to_owned(),
    }
}

/// `diffHashOf(diffOutput, untrackedFiles)`
#[must_use]
pub fn diff_hash_of(diff_output: &str, untracked_files: &[&str]) -> String {
    let mut sorted = untracked_files.to_vec();
    sorted.sort_by(|left, right| js::compare_units(left, right));
    let hash = Sha256::new()
        .chain_update(diff_output)
        .chain_update("\0")
        .chain_update(sorted.join("\n"))
        .finalize();
    hash.iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `joinDesignLines(...lines)`
#[must_use]
pub fn join_design_lines(lines: &[Option<&str>]) -> Option<String> {
    let present: Vec<&str> = lines
        .iter()
        .flatten()
        .copied()
        .filter(|line| !line.is_empty())
        .collect();
    (!present.is_empty()).then(|| present.join("\n"))
}

/// What the agent is told in a project with no serve command.
pub const NO_SERVE_LINE: &str = concat!(
    "This project names no serve command, so Kangentic serves no page to capture. ",
    "Draw Current from a screenshot of the app, added with kangentic_artifact_original and path, ",
    "and the options as wireframes beside it.",
);

const FAILED_ADVICE: &str = concat!(
    "Fix the command in kangentic.json, or draw Current from a screenshot of the app, ",
    "added with kangentic_artifact_original and path.",
);

/// `serveLineOf(build)`
fn serve_line_of(build: &ServedBuild) -> String {
    let url = &build.url;
    let serving = format!(
        "Kangentic serves this task's worktree at {url} with the project's serve command. \
         kangentic_artifact_kit opens it in your browser, a hidden page of your own, \
         and captures the page it shows."
    );
    match (build.state, &build.failure) {
        (ServeState::Failed, failure) => {
            let failure = failure.as_ref();
            let exit_code = failure.and_then(|failure| failure.exit_code);
            let ending = if failure.is_some_and(|failure| failure.after_ready) {
                let code = exit_code.map_or_else(String::new, |code| format!(" with code {code}"));
                format!(
                    "served {url}, then exited{code}, so the page is gone. \
                     The next message to you starts it again."
                )
            } else if let Some(code) = exit_code {
                format!("exited with code {code} before it served {url}.")
            } else {
                format!("did not serve {url}.")
            };
            let tail = failure.map_or("", |failure| &failure.output_tail);
            format!(
                "Kangentic ran the project's serve command for this task's worktree, and it {ending} \
                 Its last output:\n{tail}\n{FAILED_ADVICE}"
            )
        }
        (ServeState::Starting, _) => format!(
            "{serving} It is still starting: when kangentic_artifact_kit says so, \
             call it again in a moment."
        ),
        (ServeState::Ready, _) => serving,
    }
}

#[cfg(test)]
#[path = "design_serve_tests.rs"]
mod tests;
