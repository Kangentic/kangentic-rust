//! `off-main-exec.ts`: running a program to its end and taking its output, in the process that hosts the
//! terminals, or here without one. The answers and the errors are those of Node's `exec` and `execFile`.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;

use crate::process::{Child, ChildEvent, ExitStatus, NodeError, Signal, SpawnOptions};
use crate::shared::child_env::{Environment, process_environment, without_own_process_variables};
use crate::text_decoder::Utf8Decoder;
use crate::utility_process::off_main_cli::OffMain;
use kangentic_shared_types::text_enum;

/// Node's own `maxBuffer`.
const DEFAULT_MAX_BUFFER: usize = 1024 * 1024;

/// How long the host has for a run with no time limit of its own.
const UNBOUNDED_EXEC_BUDGET: Duration = Duration::from_secs(10 * 60);

/// How much longer the host has than the run.
const EXEC_BUDGET_MARGIN: Duration = Duration::from_secs(5);

/// `OffMainExecOptions`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecOptions {
    /// The folder it runs in.
    pub cwd: Option<String>,
    /// Its whole environment. This process's own when it is missing.
    pub env: Option<Environment>,
    /// End it after this long.
    pub timeout: Option<Duration>,
    /// End it past this many bytes of output. Node's 1 MB when it is missing.
    pub max_buffer: Option<usize>,
    /// Show no console window on Windows, as the original asks for it. Here none shows either way, because this app
    /// has no console that a program could use instead.
    pub windows_hide: bool,
}

/// `ExecOutput`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecOutput {
    /// What it printed.
    pub stdout: String,
    /// What it printed as errors.
    pub stderr: String,
}

/// What a [`HostExecRequest`] starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecCommand {
    /// `exec`: a line of the shell.
    Line(String),
    /// `execFile`: a program and its arguments.
    File {
        /// The program.
        file: String,
        /// Its arguments.
        args: Vec<String>,
    },
}

/// `HostExecRequest` of `src/main/pty/host/protocol.ts`. The environment is always there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostExecRequest {
    /// What to run.
    pub command: ExecCommand,
    /// How.
    pub options: ExecOptions,
    /// In a development build, who asked for it.
    pub caller: Option<String>,
}

/// `HostExecFailure` of `src/main/pty/host/protocol.ts`, which is what Node puts on the error of a run that
/// failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ExecFailure {
    /// `error.message`
    pub message: String,
    /// `error.code` of a run that did not start or was ended, such as `ENOENT`.
    pub code: Option<String>,
    /// `error.code` of one that ran to its end.
    pub exit_code: Option<i64>,
    /// It was ended for its time or its output.
    pub killed: bool,
    /// The signal it ended by.
    pub signal: Option<String>,
    /// What it had printed.
    pub stdout: String,
    /// What it had printed as errors.
    pub stderr: String,
    /// The command as one line.
    pub cmd: Option<String>,
}

/// Why a run gave no output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExecError {
    /// The program did.
    #[error(transparent)]
    Failed(Box<ExecFailure>),
    /// `PtyHostTimeoutError`
    #[error("The pty host did not answer {method} in time")]
    HostTimeout {
        /// The request it was.
        method: String,
    },
    /// `PtyHostExitedError`
    #[error("{0}")]
    HostExited(String),
    /// Any other error of the host's.
    #[error("{0}")]
    Other(String),
}

/// `OffMainExecutor`: runs a request in the host, which has the time given to answer.
pub type OffMainExecutor = Arc<
    dyn Fn(HostExecRequest, Duration) -> BoxFuture<'static, Result<ExecOutput, ExecError>>
        + Send
        + Sync,
>;

text_enum! {
    /// `ExecFailureKind`
    pub enum ExecFailureKind {
        Timeout = "timeout",
        Signal = "signal",
        ExitCode = "exit_code",
        SpawnError = "spawn_error",
        HostUnavailable = "host_unavailable",
        Other = "other",
    }
}

/// `ExecRunFailure`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecRunFailure {
    /// What went wrong, as a fixed word.
    pub kind: ExecFailureKind,
    /// The code of one that ran to its end.
    pub exit_code: Option<i64>,
}

const MAX_BUFFER_CODE: &str = "ERR_CHILD_PROCESS_STDIO_MAXBUFFER";

