//! `RemoteCliProcess`, `RemoteRawPty` and what starts them: the programs and the terminals with no session that run
//! in the host. Any thread may start one.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::{mem, time::Duration};

use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ChildStdio, CliStopMode, ExitStatus, NodeError, Signal,
    SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMainCliSpawner;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest, OffMainExecutor,
};
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, OffMainPtySpawner, PtyArguments, PtyError, PtyEvent, PtyHandle,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_domain::pty::PTY_HOST_LOST_EXIT_CODE;
use tokio::sync::{mpsc, oneshot};

use super::SPAWN_REQUEST_TIMEOUT;
use super::transport::{HostTransport, RequestOptions, read_answer};
use crate::host_link::handover::LastNumbers;
use crate::lock;
use crate::protocol::{
    CliSpawnParams, CliStdio, CliStream, ExecAnswer, ExecRequest, ExecRequestOptions, HostCommand,
    HostEvent, HostExecFailure, HostRequest, RawArguments, RawSpawnAnswer, RawSpawnParams,
};
use crate::request_errors::HostRequestError;

/// How a program ends whose host is gone.
const LOST_SIGNAL: &str = "SIGKILL";

/// Why no terminal opened.
#[derive(Debug, Clone, thiserror::Error)]
pub enum RawSpawnError {
    /// `HostUnavailableError`: the host did not answer.
    #[error("{0}")]
    HostUnavailable(String),
    /// The program did not start.
    #[error(transparent)]
    Refused(RemoteError),
}

impl From<RawSpawnError> for PtyError {
    fn from(error: RawSpawnError) -> Self {
        match error {
            RawSpawnError::HostUnavailable(message) => Self::HostUnavailable(message),
            RawSpawnError::Refused(error) => Self::Failed(error.message),
        }
    }
}

type RawPtys = Arc<Mutex<BTreeMap<u64, RawPty>>>;

/// What runs in the host beside the sessions.
pub struct HostPrograms {
    transport: Arc<dyn HostTransport>,
    next_pty_id: AtomicU64,
    next_process_id: AtomicU64,
    runs: Mutex<Runs>,
    raw_ptys: RawPtys,
}

#[derive(Default)]
struct Runs {
    /// By number, which is the order they started in.
    by_id: BTreeMap<u64, Run>,
    /// How many hosts this has heard to be lost.
    losses_heard: u64,
}

/// A program, until its output has ended.
struct Run {
    /// How many hosts were lost when its start was sent, so which loss is its own. `None` while it is being sent.
    sent_after: Option<u64>,
    handle: Arc<RemoteCliProcess>,
    tell: mpsc::UnboundedSender<ChildEvent>,
}

/// A terminal, until it ends.
struct RawPty {
    handle: Arc<RemoteRawPty>,
    tell: mpsc::UnboundedSender<PtyEvent>,
}

impl HostPrograms {
    pub(super) fn new(transport: Arc<dyn HostTransport>) -> Self {
        Self {
            transport,
            next_pty_id: AtomicU64::new(1),
            next_process_id: AtomicU64::new(1),
            runs: Mutex::default(),
            raw_ptys: Arc::default(),
        }
    }

    /// The number of a new terminal, with a session or without. No number is used twice.
    pub(super) fn new_pty_id(&self) -> u64 {
        self.next_pty_id.fetch_add(1, Ordering::Relaxed)
    }

    /// The host has terminals and programs from another app, up to these numbers.
    pub(super) fn count_from(&self, last: LastNumbers) {
        self.next_pty_id
            .fetch_max(last.pty_id + 1, Ordering::Relaxed);
        self.next_process_id
            .fetch_max(last.process_id + 1, Ordering::Relaxed);
    }

