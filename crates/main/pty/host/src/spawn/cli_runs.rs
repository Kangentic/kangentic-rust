//! `host-cli-processes.ts`: the programs the host runs with no terminal.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use indexmap::IndexMap;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ChildStdio, CliStopMode, ExitStatus, NodeError, Signal,
    SpawnOptions,
};
use kangentic_agent_common::shared::child_tree_stop::{
    ChildTreeStopOptions, ChildTrees, Unpin, child_has_exited,
};
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::Number;

use super::own_executable::{REFUSAL, SpawnKind, leading_executable};
use super::starter::ProgramStarter;
use crate::handled_errors::EmitEvent;
use crate::protocol::{CliSpawnParams, CliStdio, CliStream, HostEvent};

/// Holds the number of a process for as long as a stop of its tree takes, or gives `None`.
pub type PinRun = Arc<dyn Fn(u32) -> Option<Unpin> + Send + Sync>;

/// `shutdownWaitsForRun(run)`: a run that outlives the app is only waited for once somebody stopped it.
pub(super) const fn shutdown_waits_for(outlives_app: bool, stop_requested: bool) -> bool {
    !outlives_app || stop_requested
}

struct CliRun {
    child: Arc<dyn ChildHandle>,
    leads_group: bool,
    tree_kill_started: AtomicBool,
    outlives_app: bool,
    stop_requested: Cell<bool>,
}

type Runs = Rc<RefCell<IndexMap<u64, Rc<CliRun>>>>;

/// `HostCliProcesses`. Lives on a tokio `LocalSet`.
pub struct CliRuns {
    runs: Runs,
    emit: EmitEvent,
    starter: ProgramStarter,
    trees: ChildTrees,
    pin_run: PinRun,
}

impl CliRuns {
    #[must_use]
    pub fn new(emit: EmitEvent, starter: ProgramStarter, pin_run: PinRun) -> Self {
        let trees = ChildTrees::new(Arc::clone(&starter.processes), starter.platform);
        Self {
            runs: Rc::default(),
            emit,
            starter,
            trees,
            pin_run,
        }
    }

    /// `start(params)`. A program that does not start tells so with an error and its end.
    pub fn start(&self, params: CliSpawnParams) {
        let process_id = params.process_id;
        let executable = if params.shell {
            leading_executable(&params.command)
        } else {
            params.command.clone()
        };
        // The text a user wrote may name this app.
        if params.user_command != Some(true) && self.starter.own.is_program(&executable) {
            (self.emit)(HostEvent::CliError {
                process_id,
                error: RemoteError::new(REFUSAL).into(),
            });
            (self.emit)(HostEvent::CliClose {
                process_id,
                code: None,
                signal: None,
            });
            return;
        }
        let outlives_app = params.outlives_app == Some(true);
        let options = SpawnOptions {
            cwd: Some(params.cwd),
            env: params.env,
            shell: params.shell,
            detached: params.detached,
            stdio: match params.stdio {
                Some(CliStdio::Ignore) => ChildStdio::Ignore,
                Some(CliStdio::Pipe) | None => ChildStdio::Pipe,
            },
            windows_hide: params.windows_hide.unwrap_or(true),
            outlives_app,
            stdin_file: params.stdin_file,
            user_command: params.user_command == Some(true),
            windows_verbatim_arguments: params.windows_verbatim_arguments == Some(true),
            caller: None,
        };
        let child = self.starter.spawn(
            SpawnKind::Cli,
            &executable,
            params.caller.as_deref(),
            &params.command,
            &params.args,
            &options,
        );
        let run = Rc::new(CliRun {
            child: Arc::clone(&child.handle),
            leads_group: params.detached,
            tree_kill_started: AtomicBool::new(false),
            outlives_app,
            stop_requested: Cell::new(false),
        });
        self.runs.borrow_mut().insert(process_id, run);
        let told = follow(
            process_id,
            child,
            Rc::clone(&self.runs),
            Arc::clone(&self.emit),
        );
        tokio::task::spawn_local(told);
    }