/// `execRunFailureOf(error)`
#[must_use]
pub fn exec_run_failure_of(error: &ExecError) -> ExecRunFailure {
    let failure = match error {
        ExecError::Failed(failure) => failure,
        ExecError::HostTimeout { .. } | ExecError::HostExited(_) => {
            return ExecRunFailure {
                kind: ExecFailureKind::HostUnavailable,
                exit_code: None,
            };
        }
        ExecError::Other(_) => {
            return ExecRunFailure {
                kind: ExecFailureKind::Other,
                exit_code: None,
            };
        }
    };
    let kind = if failure.exit_code.is_none() && failure.code.as_deref() == Some(MAX_BUFFER_CODE) {
        ExecFailureKind::Other
    } else if failure.killed {
        ExecFailureKind::Timeout
    } else if failure.signal.is_some() {
        ExecFailureKind::Signal
    } else if failure.exit_code.is_some() {
        ExecFailureKind::ExitCode
    } else if failure.code.is_some() {
        ExecFailureKind::SpawnError
    } else {
        ExecFailureKind::Other
    };
    ExecRunFailure {
        kind,
        exit_code: failure
            .exit_code
            .filter(|_| kind == ExecFailureKind::ExitCode),
    }
}

impl OffMain {
    /// `setOffMainExecutor(executor)`
    pub fn set_executor(&self, executor: Option<OffMainExecutor>) {
        *crate::write(&self.executor) = executor;
    }

    /// `execAsync(command, options)`
    pub async fn exec_async(
        &self,
        command: &str,
        options: ExecOptions,
    ) -> Result<ExecOutput, ExecError> {
        self.run(ExecCommand::Line(command.to_owned()), options)
            .await
    }

    /// `execFileAsync(file, args, options)`
    pub async fn exec_file_async(
        &self,
        file: &str,
        args: &[String],
        options: ExecOptions,
    ) -> Result<ExecOutput, ExecError> {
        let command = ExecCommand::File {
            file: file.to_owned(),
            args: args.to_vec(),
        };
        self.run(command, options).await
    }

    async fn run(
        &self,
        command: ExecCommand,
        options: ExecOptions,
    ) -> Result<ExecOutput, ExecError> {
        let env = without_own_process_variables(&options.env.unwrap_or_else(process_environment));
        let options = ExecOptions {
            env: Some(env),
            ..options
        };
        let executor = crate::read(&self.executor).clone();
        let Some(executor) = executor else {
            return self.run_here(&command, options).await;
        };
        let budget = options
            .timeout
            .filter(|timeout| !timeout.is_zero())
            .map_or(UNBOUNDED_EXEC_BUDGET, |timeout| {
                timeout + EXEC_BUDGET_MARGIN
            });
        let request = HostExecRequest {
            command,
            options,
            caller: self.caller(),
        };
        executor(request, budget).await
    }

    async fn run_here(
        &self,
        command: &ExecCommand,
        options: ExecOptions,
    ) -> Result<ExecOutput, ExecError> {
        run_exec(command, options, |file, args, options| {
            self.processes().spawn(file, args, options)
        })
        .await
        .map_err(|failure| ExecError::Failed(Box::new(failure)))
    }
}

