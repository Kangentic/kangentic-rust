//! Runs one command on a host through `ssh`, and waits for it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use kangentic_shared_domain::js;
use tokio::time::{Instant, sleep_until};

use crate::Later;
use crate::error::RemoteError;
use crate::process::{
    ProgramEnv, ProgramEvent, ProgramInput, ProgramStart, ProgramStarter, RunningProgram, StopMode,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_millis(60_000);

/// How a host is reached: the `ssh` program and its arguments, with the host itself last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshTarget {
    pub ssh_path: String,
    pub args: Vec<String>,
}

impl SshTarget {
    pub(crate) fn start(
        &self,
        args: Vec<String>,
        env: &ProgramEnv,
        input: ProgramInput,
    ) -> ProgramStart {
        ProgramStart {
            program: self.ssh_path.clone(),
            args,
            folder: None,
            env: env(),
            input,
            reads_output: true,
            leads_group: false,
        }
    }

    /// The arguments that run a command on the host.
    pub(crate) fn args_for(&self, remote_command: &str) -> Vec<String> {
        let command = std::iter::once(remote_command.to_owned());
        self.args.iter().cloned().chain(command).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshRunResult {
    /// The exit code, or `None` when a signal or the time limit ended it.
    pub code: Option<i64>,
    pub stdout: String,
    pub stderr: String,
}

/// What the command reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SshInput {
    #[default]
    Nothing,
    Text(String),
    /// A file `ssh` reads itself, however large.
    File(PathBuf),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshRunOptions {
    pub stdin: SshInput,
    /// A minute when it is not set.
    pub timeout: Option<Duration>,
}

/// Runs a command on one host. It fails only when `ssh` could not be started.
pub type SshRunner =
    Arc<dyn Fn(String, SshRunOptions) -> Later<Result<SshRunResult, RemoteError>> + Send + Sync>;

/// A command any login shell passes on unchanged: `sh -c '<script>'`.
///
/// # Errors
/// When the script holds a single quote, a backslash or a line break.
pub fn posix_shell_command(script: &str) -> Result<String, RemoteError> {
    if script.contains(['\'', '\\', '\n', '\r']) {
        return Err(RemoteError::new(
            "A script sent to a host holds no single quote, backslash or newline.",
        ));
    }
    Ok(format!("sh -c '{script}'"))
}

/// Why a run was ended before it was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStop {
    Timeout,
    OutputCap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectedRun {
    pub code: Option<i64>,
    pub stdout: String,
    pub stderr: String,
    pub stopped: Option<RunStop>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollectRunLimits {
    pub timeout: Option<Duration>,
    /// The most each of the two outputs may print.
    pub max_output_bytes: Option<usize>,
}

/// Read a program to its end. One over a limit is ended, and what it printed until then is kept.
///
/// # Errors
/// When the program could not be waited for.
pub async fn collect_run(
    mut program: RunningProgram,
    limits: CollectRunLimits,
) -> Result<CollectedRun, RemoteError> {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut stopped = None;
    let mut over_cap = false;
    let mut time_out_at = limits.timeout.map(|timeout| Instant::now() + timeout);
    loop {
        tokio::select! {
            event = program.events.recv() => {
                let (bytes, printed) = match event {
                    Some(ProgramEvent::Output(bytes)) => (bytes, &mut stdout),
                    Some(ProgramEvent::ErrorOutput(bytes)) => (bytes, &mut stderr),
                    Some(ProgramEvent::Closed(exit)) => {
                        return Ok(CollectedRun {
                            code: exit.code(),
                            stdout: String::from_utf8_lossy(&stdout).into_owned(),
                            stderr: String::from_utf8_lossy(&stderr).into_owned(),
                            stopped,
                        });
                    }
                    Some(ProgramEvent::Failed(error)) => return Err(error),
                    Some(
                        ProgramEvent::OutputEnded | ProgramEvent::ErrorOutputEnded | ProgramEvent::Exited(_),
                    ) => continue,
                    None => return Err(RemoteError::new("the program's end was never told")),
                };
                if over_cap {
                    continue;
                }
                let size = printed.len() + bytes.len();
                if limits.max_output_bytes.is_some_and(|most| size > most) {
                    over_cap = true;
                    stopped.get_or_insert(RunStop::OutputCap);
                    program.stop.stop(StopMode::TreeNow);
                } else {
                    printed.extend_from_slice(&bytes);
                }
            }
            () = sleep_until(time_out_at.unwrap_or_else(Instant::now)), if time_out_at.is_some() => {
                time_out_at = None;
                stopped.get_or_insert(RunStop::Timeout);
                program.stop.stop(StopMode::TreeNow);
            }
        }
    }
}

/// Runs commands on this host.
#[must_use]
pub fn create_ssh_runner(
    target: SshTarget,
    env: ProgramEnv,
    programs: Arc<dyn ProgramStarter>,
) -> SshRunner {
    Arc::new(move |remote_command, options| {
        let args = target.args_for(&remote_command);
        let input = match &options.stdin {
            SshInput::File(path) => ProgramInput::File(path.clone()),
            SshInput::Nothing | SshInput::Text(_) => ProgramInput::Written,
        };
        let started = programs.start(target.start(args, &env, input));
        Box::pin(run(started, options))
    })
}

async fn run(
    started: Result<RunningProgram, RemoteError>,
    options: SshRunOptions,
) -> Result<SshRunResult, RemoteError> {
    let program = started?;
    if let Some(input) = &program.input {
        if let SshInput::Text(text) = options.stdin {
            input.write(Bytes::from(text));
        }
        input.end();
    }
    let timeout = options.timeout.unwrap_or(DEFAULT_TIMEOUT);
    let limits = CollectRunLimits {
        timeout: Some(timeout),
        max_output_bytes: None,
    };
    let run = collect_run(program, limits).await?;
    if run.stopped != Some(RunStop::Timeout) {
        return Ok(SshRunResult {
            code: run.code,
            stdout: run.stdout,
            stderr: run.stderr,
        });
    }
    let seconds = js::round(timeout.as_secs_f64());
    Ok(SshRunResult {
        code: None,
        stdout: run.stdout,
        stderr: format!("{}\nssh did not finish within {seconds} s", run.stderr),
    })
}
