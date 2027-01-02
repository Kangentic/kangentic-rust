//! `session-spawn-flow.ts`: starts a session, from the request to the first typed line, and handles its end.

mod environment;
mod grid;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use kangentic_activity_tracking::local_time::parse_date;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, SshCliPlace, local_path_to_host, place_from_stored, root_path_to_host,
};
use kangentic_agent_common::agent::cli::npm_shim_target::{NpmShims, batch_shim_environment_of};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    WSL_HOOK_DIRECTORY_ENV, wsl_hook_paths,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::hooks::{HookNode, HookNodeState};
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_mobile_bridge_relay::report::system_code;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::{
    SessionStatus, SessionUsageModel, SessionUsagePatch, SpawnSessionInput, StoredCliTarget,
};
use tokio::sync::oneshot;

use self::environment::{LocalEnvironment, local_environment};
use self::grid::{MIN_COLS, MIN_ROWS, spawn_grid, usable};
use super::adapter_lifecycle::{
    CommandHolds, SessionContext, attach_adapter, dispose_adapter_attachment,
};
use super::carried_session::{CarriedFiles, CarriedSession};
use super::pty_kill::safe_kill_pty;
use super::quoted_session_ids::quoted_id_tokens;
use super::session_id_manager::SessionIdStart;
use super::session_parts::SessionParts;
use crate::Platform;
use crate::agent_parser::AgentParser;
use crate::launch_reports::FailureReports;
use crate::main_thread::{MainThread, SessionFiles, iso_text};
use crate::pty_handle::PtyHandle;
use crate::readers::session_history_reader::SessionHistoryAttach;
use crate::readers::status_file_reader::{StatusFileAttach, reset_status_files};
use crate::readers::{ReadFrom, at_stage, io_failure, short};
use crate::remote_sessions::{
    LiveRefusalInput, LiveRefusals, RemoteHold, RemoteLauncher, RemoteRegistration, RemoteSessions,
    SiblingHostRemoval, TranscriptRequest,
};
use crate::session_host::{PtyExit, SessionHost, SpawnParams, SpawnSessions};
use crate::session_row::{Grid, NewSessionState, RunningSession, SessionRow, SessionRows};
use crate::spawn::agent_start_refused::{
    AgentStartRefusedError, StartRefusal, assert_agent_cwd_exists,
};
use crate::spawn::pty_spawn::failure::RemoteSpawnStep;
use crate::spawn::pty_spawn::{
    ShellInvocation, SpawnCwdResolution, resolve_agent_shell_args, resolve_shell_args,
    resolve_spawn_cwd,
};
use crate::spawn::remote_spawn::{REMOTE_HOST_PLATFORM, RemoteSpawnPlan, plan_remote_spawn};
use crate::spawn::spawn_failure_handler::{
    SpawnAttempt, SpawnFailureContext, SpawnRequest, exit_sequence_of, handle_spawn_failure,
    new_session,
};
use crate::spawn::start_error::{LiveRefusal, LiveRefusalOutcome, SpawnFailure, StartError};
use crate::spawn::start_gate::{AskedStart, StartGate};
use crate::spawn::typed_launch::{
    Launcher, TYPED_LINE_BYTE_BUDGET, TypedLaunch, launch_refusal, launcher_file_path,
};
use crate::spawn::typed_launch_input::TypedLaunchSource;

/// How long a start waits to learn whether there is a `node` for the agent's hooks.
const HOOK_NODE_WAIT: Duration = Duration::from_secs(5);
/// How long after its start a shell gets its first line, unless it says before that it reads.
const TYPE_AFTER: Duration = Duration::from_millis(100);
/// How long after the line that changes the folder the command follows.
const TYPE_COMMAND_AFTER_FOLDER: Duration = Duration::from_millis(200);

/// Why a start ended with no row. A terminal that could not be started has a row, which shows the error.
#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("Cannot spawn session during shutdown")]
    ShuttingDown,
    /// The agent cannot start like this, which was clear before it had a terminal.
    #[error(transparent)]
    Refused(#[from] AgentStartRefusedError),
    /// An `AbortError` in the original.
    #[error("The session was ended while it was being spawned")]
    Ended,
    #[error("This session needs its host connection and its session folder, and one is missing.")]
    NoHostConnection,
    /// A terminal on a host that could not be taken back. It is still there.
    #[error("{}", .0.error.message)]
    TakeBack(Box<StartError>),
    /// `getShell()` failed, with its message.
    #[error("{0}")]
    NoShell(String),
}

impl SpawnError {
    /// The original's name for the error, which its callers and reports read.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Ended => "AbortError",
            Self::Refused(refusal) => refusal.name(),
            Self::TakeBack(error) => &error.error.name,
            _ => "Error",
        }
    }
}

/// `SpawnFlowContext`: everything a start works with.
pub struct SpawnFlow {
    pub main: MainThread,
    pub rows: Rc<dyn SessionRows>,
    pub host: Rc<dyn SessionHost>,
    pub sessions: Rc<dyn SpawnSessions>,
    pub parts: Rc<dyn SessionParts>,
    pub reports: FailureReports,
    /// The session manager's.
    pub reporter: Arc<ChokepointReporter>,
    pub holds: Rc<CommandHolds>,
    /// `None` when the app has no hosts.
    pub remote: Option<Rc<dyn RemoteSessions>>,
    pub refusals: Rc<dyn LiveRefusals>,
    pub hook_node: Arc<HookNode>,
    /// `os.homedir()`
    pub home: String,
    /// Only a preview has one.
    pub gate: Option<Rc<dyn StartGate>>,
}

/// A start on an SSH host.
struct Remote {
    plan: RemoteSpawnPlan,
    place: Option<SshCliPlace>,
    /// The session's folder, as the host names it.
    session_directory: Option<String>,
}