    /// `write(processId, data)`
    pub fn write(&self, process_id: u64, data: &str) {
        if let Some(run) = self.run(process_id) {
            run.child.write_stdin(data.as_bytes());
        }
    }

    /// `endInput(processId, data)`
    pub fn end_input(&self, process_id: u64, data: Option<&str>) {
        if let Some(run) = self.run(process_id) {
            if let Some(data) = data {
                run.child.write_stdin(data.as_bytes());
            }
            run.child.end_stdin();
        }
    }

    /// `stop(processId, mode)`
    pub fn stop(&self, process_id: u64, mode: CliStopMode) {
        if let Some(run) = self.run(process_id) {
            run.stop_requested.set(true);
            self.stop_run(&run, mode);
        }
    }

    /// `stopAll()`: every run that does not outlive the app.
    pub fn stop_all(&self) {
        let runs: Vec<_> = self.runs.borrow().values().cloned().collect();
        for run in runs.iter().filter(|run| !run.outlives_app) {
            self.stop_run(run, CliStopMode::Tree);
        }
    }

    /// `pidOf(processId)`
    #[must_use]
    pub fn pid_of(&self, process_id: u64) -> Option<u32> {
        self.run(process_id)?.child.pid()
    }

    /// `liveCount`: the runs a shutdown waits for.
    #[must_use]
    pub fn live_count(&self) -> usize {
        let is_live = |run: &&Rc<CliRun>| {
            shutdown_waits_for(run.outlives_app, run.stop_requested.get())
                && run.child.pid().is_some()
                && !child_has_exited(&*run.child)
        };
        self.runs.borrow().values().filter(is_live).count()
    }

    fn run(&self, process_id: u64) -> Option<Rc<CliRun>> {
        self.runs.borrow().get(&process_id).cloned()
    }

    fn stop_run(&self, run: &CliRun, mode: CliStopMode) {
        let options = ChildTreeStopOptions {
            leads_group: run.leads_group,
            tree_kill_latch: Some(&run.tree_kill_started),
            pin_root: Some(&*self.pin_run),
        };
        match mode {
            CliStopMode::Process => {
                run.child.kill(Signal::Terminate);
            }
            CliStopMode::TreeNow => self.trees.kill_child_tree_now(&*run.child, options),
            CliStopMode::Tree => self.trees.stop_child_tree(&run.child, options),
        }
    }
}

/// Tells what the child does, until its output has ended.
async fn follow(process_id: u64, mut child: Child, runs: Runs, emit: EmitEvent) {
    while let Some(event) = child.events.recv().await {
        let data = |stream, data| HostEvent::CliData {
            process_id,
            stream,
            data,
        };
        emit(match event {
            ChildEvent::Spawned => HostEvent::CliSpawned {
                process_id,
                pid: child.handle.pid(),
            },
            ChildEvent::Stdout(chunk) => data(CliStream::Stdout, chunk),
            ChildEvent::Stderr(chunk) => data(CliStream::Stderr, chunk),
            // It stopped reading, which is its own business.
            ChildEvent::StdinFailed(_) => continue,
            ChildEvent::Failed(error) => HostEvent::CliError {
                process_id,
                error: host_error(error, &*child.handle).into(),
            },
            ChildEvent::Exit(ExitStatus { code, signal }) => HostEvent::CliExit {
                process_id,
                code,
                signal,
            },
            ChildEvent::Close(ExitStatus { code, signal }) => {
                runs.borrow_mut().shift_remove(&process_id);
                emit(HostEvent::CliClose {
                    process_id,
                    code,
                    signal,
                });
                return;
            }
        });
    }
}

/// The error with its number, which Node also gives a child that did not start as its exit code.
fn host_error(error: NodeError, child: &dyn ChildHandle) -> RemoteError {
    let mut told = RemoteError::new(error.message);
    told.code = error.code;
    if child.pid().is_none() {
        let number = child
            .exit_status()
            .code
            .and_then(|code| i32::try_from(code).ok());
        told.errno = number.map(|number| Number::new(number.into()));
    }
    told
}

