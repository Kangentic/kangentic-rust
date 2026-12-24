//! `spawn-worker/`: the thread that starts programs, so that a slow start holds up no terminal.
//!
//! Windows can take half a second to start a program while the disk is busy.

use std::io;
use std::sync::Arc;
use std::thread;

use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::process::CliStopMode;
use kangentic_agent_common::shared::child_tree_stop::Unpin;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::LocalSet;

use super::cli_runs::{CliRuns, PinRun};
use super::exec::run_host_exec;
use super::starter::ProgramStarter;
use crate::handled_errors::EmitEvent;
use crate::protocol::{CliSpawnParams, ExecAnswer, ExecRequest, HostEvent};

/// `ToSpawnWorkerMessage`. A request whose worker is gone loses its answer, and whoever asked sees that.
pub enum ToWorker {
    Exec {
        request: Box<ExecRequest>,
        answer: oneshot::Sender<ExecAnswer>,
    },
    ListProcesses {
        answer: oneshot::Sender<Vec<ProcessInfo>>,
    },
    CliSpawn(Box<CliSpawnParams>),
    CliWrite {
        process_id: u64,
        data: String,
    },
    CliEndInput {
        process_id: u64,
        data: Option<String>,
    },
    CliStop {
        process_id: u64,
        mode: CliStopMode,
    },
    CliStopAll,
}

/// `FromSpawnWorkerMessage`. Its slow spans go to the monitor they were given, and its log is the host's.
#[derive(Debug, Clone, PartialEq)]
pub enum FromWorker {
    /// What a run tells the app.
    CliEvent(HostEvent),
    /// A run has a process. This is sent in the call that started it, so that the terminal thread can end the
    /// process when the worker dies right after.
    CliStarted {
        process_id: u64,
        pid: u32,
    },
    /// Windows is about to end the tree of this process.
    TreeKillStarted(u32),
    TreeKillEnded(u32),
}

/// `SpawnWorkerHandle`. Dropping it ends the worker.
pub trait SpawnWorker {
    fn post(&self, message: ToWorker);
}

/// `SpawnWorkerHandler`: does what the messages say. Lives on a tokio `LocalSet`.
pub struct WorkerHandler {
    runs: CliRuns,
    starter: ProgramStarter,
    news: UnboundedSender<FromWorker>,
}

impl WorkerHandler {
    #[must_use]
    pub fn new(news: UnboundedSender<FromWorker>, starter: ProgramStarter) -> Self {
        // A service that no longer listens is being disposed, here and below.
        let emit: EmitEvent = {
            let news = news.clone();
            Arc::new(move |event| drop(news.send(FromWorker::CliEvent(event))))
        };
        let pin_run: PinRun = {
            let news = news.clone();
            Arc::new(move |pid| {
                drop(news.send(FromWorker::TreeKillStarted(pid)));
                let news = news.clone();
                let ended: Unpin = Box::new(move || drop(news.send(FromWorker::TreeKillEnded(pid))));
                Some(ended)
            })
        };
        Self {
            runs: CliRuns::new(emit, starter.clone(), pin_run),
            starter,
            news,
        }
    }

    /// `handle(message)`
    pub fn handle(&self, message: ToWorker) {
        match message {
            ToWorker::Exec { request, answer } => {
                let starter = self.starter.clone();
                tokio::task::spawn_local(async move {
                    drop(answer.send(run_host_exec(*request, &starter).await));
                });
            }
            ToWorker::ListProcesses { answer } => {
                let listing = (self.starter.list)();
                tokio::task::spawn_local(async move { drop(answer.send(listing.await)) });
            }
            ToWorker::CliSpawn(params) => {
                let process_id = params.process_id;
                self.runs.start(*params);
                if let Some(pid) = self.runs.pid_of(process_id) {
                    drop(self.news.send(FromWorker::CliStarted { process_id, pid }));
                }
            }
            ToWorker::CliWrite { process_id, data } => self.runs.write(process_id, &data),
            ToWorker::CliEndInput { process_id, data } => {
                self.runs.end_input(process_id, data.as_deref());
            }
            ToWorker::CliStop { process_id, mode } => self.runs.stop(process_id, mode),
            ToWorker::CliStopAll => self.runs.stop_all(),
        }
    }
}