/// `RejoinSpawn`: a terminal that ran while this app did not.
pub struct RejoinSpawn {
    pub pty: Rc<dyn PtyHandle>,
    /// The command and prompt its agent was started with, for the ids in them. Neither is typed again.
    pub opening_text: Option<String>,
    /// What the app before this one knew. `None` for a terminal on an SSH host, whose agent counts as idle until it says
    /// more.
    pub carried: Option<Box<CarriedSession>>,
}

/// What a terminal that is taken back was, next to one that was just started.
#[derive(Clone, Copy)]
struct Rejoined<'a> {
    files: Option<&'a CarriedFiles>,
    started_at_ms: Option<f64>,
}

/// What is known of a start once its session has an id.
struct Start {
    id: String,
    shell: String,
    shell_exe: String,
    /// Typed whole when its launcher cannot be written.
    typed_launch: Option<TypedLaunch>,
    /// What the terminal runs in. It keeps what the first `typed_launch` sets when that is replaced.
    env: Environment,
    remote: Option<Remote>,
    siblings: Vec<Rc<dyn SessionRow>>,
    cwd: SpawnCwdResolution,
    grid: Grid,
    project_id: String,
    is_wsl_shell: bool,
    node_on_path: HookNodeState,
    /// What of the command could be read as a session id. The terminal shows the command, and the agent's id is read
    /// from what it shows. A start that has its id needs them too, for the scan at a pause.
    quoted_session_ids: Vec<String>,
    /// Set for a start that registers with an SSH host.
    hold: Option<Rc<RemoteHold>>,
}

impl Start {
    fn release_remote(&self) {
        if let Some(hold) = &self.hold {
            hold.release();
        }
    }
}

fn given(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

fn status_path(input: &SpawnSessionInput) -> Option<&str> {
    given(input.status_output_path.as_ref())
}

fn events_path(input: &SpawnSessionInput) -> Option<&str> {
    given(input.events_output_path.as_ref())
}

fn agent_session_id(input: &SpawnSessionInput) -> Option<&str> {
    given(input.agent_session_id.as_ref().and_then(Option::as_ref))
}

fn cli_target(input: &SpawnSessionInput) -> Option<&StoredCliTarget> {
    input.cli_target.as_ref().and_then(Option::as_ref)
}

fn is_shell_pane(input: &SpawnSessionInput) -> bool {
    input.shell_for.as_ref().is_some_and(Option::is_some)
}

fn own_environment(input: &SpawnSessionInput) -> Option<Environment> {
    let own = input.env.as_ref()?.iter();
    Some(
        own.map(|(name, value)| (name.clone(), value.0.clone()))
            .collect(),
    )
}

/// `refusedAgentOf(input)`
fn agent_name_of(request: &SpawnRequest) -> Option<String> {
    let from_adapter = || request.agent.as_ref().and_then(|agent| agent.name());
    request.input.agent_name.clone().or_else(from_adapter)
}

/// `pickCarryoverSource(siblings, reusedId)`: the newest row of the task, whose terminal the new one goes on
/// from. A placeholder whose id is used again has none, so it is only the source when it is the only row.
fn carryover_source<'a>(
    siblings: &'a [Rc<dyn SessionRow>],
    reused_id: &str,
) -> Option<&'a Rc<dyn SessionRow>> {
    let mut source: Option<&Rc<dyn SessionRow>> = None;
    for sibling in siblings.iter().filter(|sibling| sibling.id() != reused_id) {
        // The first of two that started at the same time stays.
        if source.is_none_or(|source| sibling.started_at() > source.started_at()) {
            source = Some(sibling);
        }
    }
    source.or_else(|| siblings.first())
}

impl SpawnFlow {
    const fn platform(&self) -> Platform {
        self.reports.platform
    }

    /// `performSpawn(input, context, rejoin)`. `rejoin` is a terminal a host kept running, which is taken back
    /// and not started.
    ///
    /// Poll it on the main thread, inside a tokio runtime. Its caller drops it only when the app ends: a start
    /// that is no longer wanted is one [`SpawnSessions::is_spawn_cancelled`] answers yes for.
    ///
    /// # Errors
    /// When there is no row for the session. See [`SpawnError`].
    pub async fn perform_spawn(
        self: &Rc<Self>,
        request: SpawnRequest,
        mut rejoin: Option<RejoinSpawn>,
    ) -> Result<Rc<dyn SessionRow>, SpawnError> {
        if self.sessions.is_shutting_down() {
            return Err(SpawnError::ShuttingDown);
        }
        let input = &request.input;
        let mut start = self.prepare(&request, rejoin.as_ref()).await?;

        if rejoin.is_none() && (status_path(input).is_some() || events_path(input).is_some()) {
            reset_status_files(&self.main, status_path(input), events_path(input)).await;
            self.check_not_ended(&start.id)?;
        }
        let registration = match &start.hold {
            Some(_) => {
                self.register_on_host(&request, &start, rejoin.is_some())
                    .await?
            }
            None => Ok(()),
        };
        self.write_local_launcher(&request, &mut start).await?;

        let remote_step = start.remote.as_ref().map(|_| match registration {
            Ok(()) => RemoteSpawnStep::Spawn,
            Err(_) => RemoteSpawnStep::Register,
        });
        let is_rejoin = rejoin.is_some();
        let carried = rejoin.as_mut().and_then(|rejoin| rejoin.carried.take());
        let (started, refusal) = match (rejoin, registration) {
            (Some(rejoin), _) => (Ok(rejoin.pty), None),
            (None, Err(error)) => {
                let previous_scrollback = String::new();
                (
                    Err(SpawnFailure {
                        error,
                        previous_scrollback,
                    }),
                    None,
                )
            }
            (None, Ok(())) => self.start_in_host(&request, &start).await,
        };
        if started.is_err() {
            start.release_remote();
        }
        if self.sessions.is_spawn_cancelled(&start.id) {
            start.release_remote();
            return Err(self.abandon(&start.id, started.ok()));
        }
        if let Ok(pty) = &started
            && self.sessions.is_shutting_down()
        {
            start.release_remote();
            if !is_rejoin {
                safe_kill_pty(&**pty);
            }
            return Err(SpawnError::ShuttingDown);
        }
        self.remove_siblings(&start, refusal.as_ref());

        let attempt = SpawnAttempt {
            id: &start.id,
            request: &request,
            shell: &start.shell,
            shell_exe: &start.shell_exe,
            effective_cwd: &start.cwd.effective_cwd,
            remote_step,
        };
        match started {
            Err(failure) => Ok(handle_spawn_failure(
                &failure,
                &attempt,
                SpawnFailureContext {
                    rows: &*self.rows,
                    host: &*self.host,
                    sessions: &*self.sessions,
                    reports: &self.reports,
                    files: &*self.main.files,
                    timers: &self.main.timers,
                },
            )),
            Ok(pty) => Ok(self.run(&attempt, &start, pty, is_rejoin, carried)),
        }
    }