/// `execFile` of Node's `child_process`, over whatever starts the program. The host runs its requests with it.
pub async fn run_exec(
    command: &ExecCommand,
    options: ExecOptions,
    spawn: impl FnOnce(&str, &[String], &SpawnOptions) -> Child,
) -> Result<ExecOutput, ExecFailure> {
    let (file, args, shell) = match command {
        ExecCommand::Line(line) => (line, [].as_slice(), true),
        ExecCommand::File { file, args } => (file, args.as_slice(), false),
    };
    let timeout = options.timeout.filter(|timeout| !timeout.is_zero());
    let max_buffer = options.max_buffer.unwrap_or(DEFAULT_MAX_BUFFER);
    let spawn_options = SpawnOptions {
        cwd: options.cwd,
        env: options.env.unwrap_or_else(process_environment),
        shell,
        windows_hide: options.windows_hide,
        ..SpawnOptions::default()
    };
    let mut child = spawn(file, args, &spawn_options);
    let mut deadline = timeout.map(|timeout| Box::pin(tokio::time::sleep(timeout)));
    let (mut stdout, mut stderr) = (Collected::default(), Collected::default());
    let mut killed = false;
    let mut error: Option<NodeError> = None;
    // A program can end and leave its output to one it started, which may hold it for good.
    let mut exited: Option<ExitStatus> = None;
    let status = loop {
        let event = tokio::select! {
            biased;
            () = async {
                match &mut deadline {
                    Some(deadline) => deadline.await,
                    None => std::future::pending().await,
                }
            } => {
                deadline = None;
                killed = true;
                child.handle.kill(Signal::Terminate);
                if exited.is_some() {
                    break exited;
                }
                continue;
            }
            event = child.events.recv() => event,
        };
        let too_long = match event {
            // The end of its output does not matter once it was ended: Node lets go of the output then.
            Some(ChildEvent::Close(status)) => break Some(status),
            Some(ChildEvent::Exit(status)) if killed => break Some(status),
            Some(ChildEvent::Exit(status)) => {
                exited = Some(status);
                false
            }
            Some(ChildEvent::Failed(failed)) => {
                error = Some(failed);
                break None;
            }
            None => break None,
            Some(ChildEvent::Stdout(chunk)) if !killed => !stdout.take(&chunk, max_buffer),
            Some(ChildEvent::Stderr(chunk)) if !killed => !stderr.take(&chunk, max_buffer),
            Some(_) => false,
        };
        if too_long {
            error = Some(max_buffer_exceeded(&stdout));
            killed = true;
            child.handle.kill(Signal::Terminate);
            if exited.is_some() {
                break exited;
            }
        }
    };
    let is_whole = killed || (stdout.finish(max_buffer) && stderr.finish(max_buffer));
    if !is_whole {
        error = Some(max_buffer_exceeded(&stdout));
    }
    let status = status.unwrap_or_default();
    let done = ExitStatus {
        code: Some(0),
        signal: None,
    };
    if error.is_none() && status == done {
        return Ok(ExecOutput {
            stdout: stdout.text,
            stderr: stderr.text,
        });
    }
    let cmd = [std::slice::from_ref(file), args].concat().join(" ");
    let (stdout, stderr) = (stdout.text, stderr.text);
    Err(match error {
        // An error Node did not make here says nothing of the exit.
        Some(error) => ExecFailure {
            message: error.message,
            code: error.code,
            exit_code: None,
            killed: false,
            signal: None,
            stdout,
            stderr,
            cmd: Some(cmd),
        },
        None => ExecFailure {
            message: format!("Command failed: {cmd}\n{stderr}"),
            code: None,
            exit_code: status.code,
            killed,
            signal: status.signal,
            stdout,
            stderr,
            cmd: Some(cmd),
        },
    })
}

/// The error of the stream that is full, which is stderr when stdout is not.
fn max_buffer_exceeded(stdout: &Collected) -> NodeError {
    let stream = if stdout.is_full { "stdout" } else { "stderr" };
    NodeError {
        message: format!("{stream} maxBuffer length exceeded"),
        code: Some(MAX_BUFFER_CODE.to_owned()),
    }
}

#[derive(Default)]
struct Collected {
    decoder: Utf8Decoder,
    text: String,
    is_full: bool,
}

impl Collected {
    /// Whether the chunk still fitted. One that does not is cut.
    fn take(&mut self, chunk: &[u8], max_buffer: usize) -> bool {
        let decoded = self.decoder.write(chunk);
        self.push(&decoded, max_buffer)
    }

    /// Takes what is left of a character that was cut off. Whether that still fitted.
    fn finish(&mut self, max_buffer: usize) -> bool {
        let decoded = self.decoder.end();
        self.push(&decoded, max_buffer)
    }