    /// `spawnCli(command, args, options)`: gives the program before the host has started it.
    #[must_use]
    pub fn spawn_cli(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let process_id = self.next_process_id.fetch_add(1, Ordering::Relaxed);
        let handle = Arc::new(RemoteCliProcess {
            process_id,
            transport: Arc::clone(&self.transport),
            outlives_app: options.outlives_app,
            state: Mutex::default(),
        });
        let (tell, events) = mpsc::unbounded_channel();
        let run = Run {
            sent_after: None,
            handle: Arc::clone(&handle),
            tell,
        };
        lock(&self.runs).by_id.insert(process_id, run);
        let losses = self.transport.post_start(HostCommand::CliSpawn {
            params: cli_params(process_id, command, args, options),
        });
        self.sent(process_id, losses);
        Child { handle, events }
    }

    /// Notes which host has the start. That host may be lost by now, and another thread has told so.
    fn sent(&self, process_id: u64, losses: u64) {
        let lost = {
            let mut runs = lock(&self.runs);
            if let Some(run) = runs.by_id.get_mut(&process_id) {
                run.sent_after = Some(losses);
            }
            let is_lost = losses < runs.losses_heard;
            is_lost.then(|| runs.by_id.remove(&process_id)).flatten()
        };
        if let Some(run) = lost {
            run.host_lost();
        }
    }

    /// `spawnRaw(file, args, options)`
    #[must_use]
    pub fn spawn_raw(
        &self,
        file: &str,
        args: &PtyArguments,
        options: &OffMainPtyOptions,
    ) -> Later<Result<OffMainPty, RawSpawnError>> {
        let pty_id = self.new_pty_id();
        let params = RawSpawnParams {
            pty_id,
            file: file.to_owned(),
            args: match args {
                PtyArguments::List(args) => RawArguments::List(args.clone()),
                PtyArguments::Line(line) => RawArguments::Line(line.clone()),
            },
            cwd: options.cwd.clone(),
            env: options.env.clone(),
            cols: options.cols.into(),
            rows: options.rows.into(),
            name: options.name.clone(),
        };
        let (sender, answered) = oneshot::channel();
        let (transport, raw_ptys) = (Arc::clone(&self.transport), Arc::clone(&self.raw_ptys));
        self.transport.request(
            HostRequest::SpawnRaw(Box::new(params)),
            RequestOptions::within(SPAWN_REQUEST_TIMEOUT),
            Box::new(move |answer| {
                let answer = answer.and_then(read_answer::<RawSpawnAnswer>);
                // The host may still start it.
                if answer.is_err() {
                    transport.post(HostCommand::Kill { pty_id });
                }
                let opened = match answer {
                    Err(error) => Err(RawSpawnError::HostUnavailable(error.to_string())),
                    Ok(answer) => answer
                        .0
                        .map(|started| open_raw(&raw_ptys, transport, pty_id, started.pid))
                        .map_err(|refusal| RawSpawnError::Refused(refusal.error.0)),
                };
                // It cannot be sent once nobody waits any more.
                drop(sender.send(opened));
            }),
        );
        Box::pin(async move {
            answered.await.unwrap_or_else(|_| {
                let error = HostRequestError::exited().to_string();
                Err(RawSpawnError::HostUnavailable(error))
            })
        })
    }

    /// `exec(request, timeoutMs)`
    #[must_use]
    pub fn exec(
        &self,
        request: HostExecRequest,
        timeout: Duration,
    ) -> Later<Result<ExecOutput, ExecError>> {
        let request = HostRequest::Exec(Box::new(exec_request(request)));
        let answer = self
            .transport
            .ask::<ExecAnswer>(request, RequestOptions::within(timeout));
        Box::pin(async move {
            let printed = answer.await.map_err(exec_error)?.0;
            let printed =
                printed.map_err(|failure| ExecError::Failed(Box::new(exec_failure(*failure))))?;
            Ok(ExecOutput {
                stdout: printed.stdout,
                stderr: printed.stderr,
            })
        })
    }