    /// What this start would ask the host for. It starts nothing and changes nothing.
    ///
    /// # Errors
    /// The same as [`Self::perform_spawn`] before its terminal opens.
    pub async fn params_ahead(&self, request: &SpawnRequest) -> Result<SpawnParams, SpawnError> {
        let start = self.prepare(request, None).await?;
        Ok(self.spawn_params(request, &start))
    }

    /// Everything up to the first thing a start changes on the disk or on a host.
    async fn prepare(
        &self,
        request: &SpawnRequest,
        rejoin: Option<&RejoinSpawn>,
    ) -> Result<Start, SpawnError> {
        let is_rejoin = rejoin.is_some();
        let SpawnRequest { input, agent } = request;
        let agent = agent.as_deref();
        let own_env = own_environment(input);
        let remote = self.plan_remote(input, own_env.as_ref(), agent);
        let refused = |refusal: AgentStartRefusedError| AgentStartRefusedError {
            agent_name: agent_name_of(request),
            ..refusal
        };
        if remote.is_none() && agent.is_some() {
            assert_agent_cwd_exists(&*self.main.files, &input.cwd).map_err(refused)?;
        }
        let shell = match (&remote, &input.shell) {
            (Some(remote), _) => remote.plan.shell_name.clone(),
            (None, Some(shell)) => shell.clone(),
            (None, None) => self.sessions.shell().await.map_err(SpawnError::NoShell)?,
        };
        let command = Some(input.command.as_str()).filter(|command| !command.is_empty());
        let typed_launch = command.filter(|_| !is_rejoin).map(|command| match &remote {
            Some(remote) => remote
                .plan
                .typed_launch(command, remote.session_directory.as_deref()),
            None => self.typed_launch(request, &shell, status_path(input), events_path(input)),
        });
        if let Some(command) = command.filter(|_| agent.is_some()) {
            let platform = match remote {
                Some(_) => REMOTE_HOST_PLATFORM,
                None => self.platform(),
            };
            let shims = NpmShims::new(&*self.main.files, self.platform());
            let give_up_detail = |shim_path: &str| {
                let environment = batch_shim_environment_of(own_env.as_ref());
                shims.batch_shim_give_up_detail_of(shim_path, &environment)
            };
            let refusal = launch_refusal(
                command,
                &shell,
                platform,
                typed_launch.as_ref(),
                give_up_detail,
            );
            if let Some(refusal) = refusal {
                return Err(refused(refusal).into());
            }
        }

        let siblings = match input.task_id.as_str() {
            "" => Vec::new(),
            task_id => self.rows.list_by_task_id(task_id),
        };
        let new_id = || uuid::Uuid::new_v4().to_string();
        let id = input.id.clone().unwrap_or_else(new_id);
        self.check_not_ended(&id)?;
        // A terminal that was taken back runs already.
        if let Some(gate) = self.gate.as_ref().filter(|_| !is_rejoin) {
            // Nothing changes the command after this. What is typed is the command, a launcher made of it, or on Windows the
            // program that its `.cmd` would start.
            let why = gate.refusal(AskedStart {
                session_id: &id,
                shell: &shell,
                command,
                has_agent: agent.is_some(),
                is_remote: remote.is_some(),
                is_running: &|id| self.rows.get(id).is_some_and(|row| row.pty().is_some()),
            });
            if let Some(why) = why {
                tracing::warn!("[preview] a start was refused: {why}");
                return Err(refused(StartRefusal::ByGate { why }.into()).into());
            }
        }
        self.drain(&siblings);

        let is_wsl_shell = remote.is_none() && parse_wsl_shell_spec(&shell).is_some();
        let runs_local_node = agent.is_some_and(AgentParser::hooks_run_node)
            && remote.is_none()
            && !is_wsl_shell
            && cli_target(input).is_none();
        let node_on_path = match runs_local_node {
            // The answer can put a folder on the PATH the session is given.
            true => self.hook_node.wait(HOOK_NODE_WAIT).await,
            false => HookNodeState::Unknown,
        };
        let env = match &remote {
            Some(remote) => remote.plan.env.clone(),
            None => local_environment(&LocalEnvironment {
                inherited: &(self.hook_node.read_environment())(),
                own: own_env.as_ref(),
                shim: typed_launch
                    .as_ref()
                    .and_then(|launch| launch.environment.as_ref()),
                shim_unset: typed_launch
                    .as_ref()
                    .and_then(|launch| launch.unset.as_deref()),
                events_path: events_path(input),
                process_tag: input.process_tag.as_deref().unwrap_or(&input.task_id),
                is_wsl_shell,
                is_cli_in_distro: cli_target(input).is_some(),
                platform: self.platform(),
            }),
        };
        let cwd = match &remote {
            Some(remote) => SpawnCwdResolution {
                effective_cwd: remote.plan.cwd.clone(),
                cwd_fixup_command: None,
            },
            None => resolve_spawn_cwd(
                &input.cwd,
                &shell.to_lowercase(),
                self.platform(),
                &self.home,
                &*self.main.files,
                &*self.reports.usage,
            ),
        };
        let source = carryover_source(&siblings, &id);
        let grid = self.grid_of(input, &id, source);
        let source_project = source.map(|source| source.project_id());
        let shell_exe = match &remote {
            Some(remote) => remote.plan.file.to_owned(),
            None => resolve_shell_args(&shell).exe,
        };
        let hold = (remote.is_some() && !is_shell_pane(input)).then(|| {
            Rc::new(RemoteHold {
                remote: self.remote.clone(),
                session_id: id.clone(),
                is_released: Cell::new(false),
            })
        });
        let sent_text = match rejoin {
            Some(rejoin) => rejoin.opening_text.as_deref().unwrap_or_default(),
            None => &input.command,
        };
        Ok(Start {
            quoted_session_ids: quoted_id_tokens(sent_text, agent_session_id(input)),
            project_id: source_project
                .filter(|project_id| !project_id.is_empty())
                .unwrap_or_else(|| input.project_id.clone()),
            id,
            shell,
            shell_exe,
            typed_launch,
            env,
            remote,
            siblings,
            cwd,
            grid,
            is_wsl_shell,
            node_on_path,
            hold,
        })
    }