/// The cases of `host-cli-processes.test.ts`. The ones with a real child need the VM, or are proven by
/// `agent-common`'s tests of the same starts.
#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::SignalTarget;
    use kangentic_agent_common::utility_process::event_loop_watchdog::SpanLabels;

    use super::*;
    use crate::lock;
    use crate::spawn::testing::{
        Asked, FakeChild, FakeProcesses, OWN_PROGRAM, cli_params, on_local_set, settle,
        starter_over,
    };

    struct Bench {
        processes: Arc<FakeProcesses>,
        runs: CliRuns,
        events: Arc<Mutex<Vec<HostEvent>>>,
        /// Pins and starts, in the order they came.
        pinned: Arc<Mutex<Vec<(u32, usize)>>>,
    }

    fn bench(platform: Platform) -> Bench {
        let processes = Arc::new(FakeProcesses::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let pinned = Arc::new(Mutex::new(Vec::new()));
        let emit: EmitEvent = {
            let events = Arc::clone(&events);
            Arc::new(move |event| lock(&events).push(event))
        };
        let pin: PinRun = {
            let (pinned, processes) = (Arc::clone(&pinned), Arc::clone(&processes));
            Arc::new(move |pid| {
                lock(&pinned).push((pid, processes.started().len()));
                None
            })
        };
        Bench {
            runs: CliRuns::new(emit, starter_over(&processes, platform), pin),
            processes,
            events,
            pinned,
        }
    }

    impl Bench {
        fn start(&self, params: CliSpawnParams) -> Arc<FakeChild> {
            self.runs.start(params);
            self.processes.last()
        }

        fn events(&self) -> Vec<HostEvent> {
            lock(&self.events).clone()
        }
    }

    fn refused(process_id: u64, error: RemoteError) -> [HostEvent; 2] {
        [
            HostEvent::CliError {
                process_id,
                error: error.into(),
            },
            HostEvent::CliClose {
                process_id,
                code: None,
                signal: None,
            },
        ]
    }

    #[tokio::test]
    async fn passes_input_on_and_tells_everything_in_order() {
        on_local_set(async {
            let bench = bench(Platform::Linux);
            let child = bench.start(cli_params(1));
            bench.runs.write(1, "what changed");
            bench.runs.end_input(1, Some(" today"));
            assert_eq!(
                child.asked(),
                [
                    Asked::Write("what changed".to_owned()),
                    Asked::Write(" today".to_owned()),
                    Asked::EndStdin,
                ]
            );
            child.tell(ChildEvent::Spawned);
            child.tell(ChildEvent::Stdout(b"answer".to_vec()));
            child.tell(ChildEvent::Stderr(b"a warning".to_vec()));
            assert_eq!(bench.runs.live_count(), 1);
            child.exits(3);
            assert_eq!(bench.runs.live_count(), 0);
            settle().await;
            let (process_id, code, signal) = (1, Some(3), None::<String>);
            let expected = [
                HostEvent::CliSpawned {
                    process_id,
                    pid: Some(child.pid),
                },
                HostEvent::CliData {
                    process_id,
                    stream: CliStream::Stdout,
                    data: b"answer".to_vec(),
                },
                HostEvent::CliData {
                    process_id,
                    stream: CliStream::Stderr,
                    data: b"a warning".to_vec(),
                },
                HostEvent::CliExit {
                    process_id,
                    code,
                    signal: signal.clone(),
                },
                HostEvent::CliClose {
                    process_id,
                    code,
                    signal,
                },
            ];
            assert_eq!(bench.events(), expected);
            // Nothing goes to a run that is over.
            bench.runs.write(1, "late");
            bench.runs.end_input(1, Some("later"));
            bench.runs.stop(1, CliStopMode::Tree);
            assert_eq!(child.asked().len(), 3);
        })
        .await;
    }

    #[tokio::test]
    async fn refuses_the_app_itself_unless_the_user_wrote_the_command() {
        on_local_set(async {
            let bench = bench(Platform::Linux);
            let own = |process_id, shell: bool, user_command| CliSpawnParams {
                command: if shell {
                    format!("\"{OWN_PROGRAM}\" --version")
                } else {
                    OWN_PROGRAM.to_owned()
                },
                shell,
                user_command,
                ..cli_params(process_id)
            };
            bench.runs.start(own(1, false, None));
            bench.runs.start(own(2, true, Some(false)));
            let refusal = || RemoteError::new(REFUSAL);
            assert_eq!(
                bench.events(),
                [refused(1, refusal()), refused(2, refusal())].concat()
            );
            assert!(bench.processes.started().is_empty());

            bench.runs.start(own(3, false, Some(true)));
            bench.runs.start(own(4, true, Some(true)));
            let names_it = CliSpawnParams {
                command: format!("\"/usr/bin/node\" -e \"0\" \"why does {OWN_PROGRAM} crash\""),
                shell: true,
                ..cli_params(5)
            };
            bench.runs.start(names_it);
            assert_eq!(bench.processes.started().len(), 3);
        })
        .await;
    }

    #[tokio::test]
    async fn a_program_that_does_not_start_tells_its_error_with_the_number() {
        on_local_set(async {
            let bench = bench(Platform::Windows);
            bench
                .processes
                .refuse_next("spawn agent ENOENT", "ENOENT", Some(-4058));
            bench.runs.start(cli_params(5));
            assert_eq!((bench.runs.pid_of(5), bench.runs.live_count()), (None, 0));
            settle().await;
            let mut error = RemoteError::new("spawn agent ENOENT").with_code("ENOENT");
            error.errno = Some(Number::new(-4058.0));
            let expected = [
                HostEvent::CliError {
                    process_id: 5,
                    error: error.into(),
                },
                HostEvent::CliClose {
                    process_id: 5,
                    code: Some(-4058),
                    signal: None,
                },
            ];
            assert_eq!(bench.events(), expected);
        })
        .await;
    }

    /// The number of a start that failed is the exit code of a child that never was. A child that ran has none.
    #[tokio::test]
    async fn an_error_of_a_running_program_has_no_number() {
        on_local_set(async {
            let bench = bench(Platform::Linux);
            let child = bench.start(cli_params(1));
            child.tell(ChildEvent::Failed(NodeError {
                message: "kill EPERM".to_owned(),
                code: Some("EPERM".to_owned()),
            }));
            settle().await;
            let expected = HostEvent::CliError {
                process_id: 1,
                error: RemoteError::new("kill EPERM").with_code("EPERM").into(),
            };
            assert_eq!(bench.events(), [expected]);
        })
        .await;
    }

    #[tokio::test]
    async fn a_program_gets_what_the_app_asked_for() {
        on_local_set(async {
            let bench = bench(Platform::Windows);
            let usual = bench.start(cli_params(1));
            let expected = SpawnOptions {
                cwd: Some("/mock".to_owned()),
                env: cli_params(1).env,
                ..SpawnOptions::default()
            };
            assert_eq!(usual.options, expected);
            assert!(usual.options.windows_hide);

            let other = bench.start(CliSpawnParams {
                shell: true,
                detached: true,
                stdio: Some(CliStdio::Ignore),
                windows_hide: Some(false),
                outlives_app: Some(true),
                stdin_file: Some("/tmp/in".to_owned()),
                user_command: Some(true),
                windows_verbatim_arguments: Some(true),
                ..cli_params(2)
            });
            let expected = SpawnOptions {
                shell: true,
                detached: true,
                stdio: ChildStdio::Ignore,
                windows_hide: false,
                outlives_app: true,
                stdin_file: Some("/tmp/in".to_owned()),
                user_command: true,
                windows_verbatim_arguments: true,
                ..expected
            };
            assert_eq!(other.options, expected);
        })
        .await;
    }

    #[tokio::test]
    async fn a_program_that_stopped_reading_is_no_error() {
        on_local_set(async {
            let bench = bench(Platform::Linux);
            let child = bench.start(cli_params(1));
            child.tell(ChildEvent::StdinFailed(NodeError {
                message: "write EPIPE".to_owned(),
                code: Some("EPIPE".to_owned()),
            }));
            child.tell(ChildEvent::Spawned);
            settle().await;
            assert!(matches!(bench.events()[..], [HostEvent::CliSpawned { .. }]));
        })
        .await;
    }

    #[tokio::test]
    async fn a_start_is_a_span_named_for_its_program() {
        on_local_set(async {
            let bench = bench(Platform::Linux);
            let labels = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&labels);
            bench
                .runs
                .starter
                .monitor
                .set_sync_span_label_sink(Some(Arc::new(move |label| {
                    lock(&sink).push(label.map(str::to_owned));
                })));
            bench.runs.start(cli_params(1));
            bench.runs.start(CliSpawnParams {
                command: "\"agent-cli\" -p \"a prompt that names git\"".to_owned(),
                shell: true,
                ..cli_params(2)
            });
            let label = Some("cli:spawn:agent-cli".to_owned());
            assert_eq!(*lock(&labels), [label.clone(), None, label, None]);
        })
        .await;
    }

    const WINDOWS_STOP: &str = "taskkill /pid 4321 /T /F";

    #[tokio::test]
    async fn a_stop_on_windows_takes_the_tree_with_its_number_held() {
        on_local_set(async {
            for mode in [CliStopMode::Tree, CliStopMode::TreeNow] {
                let bench = bench(Platform::Windows);
                bench.start(cli_params(1));
                bench.runs.stop(1, mode);
                bench.runs.stop(1, mode);
                assert_eq!(bench.processes.lines()[1..], [WINDOWS_STOP]);
                // Held while only the run itself had started.
                assert_eq!(*lock(&bench.pinned), [(4321, 1)]);
            }
        })
        .await;
    }

    #[tokio::test]
    async fn a_stop_of_the_process_starts_nothing() {
        on_local_set(async {
            let bench = bench(Platform::Windows);
            let child = bench.start(cli_params(1));
            bench.runs.stop(1, CliStopMode::Process);
            assert_eq!(child.asked(), [Asked::Kill(Signal::Terminate)]);
            assert_eq!(bench.processes.started().len(), 1);
        })
        .await;
    }

    #[tokio::test]
    async fn an_ended_run_that_holds_its_output_is_reached_by_the_stop_at_once_only() {
        on_local_set(async {
            let group = SignalTarget::Group(4321);
            for (platform, expected) in [
                (Platform::Linux, vec![(group, Some(Signal::Kill))]),
                (Platform::Windows, Vec::new()),
            ] {
                let bench = bench(platform);
                let child = bench.start(CliSpawnParams {
                    detached: true,
                    ..cli_params(1)
                });
                child.tell(ChildEvent::Exit(ExitStatus {
                    code: Some(0),
                    signal: None,
                }));
                bench.runs.stop(1, CliStopMode::Tree);
                assert!(bench.processes.signals().is_empty());
                bench.runs.stop(1, CliStopMode::TreeNow);
                assert_eq!(bench.processes.signals(), expected);
                assert_eq!(bench.processes.started().len(), 1);
            }
        })
        .await;
    }

    #[tokio::test]
    async fn a_shutdown_leaves_a_run_that_outlives_the_app_until_it_was_stopped() {
        on_local_set(async {
            let bench = bench(Platform::Windows);
            bench.start(CliSpawnParams {
                outlives_app: Some(true),
                ..cli_params(1)
            });
            bench.start(cli_params(2));
            assert_eq!(bench.runs.live_count(), 1);
            bench.runs.stop_all();
            assert_eq!(bench.processes.lines()[2..], ["taskkill /pid 4322 /T /F"]);
            bench.runs.stop(1, CliStopMode::TreeNow);
            assert_eq!(bench.runs.live_count(), 2);
        })
        .await;
    }
}