    /// For `OffMain::set_cli_spawner`.
    #[must_use]
    pub fn cli_spawner(self: &Arc<Self>) -> OffMainCliSpawner {
        let programs = Arc::clone(self);
        Arc::new(move |command, args, options| programs.spawn_cli(command, args, options))
    }

    /// For `OffMain::set_executor`.
    #[must_use]
    pub fn executor(self: &Arc<Self>) -> OffMainExecutor {
        let programs = Arc::clone(self);
        Arc::new(move |request, timeout| programs.exec(request, timeout))
    }

    /// For `OffMain::set_pty_spawner`.
    #[must_use]
    pub fn pty_spawner(self: &Arc<Self>) -> OffMainPtySpawner {
        let programs = Arc::clone(self);
        Arc::new(move |file, args, options| {
            let opened = programs.spawn_raw(file, args, options);
            Box::pin(async move { opened.await.map_err(PtyError::from) })
        })
    }

    /// Hears what the host tells, and gives back what is about no program and no terminal of this one.
    pub(super) fn hear(&self, event: HostEvent) -> Option<HostEvent> {
        match event {
            HostEvent::CliSpawned { process_id, pid } => {
                self.tell_run(process_id, |state| {
                    state.pid = pid;
                    ChildEvent::Spawned
                });
            }
            HostEvent::CliData {
                process_id,
                stream,
                data,
            } => self.tell_run(process_id, |_| match stream {
                CliStream::Stdout => ChildEvent::Stdout(data),
                CliStream::Stderr => ChildEvent::Stderr(data),
            }),
            HostEvent::CliError { process_id, error } => {
                self.tell_run(process_id, |_| {
                    ChildEvent::Failed(NodeError {
                        message: error.0.message,
                        code: error.0.code,
                    })
                });
            }
            HostEvent::CliExit {
                process_id,
                code,
                signal,
            } => self.tell_run(process_id, |state| {
                state.exit = ExitStatus { code, signal };
                ChildEvent::Exit(state.exit.clone())
            }),
            HostEvent::CliClose {
                process_id,
                code,
                signal,
            } => {
                let run = lock(&self.runs).by_id.remove(&process_id);
                if let Some(run) = run {
                    run.close(ExitStatus { code, signal });
                }
            }
            HostEvent::RawData { pty_id, data } => {
                if let Some(pty) = lock(&self.raw_ptys).get(&pty_id) {
                    // It cannot be sent once nobody listens any more.
                    let _ = pty.tell.send(PtyEvent::Data(data));
                }
            }
            HostEvent::RawExit {
                pty_id,
                exit_code,
                signal,
            } => {
                let pty = lock(&self.raw_ptys).remove(&pty_id);
                if let Some(pty) = pty {
                    pty.exit(exit_code, signal);
                }
            }
            other => return Some(other),
        }
        None
    }

    /// The host is gone, and `losses` were until now. Ends what it had, also on this computer. A program whose start
    /// went to the next host already goes on.
    pub(super) fn host_lost(&self, losses: u64) {
        let raw_ptys = mem::take(&mut *lock(&self.raw_ptys));
        for pty in raw_ptys.into_values() {
            stop_lost_tree(&*self.transport, pty.handle.pid);
            pty.exit(PTY_HOST_LOST_EXIT_CODE.into(), None);
        }
        let lost: Vec<Run> = {
            let mut runs = lock(&self.runs);
            runs.losses_heard = losses;
            let had_it =
                |run: &mut Run| run.sent_after.is_some_and(|sent_after| sent_after < losses);
            let lost = runs.by_id.extract_if(.., |_, run| had_it(run));
            lost.map(|(_, run)| run).collect()
        };
        for run in lost {
            run.host_lost();
        }
    }

    fn tell_run(&self, process_id: u64, event: impl FnOnce(&mut RunState) -> ChildEvent) {
        if let Some(run) = lock(&self.runs).by_id.get(&process_id) {
            run.tell(event);
        }
    }
}