    fn plan_remote(
        &self,
        input: &SpawnSessionInput,
        own_env: Option<&Environment>,
        agent: Option<&dyn AgentParser>,
    ) -> Option<Remote> {
        let remote = input.remote.as_ref()?;
        let platform = self.platform();
        let mut plan = plan_remote_spawn(
            &input.task_id,
            input.process_tag.as_deref(),
            own_env,
            agent,
            remote,
        );
        let place = match cli_target(input).and_then(place_from_stored) {
            Some(CliPlace::Ssh(place)) => Some(place),
            _ => None,
        };
        let mut session_directory = None;
        if let Some(place) = &place {
            session_directory = status_path(input)
                .and_then(|path| root_path_to_host(&platform.dirname(path), place, platform));
            if let Some(path) = events_path(input) {
                let folder = local_path_to_host(&platform.dirname(path), &place.roots, platform);
                let hooks = wsl_hook_paths(&folder, platform)
                    .directory
                    .replace('\\', "/");
                plan.env.insert(WSL_HOOK_DIRECTORY_ENV.to_owned(), hooks);
            }
        }
        Some(Remote {
            plan,
            place,
            session_directory,
        })
    }

    /// `buildTypedLaunch(typedLaunchInput(input, command, shell))`, with the paths its launcher goes beside.
    fn typed_launch(
        &self,
        request: &SpawnRequest,
        shell: &str,
        status_output_path: Option<&str>,
        events_output_path: Option<&str>,
    ) -> TypedLaunch {
        let own_env = own_environment(&request.input);
        let source = TypedLaunchSource {
            agent: request.agent.as_deref(),
            env: own_env.as_ref(),
            status_output_path,
            events_output_path,
        };
        let shims = NpmShims::new(&*self.main.files, self.platform());
        source.typed_launch(&request.input.command, shell, self.platform(), &shims)
    }

    /// Lets go of everything the task's earlier sessions still use. Their rows stay until the new terminal is
    /// there.
    fn drain(&self, siblings: &[Rc<dyn SessionRow>]) {
        for sibling in siblings {
            if let Some(pty) = sibling.pty() {
                pty.seal_user_input();
                sibling.clear_pty();
                safe_kill_pty(&*pty);
            }
            let id = sibling.id();
            self.parts.detach_files(&id);
            self.parts.remove_ids(&id);
            self.parts.forget_first_output(&id);
            dispose_adapter_attachment(&**sibling);
        }
    }

    fn grid_of(
        &self,
        input: &SpawnSessionInput,
        id: &str,
        source: Option<&Rc<dyn SessionRow>>,
    ) -> Grid {
        let pending = self.sessions.take_pending_resize(id);
        let inherited = source
            .filter(|source| source.id() != id)
            .and_then(|source| self.sessions.inherited_grid(source));
        let restored = input.restored_grid.as_ref().and_then(|grid| {
            self.sessions
                .restored_grid(grid.cols.get(), grid.rows.get())
        });
        let requested = (usable(input.cols, MIN_COLS), usable(input.rows, MIN_ROWS));
        spawn_grid(pending, requested, inherited, restored)
    }

    fn check_not_ended(&self, id: &str) -> Result<(), SpawnError> {
        match self.sessions.is_spawn_cancelled(id) {
            true => Err(self.abandon(id, None)),
            false => Ok(()),
        }
    }

    /// `abandonCancelledSpawn(id, startedPty, context)`
    fn abandon(&self, id: &str, started: Option<Rc<dyn PtyHandle>>) -> SpawnError {
        if let Some(pty) = started {
            let (exit, exited) = oneshot::channel();
            let listener = Box::new(move |_| {
                // Nobody waits for it any more when this fails.
                let _ = exit.send(());
            });
            // The subscription stays on until the terminal ends.
            drop(self.host.on_pty_exit(pty.pty_id(), listener));
            let exited = Box::pin(async move {
                if exited.await.is_err() {
                    std::future::pending::<()>().await;
                }
            });
            self.sessions.on_spawn_abandoned(id, exited);
            safe_kill_pty(&*pty);
            if self.rows.get(id).is_none() {
                self.host.remove_session(id);
            }
        }
        // A session that was still queued has a row nobody else ends.
        if let Some(row) = self
            .rows
            .get(id)
            .filter(|row| row.status() == SessionStatus::Queued)
        {
            row.set_status(SessionStatus::Exited);
            row.set_exit_code(-1);
            self.sessions.exited(id, -1, true);
        }
        SpawnError::Ended
    }