    fn push(&mut self, decoded: &str, max_buffer: usize) -> bool {
        self.is_full = self.text.len() + decoded.len() > max_buffer;
        if self.is_full {
            // The original counts bytes and then cuts that many characters.
            let left = max_buffer - self.text.len();
            self.text
                .push_str(kangentic_shared_domain::js::first_units(decoded, left));
        } else {
            self.text.push_str(decoded);
        }
        !self.is_full
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;
    use crate::lock;
    use crate::process::fake::{Asked, FakeProcesses};
    use std::sync::Mutex;

    fn off_main() -> (Arc<FakeProcesses>, Arc<OffMain>) {
        let processes = Arc::new(FakeProcesses::default());
        let off_main = Arc::new(OffMain::new(processes.clone(), Platform::Windows, None));
        (processes, off_main)
    }

    /// Runs `git log -1` against a child the test plays.
    async fn play(
        options: ExecOptions,
        script: impl AsyncFnOnce(&crate::process::fake::FakeChild),
    ) -> Result<ExecOutput, ExecError> {
        let (processes, off_main) = off_main();
        let run = tokio::spawn(async move {
            let args = ["log".to_owned(), "-1".to_owned()];
            off_main.exec_file_async("git", &args, options).await
        });
        while processes.started().is_empty() {
            tokio::task::yield_now().await;
        }
        script(&processes.last()).await;
        run.await.unwrap()
    }

    fn failure(error: Result<ExecOutput, ExecError>) -> ExecFailure {
        match error {
            Err(ExecError::Failed(failure)) => *failure,
            other => panic!("not a failed run: {other:?}"),
        }
    }

    #[tokio::test]
    async fn gives_the_whole_output() {
        let output = play(ExecOptions::default(), async |child| {
            child.tell(ChildEvent::Spawned);
            child.tell(ChildEvent::Stdout(vec![b'a', 0xC3]));
            child.tell(ChildEvent::Stdout(vec![0xA9]));
            child.complains("note");
            child.exits(0);
        });
        let expected = ExecOutput {
            stdout: "aé".to_owned(),
            stderr: "note".to_owned(),
        };
        assert_eq!(output.await, Ok(expected));
    }

    #[tokio::test]
    async fn fails_with_what_node_puts_on_the_error() {
        let error = play(ExecOptions::default(), async |child| {
            child.prints("half");
            child.complains("fatal: no\n");
            child.exits(128);
        });
        let error = failure(error.await);
        assert_eq!(
            error,
            ExecFailure {
                message: "Command failed: git log -1\nfatal: no\n".to_owned(),
                code: None,
                exit_code: Some(128),
                killed: false,
                signal: None,
                stdout: "half".to_owned(),
                stderr: "fatal: no\n".to_owned(),
                cmd: Some("git log -1".to_owned()),
            }
        );
        let kind = exec_run_failure_of(&ExecError::Failed(Box::new(error)));
        assert_eq!(
            (kind.kind, kind.exit_code),
            (ExecFailureKind::ExitCode, Some(128))
        );
    }

    #[tokio::test]
    async fn fails_when_the_program_does_not_start() {
        let error = play(ExecOptions::default(), async |child| {
            child.tell(ChildEvent::Failed(NodeError {
                message: "spawn git ENOENT".to_owned(),
                code: Some("ENOENT".to_owned()),
            }));
        });
        let error = failure(error.await);
        assert_eq!(
            (&*error.message, error.code.as_deref()),
            ("spawn git ENOENT", Some("ENOENT"))
        );
        assert_eq!(error.cmd.as_deref(), Some("git log -1"));
        let kind = exec_run_failure_of(&ExecError::Failed(Box::new(error)));
        assert_eq!(kind.kind, ExecFailureKind::SpawnError);
    }

    #[tokio::test(start_paused = true)]
    async fn ends_a_run_past_its_time_and_does_not_wait_for_its_output() {
        let options = ExecOptions {
            timeout: Some(Duration::from_millis(500)),
            ..ExecOptions::default()
        };
        let error = play(options, async |child| {
            child.prints("half");
            tokio::time::sleep(Duration::from_millis(499)).await;
            assert!(child.asked().is_empty());
            tokio::time::sleep(Duration::from_millis(2)).await;
            assert_eq!(child.asked(), [Asked::Kill(Signal::Terminate)]);
            child.prints("late");
            child.tell(ChildEvent::Exit(ExitStatus {
                code: None,
                signal: Some("SIGTERM".to_owned()),
            }));
        });
        let error = failure(error.await);
        assert_eq!(
            (error.killed, error.signal.as_deref()),
            (true, Some("SIGTERM"))
        );
        assert_eq!((&*error.stdout, error.exit_code), ("half", None));
        assert_eq!(error.message, "Command failed: git log -1\n");
        let kind = exec_run_failure_of(&ExecError::Failed(Box::new(error)));
        assert_eq!(kind.kind, ExecFailureKind::Timeout);
    }

    /// Measured on Node 24: a run whose program ended while another process keeps its output open is over
    /// at its limit, with the exit code it had.
    #[tokio::test(start_paused = true)]
    async fn is_over_at_its_limit_when_another_process_holds_the_output() {
        let options = ExecOptions {
            timeout: Some(Duration::from_millis(500)),
            max_buffer: Some(5),
            ..ExecOptions::default()
        };
        let exit = |code| {
            ChildEvent::Exit(ExitStatus {
                code: Some(code),
                signal: None,
            })
        };
        let output = play(options.clone(), async |child| {
            child.prints("1.2.3");
            child.tell(exit(0));
        });
        assert_eq!(output.await.unwrap().stdout, "1.2.3");
        let error = failure(play(options.clone(), async |child| child.tell(exit(3))).await);
        assert_eq!((error.exit_code, error.killed), (Some(3), true));
        let error = failure(
            play(options, async |child| {
                child.tell(exit(0));
                child.complains("too long");
            })
            .await,
        );
        assert_eq!(error.message, "stderr maxBuffer length exceeded");
        assert_eq!(error.stderr, "too l");
    }

    /// Measured on Node 24, with these bytes and this limit.
    #[tokio::test]
    async fn counts_the_rest_of_a_cut_character_too() {
        let options = ExecOptions {
            max_buffer: Some(5),
            ..ExecOptions::default()
        };
        let error = play(options, async |child| {
            child.tell(ChildEvent::Stdout(vec![b'a', b'b', b'c', 0xC3]));
            child.exits(0);
        });
        let error = failure(error.await);
        assert_eq!(error.message, "stdout maxBuffer length exceeded");
        assert_eq!(error.stdout, "abc\u{fffd}");
    }

    #[tokio::test]
    async fn ends_a_run_that_prints_too_much() {
        let options = ExecOptions {
            max_buffer: Some(5),
            ..ExecOptions::default()
        };
        let error = play(options, async |child| {
            child.prints("abc");
            child.prints("défg");
            child.exits(1);
        });
        let error = failure(error.await);
        assert_eq!(error.message, "stdout maxBuffer length exceeded");
        assert_eq!((&*error.stdout, error.killed), ("abcdé", false));
        let kind = exec_run_failure_of(&ExecError::Failed(Box::new(error)));
        assert_eq!(kind.kind, ExecFailureKind::Other);
    }

    #[tokio::test]
    async fn asks_the_host_and_gives_it_time_for_the_run() {
        let (processes, off_main) = off_main();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let in_host = Arc::clone(&asked);
        off_main.set_executor(Some(Arc::new(move |request, budget| {
            lock(&in_host).push((request, budget));
            Box::pin(async {
                Err(ExecError::HostTimeout {
                    method: "exec".to_owned(),
                })
            })
        })));
        let options = ExecOptions {
            env: Some([("chrome_crashpad_pipe_name".to_owned(), "x".to_owned())].into()),
            timeout: Some(Duration::from_secs(2)),
            ..ExecOptions::default()
        };
        let error = off_main.exec_async("git log", options).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "The pty host did not answer exec in time"
        );
        assert_eq!(
            exec_run_failure_of(&error).kind,
            ExecFailureKind::HostUnavailable
        );
        let _ = off_main.exec_async("git log", ExecOptions::default()).await;
        let asked = lock(&asked);
        assert_eq!(asked[0].0.command, ExecCommand::Line("git log".to_owned()));
        assert!(asked[0].0.options.env.as_ref().unwrap().is_empty());
        assert_eq!(asked[0].1, Duration::from_secs(7));
        assert_eq!(asked[1].1, Duration::from_secs(600));
        assert!(processes.started().is_empty());
    }