/// Ends the tree of a terminal or a program the host left behind. A host never gives 0, which is a group of
/// processes to a kill.
pub(super) fn stop_lost_tree(transport: &dyn HostTransport, pid: u32) {
    if pid > 0 {
        transport.stop_lost_pty_tree(pid);
    }
}

fn open_raw(
    raw_ptys: &RawPtys,
    transport: Arc<dyn HostTransport>,
    pty_id: u64,
    pid: u32,
) -> OffMainPty {
    let handle = Arc::new(RemoteRawPty {
        pty_id,
        pid,
        transport,
        has_exited: AtomicBool::new(false),
    });
    let (tell, events) = mpsc::unbounded_channel();
    let pty = RawPty {
        handle: Arc::clone(&handle),
        tell,
    };
    lock(raw_ptys).insert(pty_id, pty);
    OffMainPty { handle, events }
}

impl RawPty {
    fn exit(self, exit_code: i64, signal: Option<i64>) {
        self.handle.has_exited.store(true, Ordering::Relaxed);
        // It cannot be sent once nobody listens any more.
        let _ = self.tell.send(PtyEvent::Exit { exit_code, signal });
    }
}

/// `RemoteRawPty`: a terminal in the host that belongs to no session.
struct RemoteRawPty {
    pty_id: u64,
    pid: u32,
    transport: Arc<dyn HostTransport>,
    has_exited: AtomicBool,
}

impl RemoteRawPty {
    fn post(&self, command: HostCommand) {
        if !self.has_exited.load(Ordering::Relaxed) {
            self.transport.post(command);
        }
    }
}

impl PtyHandle for RemoteRawPty {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn write(&self, data: &str) {
        self.post(HostCommand::Write {
            pty_id: self.pty_id,
            data: data.to_owned(),
            quoted_session_ids: Vec::new(),
        });
    }

    fn resize(&self, cols: u16, rows: u16) {
        self.post(HostCommand::ResizePty {
            pty_id: self.pty_id,
            cols: cols.into(),
            rows: rows.into(),
        });
    }

    fn kill(&self) {
        self.post(HostCommand::Kill {
            pty_id: self.pty_id,
        });
    }
}

/// `RemoteCliProcess`: a program in the host, as Node's `ChildProcess` has one.
struct RemoteCliProcess {
    process_id: u64,
    transport: Arc<dyn HostTransport>,
    outlives_app: bool,
    state: Mutex<RunState>,
}

#[derive(Default)]
struct RunState {
    /// `None` until the host has started it.
    pid: Option<u32>,
    exit: ExitStatus,
    is_input_ended: bool,
    is_closed: bool,
}

impl RunState {
    const fn has_exited(&self) -> bool {
        self.exit.code.is_some() || self.exit.signal.is_some()
    }
}

impl Run {
    fn tell(&self, event: impl FnOnce(&mut RunState) -> ChildEvent) {
        let event = event(&mut lock(&self.handle.state));
        // It cannot be sent once nobody listens any more.
        let _ = self.tell.send(event);
    }

    /// `deliverClose(code, signal)`: nothing comes after it.
    fn close(self, status: ExitStatus) {
        self.tell(|state| {
            state.is_closed = true;
            ChildEvent::Close(status)
        });
    }

    /// `deliverHostLost()`
    fn host_lost(self) {
        let (pid, has_exited) = {
            let state = lock(&self.handle.state);
            (state.pid, state.has_exited())
        };
        if let Some(pid) = pid
            && !self.handle.outlives_app
            && !has_exited
        {
            stop_lost_tree(&*self.handle.transport, pid);
        }
        self.tell(|_| {
            ChildEvent::Failed(NodeError {
                message: "The pty host stopped while the agent was running".to_owned(),
                code: None,
            })
        });
        let killed = ExitStatus {
            code: None,
            signal: Some(LOST_SIGNAL.to_owned()),
        };
        if !has_exited {
            self.tell(|state| {
                state.exit = killed.clone();
                ChildEvent::Exit(killed.clone())
            });
        }
        self.close(killed);
    }
}