    /// Puts the session's files on its host. The inner error becomes the row's.
    async fn register_on_host(
        &self,
        request: &SpawnRequest,
        start: &Start,
        is_rejoin: bool,
    ) -> Result<Result<(), StartError>, SpawnError> {
        let input = &request.input;
        let Some(host) = &start.remote else {
            return Ok(Ok(()));
        };
        let (Some(place), Some(remote), Some(status), Some(directory), Some(cli_target)) = (
            &host.place,
            &self.remote,
            status_path(input),
            &host.session_directory,
            cli_target(input),
        ) else {
            return Err(SpawnError::NoHostConnection);
        };
        let agent = request.agent.as_deref();
        let local_session_directory = self.platform().dirname(status);
        let launcher = match is_rejoin {
            true => Some(RemoteLauncher {
                file_path: launcher_file_path(&start.shell, directory, REMOTE_HOST_PLATFORM),
                contents: None,
            }),
            false => {
                let launcher = start
                    .typed_launch
                    .as_ref()
                    .and_then(|launch| launch.launcher.as_ref());
                launcher.map(|launcher| RemoteLauncher {
                    file_path: launcher.file_path.clone(),
                    contents: Some(launcher.contents.clone()),
                })
            }
        };
        let line_bytes = start
            .typed_launch
            .as_ref()
            .map(|launch| launch.typed_line_bytes);
        let registered = if line_bytes.is_some_and(|bytes| bytes > TYPED_LINE_BYTE_BUDGET) {
            const TOO_LONG: &str =
                "The SSH agent launcher invocation is too long for the host terminal.";
            Err(RemoteError::new(TOO_LONG).into())
        } else {
            let resumed =
                agent_session_id(input).filter(|_| !is_rejoin && input.resuming == Some(true));
            let resume_seed = agent.zip(resumed).and_then(|(agent, agent_session_id)| {
                agent.remote_resume_seed(agent_session_id, cli_target, &local_session_directory)
            });
            let registration = RemoteRegistration {
                host_id: host.plan.host_id.clone(),
                session_id: start.id.clone(),
                place: place.clone(),
                status_output_path: status.to_owned(),
                extra_files: agent
                    .map(AgentParser::remote_session_files)
                    .unwrap_or_default(),
                launcher,
                transcripts: TranscriptRequest {
                    agent_name: agent.and_then(|_| agent_name_of(request)),
                    cwd: input.cwd.clone(),
                    cli_target: cli_target.clone(),
                },
                agent_session_id: agent_session_id(input).map(str::to_owned),
                reattach: is_rejoin,
                resume_seed,
                local_session_directory,
            };
            remote.register(registration).await
        };
        if registered.is_err() {
            start.release_remote();
        } else if self.sessions.is_spawn_cancelled(&start.id) {
            start.release_remote();
            return Err(self.abandon(&start.id, None));
        }
        match registered {
            Err(error) if is_rejoin => Err(SpawnError::TakeBack(Box::new(error))),
            registered => Ok(registered),
        }
    }

    /// Writes the file a command that is too long to type is run from. Without it the command is typed.
    async fn write_local_launcher(
        &self,
        request: &SpawnRequest,
        start: &mut Start,
    ) -> Result<(), SpawnError> {
        if start.remote.is_some() {
            return Ok(());
        }
        let Some(launcher) = start
            .typed_launch
            .as_ref()
            .and_then(|launch| launch.launcher.clone())
        else {
            return Ok(());
        };
        if !self.write_launcher(launcher, &start.id).await {
            start.typed_launch = Some(self.typed_launch(request, &start.shell, None, None));
        }
        self.check_not_ended(&start.id)
    }

    /// `writeLauncher(launcher, sessionId)`
    async fn write_launcher(&self, launcher: Launcher, session_id: &str) -> bool {
        let Launcher {
            file_path,
            contents,
        } = launcher;
        let folder = self.platform().dirname(&file_path);
        let write = move |files: &dyn SessionFiles| {
            files.create_directories(&folder)?;
            // It holds the prompt.
            files.write_for_owner(&file_path, contents.as_bytes())
        };
        let Err(error) = self.main.with_files(write).await else {
            return true;
        };
        self.reporter
            .report(&io_failure(&error), at_stage("launcher_write"));
        let code = system_code(&error).unwrap_or("unknown");
        let session = short(session_id);
        tracing::warn!(
            "[SPAWN] Launcher file write failed ({code}) for session={session}, typing the command"
        );
        false
    }

    /// Asks the host for the terminal, and once more when the task's earlier one was in the way and is gone.
    async fn start_in_host(
        &self,
        request: &SpawnRequest,
        start: &Start,
    ) -> (Result<Rc<dyn PtyHandle>, SpawnFailure>, Option<LiveRefusal>) {
        let input = &request.input;
        let params = self.spawn_params(request, start);
        let mut started = self.host.spawn(params.clone()).await;
        let Some(remote) = &start.remote else {
            return (started, None);
        };
        let is_refused = |started: &Result<_, SpawnFailure>| {
            started
                .as_ref()
                .is_err_and(|failure| failure.error.is_live_refusal())
        };
        if !is_refused(&started) || input.task_id.is_empty() {
            return (started, None);
        }
        let settled = self.refusals.settle(LiveRefusalInput {
            host_id: remote.plan.host_id.clone(),
            task_id: input.task_id.clone(),
            project_id: input.project_id.clone(),
            session_id: start.id.clone(),
        });
        let mut refusal = Some(settled.await);
        if let Some(settled) = refusal.take_if(|settled| settled.outcome.is_cleared()) {
            if self.sessions.is_spawn_cancelled(&start.id) || self.sessions.is_shutting_down() {
                let outcome = LiveRefusalOutcome::RetrySkipped;
                refusal = Some(LiveRefusal { outcome, ..settled });
            } else {
                started = self.host.spawn(params).await;
                if started.is_ok() {
                    let (outcome, session) = (settled.outcome.as_str(), short(&start.id));
                    tracing::info!(
                        "[PTY] start on host succeeded after the task's earlier terminal cleared ({outcome}) \
                         session={session}"
                    );
                } else if is_refused(&started) {
                    refusal = Some(LiveRefusal {
                        outcome: LiveRefusalOutcome::RetryRefused,
                        ran_for_ms: settled.ran_for_ms,
                        old_kill: settled.old_kill,
                        // What the host was last seen with is out of date.
                        live_session_ids: None,
                    });
                }
            }
        }
        if let Err(failure) = &mut started {
            failure.error.live_refusal.clone_from(&refusal);
        }
        (started, refusal)
    }