    /// `execRunFailureOf`: a host that is gone and any other error of it have no exit code to tell.
    #[test]
    fn names_the_errors_of_the_host_without_a_code() {
        for (error, expected) in [
            (
                ExecError::HostExited("the pty host exited".to_owned()),
                ExecFailureKind::HostUnavailable,
            ),
            (ExecError::Other("boom".to_owned()), ExecFailureKind::Other),
        ] {
            let failure = exec_run_failure_of(&error);
            assert_eq!((failure.kind, failure.exit_code), (expected, None));
        }
    }

    /// What ran a program can be lost without a word of how it ended, which is no success.
    #[tokio::test]
    async fn fails_a_run_that_was_lost_without_an_end() {
        let (_, other) = crate::process::fake::FakeChild::start(
            "git",
            &[],
            &SpawnOptions::default(),
            None,
            false,
        );
        let command = ExecCommand::Line("git log".to_owned());
        let failed = run_exec(&command, ExecOptions::default(), |_, _, _| {
            let (_, events) = tokio::sync::mpsc::unbounded_channel();
            Child {
                handle: other.handle,
                events,
            }
        })
        .await
        .unwrap_err();
        assert_eq!(failed.message, "Command failed: git log\n");
        assert_eq!((failed.exit_code, failed.killed), (None, false));
    }
}