/// Lets go of the runtime without a wait. A read of the output of a program that still runs would hold it.
struct Ending(Option<Runtime>);

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// `spawn-worker-entry.ts`: a worker on a thread of its own. `news` closes when the thread ends, however it
/// ends.
///
/// # Errors
/// When the system has no thread to give.
pub fn start_worker(
    starter: ProgramStarter,
    news: UnboundedSender<FromWorker>,
) -> io::Result<Box<dyn SpawnWorker>> {
    struct ThreadWorker(UnboundedSender<ToWorker>);

    impl SpawnWorker for ThreadWorker {
        fn post(&self, message: ToWorker) {
            // A worker that is gone is told of by its closed news.
            drop(self.0.send(message));
        }
    }

    let (messages, mut waiting) = unbounded_channel();
    let run = move || {
        let runtime = match Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => Ending(Some(runtime)),
            Err(error) => {
                tracing::warn!("[pty-host] the spawn worker failed: {error}");
                return;
            }
        };
        let tasks = LocalSet::new();
        if let Some(runtime) = &runtime.0 {
            tasks.block_on(runtime, async {
                let handler = WorkerHandler::new(news, starter);
                while let Some(message) = waiting.recv().await {
                    handler.handle(message);
                }
            });
        }
    };
    thread::Builder::new()
        .name("pty-host-spawn-worker".to_owned())
        .spawn(run)?;
    Ok(Box::new(ThreadWorker(messages)))
}

/// The cases of `pty-host-spawn-worker.test.ts` for the handler.
#[cfg(test)]
mod tests {
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::ChildEvent;
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::*;
    use crate::spawn::testing::{Asked, FakeProcesses, cli_params, on_local_set, settle, starter_over};

    struct Bench {
        processes: Arc<FakeProcesses>,
        handler: WorkerHandler,
        news: UnboundedReceiver<FromWorker>,
    }

    fn bench(platform: Platform) -> Bench {
        let processes = Arc::new(FakeProcesses::default());
        let (sender, news) = unbounded_channel();
        Bench {
            handler: WorkerHandler::new(sender, starter_over(&processes, platform)),
            processes,
            news,
        }
    }

    impl Bench {
        fn spawn(&self, process_id: u64) {
            self.handler
                .handle(ToWorker::CliSpawn(Box::new(cli_params(process_id))));
        }

        fn posted(&mut self) -> Vec<FromWorker> {
            std::iter::from_fn(|| self.news.try_recv().ok()).collect()
        }
    }

    #[tokio::test]
    async fn tells_the_pid_in_the_call_that_starts_the_program() {
        on_local_set(async {
            let mut bench = bench(Platform::Linux);
            bench.spawn(3);
            let started = FromWorker::CliStarted {
                process_id: 3,
                pid: 4321,
            };
            assert_eq!(bench.posted(), [started]);
            bench.processes.last().tell(ChildEvent::Spawned);
            settle().await;
            let spawned = HostEvent::CliSpawned {
                process_id: 3,
                pid: Some(4321),
            };
            assert_eq!(bench.posted(), [FromWorker::CliEvent(spawned)]);

            bench.processes.refuse_next("spawn EACCES", "EACCES", None);
            bench.spawn(9);
            assert_eq!(bench.posted(), []);
            settle().await;
            assert!(matches!(
                bench.posted()[..],
                [
                    FromWorker::CliEvent(HostEvent::CliError { process_id: 9, .. }),
                    FromWorker::CliEvent(HostEvent::CliClose {
                        process_id: 9,
                        code: None,
                        ..
                    }),
                ]
            ));
        })
        .await;
    }

    #[tokio::test]
    async fn input_goes_to_the_run_it_names() {
        on_local_set(async {
            let bench = bench(Platform::Linux);
            bench.spawn(1);
            bench.spawn(2);
            bench.handler.handle(ToWorker::CliWrite {
                process_id: 1,
                data: "prompt".to_owned(),
            });
            bench.handler.handle(ToWorker::CliEndInput {
                process_id: 1,
                data: Some("tail".to_owned()),
            });
            bench.handler.handle(ToWorker::CliEndInput {
                process_id: 2,
                data: None,
            });
            let asked: Vec<_> = bench
                .processes
                .started()
                .iter()
                .map(|child| child.asked())
                .collect();
            let write = |text: &str| Asked::Write(text.to_owned());
            assert_eq!(
                asked,
                [
                    vec![write("prompt"), write("tail"), Asked::EndStdin],
                    vec![Asked::EndStdin]
                ]
            );
        })
        .await;
    }

    #[tokio::test]
    async fn a_tree_kill_is_told_before_it_starts_and_when_it_is_over() {
        on_local_set(async {
            let mut bench = bench(Platform::Windows);
            bench.spawn(1);
            bench.spawn(2);
            bench.posted();
            bench.handler.handle(ToWorker::CliStopAll);
            assert_eq!(
                bench.posted(),
                [
                    FromWorker::TreeKillStarted(4321),
                    FromWorker::TreeKillStarted(4322)
                ]
            );
            settle().await;
            assert_eq!(bench.posted(), []);
            let started = bench.processes.started();
            assert_eq!(started[2].line(), "taskkill /pid 4321 /T /F");
            started[2].exits(0);
            settle().await;
            assert_eq!(bench.posted(), [FromWorker::TreeKillEnded(4321)]);
        })
        .await;
    }
}