    fn spawn_params(&self, request: &SpawnRequest, start: &Start) -> SpawnParams {
        let input = &request.input;
        let invocation = match &start.remote {
            Some(Remote { plan, .. }) => ShellInvocation {
                exe: plan.file.to_owned(),
                args: plan.args.clone(),
            },
            None if request.agent.is_some() && start.typed_launch.is_some() => {
                resolve_agent_shell_args(&start.shell)
            }
            None => resolve_shell_args(&start.shell),
        };
        let source = carryover_source(&start.siblings, &start.id);
        SpawnParams {
            session_id: start.id.clone(),
            project_id: start.project_id.clone(),
            agent_name: request.agent.as_ref().and_then(|_| agent_name_of(request)),
            transient: input.transient == Some(true),
            file: invocation.exe,
            args: invocation.args,
            cwd: start.cwd.effective_cwd.clone(),
            env: start.env.clone(),
            grid: start.grid,
            carryover_from_session_id: source.map(|source| source.id()),
            agent_session_id_known: agent_session_id(input).is_some(),
            exit_sequence: exit_sequence_of(input),
            task_id: input.task_id.clone(),
            host_id: start
                .remote
                .as_ref()
                .map(|remote| remote.plan.host_id.clone()),
            quoted_session_ids: start.quoted_session_ids.clone(),
        }
    }

    /// Takes the task's earlier rows away, now that the start has an outcome.
    fn remove_siblings(&self, start: &Start, refusal: Option<&LiveRefusal>) {
        let held = refusal.zip(start.remote.as_ref()).map(|(refusal, remote)| {
            let held = self.host.live_remote_sessions(&remote.plan.host_id);
            (held, refusal.live_session_ids.as_deref())
        });
        for sibling in &start.siblings {
            let id = sibling.id();
            self.rows.delete(&id);
            self.parts.remove_telemetry(&id);
            self.parts.remove_files(&id);
            if id == start.id {
                continue;
            }
            let removal = held
                .as_ref()
                .map_or(SiblingHostRemoval::Now, |(held, live)| {
                    self.refusals.sibling_host_removal(&id, held, *live)
                });
            match removal {
                SiblingHostRemoval::Now => self.host.remove_session(&id),
                SiblingHostRemoval::AtExit => sibling.remove_from_host_at_exit(),
                SiblingHostRemoval::Keep => {}
            }
            self.sessions.forget_session_grid(&id);
            self.sessions.forget_transcript_anchors(&id);
        }
    }

    /// Registers the session of a terminal that runs, and types its first line.
    fn run(
        self: &Rc<Self>,
        attempt: &SpawnAttempt<'_>,
        start: &Start,
        pty: Rc<dyn PtyHandle>,
        is_rejoin: bool,
        carried: Option<Box<CarriedSession>>,
    ) -> Rc<dyn SessionRow> {
        let SpawnRequest { input, agent } = attempt.request;
        let id = start.id.as_str();
        let running = Box::new(self.running_session(attempt.request, start, pty.clone()));
        let agent_name = running.agent_name.clone();
        let (started_at, files, telemetry) = match carried.map(|carried| *carried) {
            Some(carried) => (
                carried.started_at,
                Some(carried.files),
                Some(carried.telemetry),
            ),
            None => (iso_text(self.main.timers.now_ms()), None, None),
        };
        let rejoined = is_rejoin.then(|| Rejoined {
            files: files.as_ref(),
            started_at_ms: files
                .as_ref()
                .map(|_| parse_date(&started_at, &TimeZone::UTC)),
        });
        let state = NewSessionState::Running(running);
        let row = self.rows.add(new_session(
            attempt,
            start.project_id.clone(),
            started_at.clone(),
            state,
        ));
        // One that came while the host started the terminal was for the size it was asked with.
        self.sessions.discard_pending_resize(id);
        self.sessions.set_buffer_cols(id, start.grid.cols);
        self.parts.register_files(id, status_path(input));
        if let Some(telemetry) = telemetry {
            self.parts
                .take_over_telemetry(id, agent.as_deref(), telemetry);
        } else if !is_shell_pane(input) {
            let has_work = input.resuming != Some(true) && input.transient != Some(true);
            let is_turn_active = has_work && input.seed_idle != Some(true);
            self.parts
                .init_telemetry(id, agent.as_deref(), is_turn_active);
        }
        self.sessions.load_earlier_runs(id);
        self.attach_readers(attempt.request, start, &row, &agent_name, rejoined);
        self.attach_agent(attempt.request, &row, is_rejoin);

        let (flow, ended, hold) = (Rc::clone(self), row.clone(), start.hold.clone());
        let listener = Box::new(move |exit| flow.on_exit(&ended, exit, hold.as_deref()));
        row.set_pty_disposables(vec![self.host.on_pty_exit(pty.pty_id(), listener)]);
        self.sessions.session_changed(&row);
        self.sessions.pty_sized_at_spawn(id, start.grid);
        if !is_rejoin {
            self.type_first_line(start, &row, pty);
        }
        row
    }