impl ChildHandle for RemoteCliProcess {
    fn pid(&self) -> Option<u32> {
        lock(&self.state).pid
    }

    fn exit_status(&self) -> ExitStatus {
        lock(&self.state).exit.clone()
    }

    /// The host takes text, and that is all anybody writes.
    fn write_stdin(&self, chunk: &[u8]) {
        if !lock(&self.state).is_input_ended {
            self.transport.post(HostCommand::CliWrite {
                process_id: self.process_id,
                data: String::from_utf8_lossy(chunk).into_owned(),
            });
        }
    }

    fn end_stdin(&self) {
        let was_ended = mem::replace(&mut lock(&self.state).is_input_ended, true);
        if !was_ended {
            self.transport.post(HostCommand::CliEndInput {
                process_id: self.process_id,
                data: None,
            });
        }
    }

    /// Ends the whole tree, whatever the signal.
    fn kill(&self, _signal: Signal) -> bool {
        self.stop_tree(CliStopMode::Tree);
        true
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, mode: CliStopMode) {
        let is_over = {
            let state = lock(&self.state);
            state.is_closed || (state.has_exited() && mode != CliStopMode::TreeNow)
        };
        if !is_over {
            self.transport
                .post(HostCommand::cli_stop(self.process_id, mode));
        }
    }
}

fn cli_params(
    process_id: u64,
    command: &str,
    args: &[String],
    options: &SpawnOptions,
) -> CliSpawnParams {
    CliSpawnParams {
        process_id,
        command: command.to_owned(),
        args: args.to_vec(),
        // The host has a folder of its own, so the app names its one.
        cwd: options.cwd.clone().unwrap_or_else(own_folder),
        shell: options.shell,
        env: options.env.clone(),
        detached: options.detached,
        stdio: (options.stdio == ChildStdio::Ignore).then_some(CliStdio::Ignore),
        windows_hide: (!options.windows_hide).then_some(false),
        outlives_app: options.outlives_app.then_some(true),
        stdin_file: options.stdin_file.clone(),
        user_command: options.user_command.then_some(true),
        windows_verbatim_arguments: options.windows_verbatim_arguments.then_some(true),
        caller: options.caller.clone(),
    }
}

/// Empty when it cannot be read, which starts the program in the folder of the host.
fn own_folder() -> String {
    std::env::current_dir()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn exec_request(request: HostExecRequest) -> ExecRequest {
    let HostExecRequest {
        command,
        options,
        caller,
    } = request;
    let options = ExecRequestOptions {
        cwd: options.cwd,
        env: options.env,
        timeout: options
            .timeout
            .map(|timeout| u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX)),
        max_buffer: options.max_buffer.map(|bytes| bytes as u64),
        windows_hide: options.windows_hide.then_some(true),
        kill_signal: None,
    };
    match command {
        ExecCommand::Line(command) => ExecRequest::Exec {
            command,
            options,
            caller,
        },
        ExecCommand::File { file, args } => ExecRequest::ExecFile {
            file,
            args,
            options,
            caller,
        },
    }
}

fn exec_error(error: HostRequestError) -> ExecError {
    match error {
        HostRequestError::Timeout { method, .. } => ExecError::HostTimeout { method },
        HostRequestError::Exited(message) => ExecError::HostExited(message),
        HostRequestError::Refused(error) => ExecError::Other(error.message),
    }
}

fn exec_failure(failure: HostExecFailure) -> ExecFailure {
    ExecFailure {
        message: failure.error.0.message,
        code: failure.error.0.code,
        exit_code: failure.exit_code,
        killed: failure.killed,
        signal: failure.signal,
        stdout: failure.stdout,
        stderr: failure.stderr,
        cmd: failure.cmd,
    }
}