    fn running_session(
        &self,
        request: &SpawnRequest,
        start: &Start,
        pty: Rc<dyn PtyHandle>,
    ) -> RunningSession {
        let SpawnRequest { input, agent } = request;
        let agent = agent.as_deref();
        let id = start.id.as_str();
        // A queued session has its row already, and whoever named its terminal wrote it there.
        let promoted = start.siblings.iter().find(|sibling| sibling.id() == id);
        let launch = start.typed_launch.as_ref();
        let launcher = launch.and_then(|launch| launch.launcher.as_ref());
        let is_local = start.remote.is_none();
        let account_id = input.account_id.clone().flatten();
        let agent_session_id = agent_session_id(input).map(str::to_owned);
        RunningSession {
            pty,
            command_terminal_label: promoted.and_then(|row| row.command_terminal_label()),
            command_terminal_named_by_user: promoted
                .and_then(|row| row.command_terminal_named_by_user()),
            has_user_input: input.has_user_input == Some(true),
            design_agent_last_turn_ms: input.design_agent_last_turn_ms.flatten(),
            console_close_is_graceful: match &start.remote {
                Some(remote) => remote.plan.console_close_is_graceful,
                None => {
                    !start.is_wsl_shell
                        && agent
                            .is_some_and(|agent| agent.console_close_is_graceful(self.platform()))
                }
            },
            idle_pause_loses_conversation: agent.is_some_and(AgentParser::pause_loses_conversation),
            host_id: start
                .remote
                .as_ref()
                .map(|remote| remote.plan.host_id.clone()),
            reports_background_commands: agent
                .is_some_and(AgentParser::reports_background_commands),
            reports_agent_start: agent.is_some_and(AgentParser::reports_agent_start),
            hooks_run_node: agent.is_some_and(AgentParser::hooks_run_node),
            hook_trust: agent.and_then(|agent| agent.take_spawn_hook_trust(id)),
            folder_trust: agent.and_then(|agent| agent.take_spawn_folder_trust(id)),
            plugin_major: agent.and_then(|agent| agent.take_spawn_plugin_major(id)),
            renderer_from: input.renderer_from.flatten(),
            node_on_path_at_spawn: start.node_on_path,
            agent_name: input
                .agent_name
                .clone()
                .unwrap_or_else(|| "agent".to_owned()),
            home_account_id: account_id.clone(),
            account_id,
            account_kind: input.account_kind.clone().flatten(),
            cli_target: input.cli_target.clone().flatten(),
            last_pty_grid: start.grid,
            typed_line_bytes: launch.map(|launch| launch.typed_line_bytes),
            typed_line: launch
                .filter(|launch| is_local && launch.launcher.is_none())
                .map(|launch| launch.typed_line.clone()),
            typed_line_echo: launch.map(|launch| launch.typed_line.clone()),
            launcher_used: launcher.is_some(),
            typed_route: launch.map(|launch| launch.route),
            launcher_path: launcher
                .filter(|_| is_local)
                .map(|launcher| launcher.file_path.clone()),
            start_path: input.start_path,
            opening_prompt: input.opening_prompt,
            session_id_creation: input.session_id_creation,
            minted_agent_session_id: input.minted_agent_session_id == Some(true)
                && agent_session_id.is_some(),
            agent_session_id,
            quoted_session_ids: start.quoted_session_ids.clone(),
            agent_cli_version: input.agent_cli_version.clone().flatten(),
            agent_cli_path: input.agent_cli_path.clone().flatten(),
            adapter_env: input.env.clone(),
            events_output_path: events_path(input).map(str::to_owned),
            resume_evidence: input.resume_evidence.clone().flatten(),
        }
    }

    /// Starts to read what the agent writes, and to look for its own session id.
    fn attach_readers(
        &self,
        request: &SpawnRequest,
        start: &Start,
        row: &Rc<dyn SessionRow>,
        agent_name: &str,
        rejoined: Option<Rejoined<'_>>,
    ) {
        let SpawnRequest { input, agent } = request;
        let agent = agent.as_deref();
        let id = start.id.as_str();
        let (status, events) = (status_path(input), events_path(input));
        let platform = self.platform();
        let carried = rejoined.and_then(|rejoined| rejoined.files);
        if let Some(status) = status {
            self.parts.trace_into(id, &platform.dirname(status));
        }
        if status.is_some() || events.is_some() {
            let hook_folder = events.filter(|_| cli_target(input).is_some());
            let hook_folder = hook_folder.map(|path| platform.dirname(path));
            self.parts.attach_status(StatusFileAttach {
                session_id: id,
                status_output_path: status,
                events_output_path: events,
                events_from: match (carried, rejoined) {
                    (Some(files), _) => ReadFrom::At(files.events_read),
                    (None, Some(_)) => ReadFrom::End,
                    (None, None) => ReadFrom::Beginning,
                },
                last_status: carried.and_then(|files| files.last_status.clone()),
                hook: agent.and_then(AgentParser::status_file),
                wsl_hook_session_directory: hook_folder.as_deref(),
            });
        }
        self.reports
            .launches
            .note_session_id_capture_window_opened(row);
        if start.remote.is_some() {
            // The agent's own files are on the host.
            return;
        }
        let cwd = start.cwd.effective_cwd.as_str();
        if !is_shell_pane(input) {
            self.parts.init_ids(SessionIdStart {
                session_id: id,
                agent_parser: agent,
                cwd,
                agent_name,
                has_known_agent_session_id: agent_session_id(input).is_some(),
                cli_target: cli_target(input).cloned(),
                started_at_ms: rejoined.and_then(|rejoined| rejoined.started_at_ms),
            });
        }
        if carried.is_some_and(|files| files.has_received_status) {
            return;
        }
        let hook = agent.and_then(AgentParser::session_history);
        if let Some((agent_session_id, hook)) = agent_session_id(input).zip(hook) {
            self.parts.attach_history(SessionHistoryAttach {
                session_id: id.to_owned(),
                agent_session_id: agent_session_id.to_owned(),
                cwd: cwd.to_owned(),
                hook,
                agent_name: Some(agent_name.to_owned()),
                cli_target: cli_target(input).cloned(),
                reports_background_commands: agent
                    .is_some_and(AgentParser::reports_background_commands),
                start: match carried.and_then(|files| files.history_read) {
                    Some(position) => ReadFrom::At(position),
                    None if input.resuming == Some(true) => ReadFrom::End,
                    None => ReadFrom::Beginning,
                },
                wait_for_file: None,
            });
        }
    }

    fn attach_agent(&self, request: &SpawnRequest, row: &Rc<dyn SessionRow>, is_rejoin: bool) {
        let id = row.id();
        let (rows, parts, session_id) = (self.rows.clone(), self.parts.clone(), id.clone());
        let apply_usage = move |usage| {
            if rows.get(&session_id).is_some() {
                parts.set_usage(&session_id, usage);
            }
        };
        attach_adapter(
            &**row,
            SessionContext {
                session_id: id.clone(),
                apply_usage: Rc::new(apply_usage),
                taking_back: is_rejoin,
            },
        );
        let agent = request.agent.as_deref();
        let configured =
            agent.and_then(|agent| agent.configured_model_from_command(&request.input.command));
        if let Some(SessionUsageModel {
            id: model,
            display_name,
            ..
        }) = configured
        {
            let model = SessionUsageModel {
                id: model,
                display_name,
                effort: None,
                reported_by_agent: None,
            };
            let usage = SessionUsagePatch {
                model: Some(model),
                ..SessionUsagePatch::default()
            };
            self.parts.set_usage(&id, usage);
        }
    }

    /// The end of a session's terminal, whoever ended it.
    fn on_exit(&self, row: &Rc<dyn SessionRow>, exit: PtyExit, hold: Option<&RemoteHold>) {
        let id = row.id();
        let id = id.as_str();
        let is_suspended = row.status() == SessionStatus::Suspended;
        let intentional = is_suspended || row.is_intentional_exit();
        self.sessions.on_launch_ended(row, exit, intentional);
        // Read again, since what was just called can have changed it.
        if row.status() != SessionStatus::Suspended {
            row.set_status(SessionStatus::Exited);
            self.parts.emit_session_end(id);
        }
        let exit_code = row.override_exit_code().unwrap_or(exit.exit_code);
        row.set_exited_at(self.main.timers.now_ms());
        row.set_exit_code(exit_code);
        row.clear_pty();
        self.parts.clear_id_diagnostic(id);
        self.parts.note_exited(id);
        dispose_adapter_attachment(&**row);
        self.parts.flush_events(id);
        if let Some(hold) = hold {
            hold.release();
        }
        if row.is_removed_from_host_at_exit() && self.rows.get(id).is_none() {
            self.host.remove_session(id);
        }
        self.holds.remove_adapter_hooks(&**row);
        self.parts.detach_files_at_exit(id);
        let branch = self.parts.take_pushed_branch(id);
        if let Some(branch) = branch.filter(|branch| !branch.is_empty()) {
            self.sessions.branch_pushed(id, &branch);
        }
        if self.parts.has_pending_pull_request_command(id) {
            self.parts.clear_pending_pull_request_command(id);
            let scrollback = self.host.raw_scrollback(id);
            let (sessions, session_id) = (self.sessions.clone(), id.to_owned());
            self.main.spawn(async move {
                let scrollback = scrollback.await.unwrap_or_default();
                sessions.pull_request_candidate(&session_id, &scrollback);
            });
        }
        self.parts.end_trace(id);
        self.sessions.exited(id, exit_code, intentional);
        self.sessions.notify_slot_freed();
        self.sessions.on_pty_exited(id);
    }

    /// Types the line that reaches the folder, if one is needed, and then the command.
    fn type_first_line(&self, start: &Start, row: &Rc<dyn SessionRow>, pty: Rc<dyn PtyHandle>) {
        let with_enter = |line: &String| format!("{line}\r");
        let folder = start.cwd.cwd_fixup_command.as_ref().map(with_enter);
        let command = start
            .typed_launch
            .as_ref()
            .map(|launch| with_enter(&launch.typed_line));
        if folder.is_none() && command.is_none() {
            return;
        }
        let (row, sessions) = (row.clone(), self.sessions.clone());
        let write = move |line: &str| {
            let owned = row.pty();
            if owned.is_some_and(|owned| owned.pty_id() == pty.pty_id()) {
                pty.write(line);
            } else {
                sessions.trace_skipped_write(&row.id(), line.encode_utf16().count());
            }
        };
        let timers = self.main.timers.clone();
        let type_lines = move || {
            if let Some(folder) = &folder {
                write(folder);
            }
            match command {
                Some(command) if folder.is_some() => {
                    timers.after(TYPE_COMMAND_AFTER_FOLDER, move || write(&command));
                }
                Some(command) => write(&command),
                None => {}
            }
        };
        if self.platform() == Platform::Windows || start.remote.is_some() {
            self.main.timers.after(TYPE_AFTER, type_lines);
            return;
        }
        // The original always waits the whole time.
        let (main, reads) = (self.main.clone(), self.sessions.shell_reads(&start.id));
        self.main.spawn(async move {
            tokio::select! {
                () = reads => {}
                () = main.sleep(TYPE_AFTER) => {}
            }
            type_lines();
        });
    }
}

#[cfg(test)]
mod tests;
