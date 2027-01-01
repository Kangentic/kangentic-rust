//! The real [`Commands`]: a board's programs, run where the app runs every other one.

use std::sync::Arc;

use crate::error::{BoardError, CommandCode, CommandFailure};
use crate::outside::{CommandOutput, CommandRequest, Commands};
use async_trait::async_trait;
use kangentic_agent_common::agent::cli::which::ProgramLookup;
use kangentic_agent_common::shared::child_env::child_process_env;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions};

/// Runs programs through the app's one [`OffMain`].
pub struct Programs {
    off_main: Arc<OffMain>,
    look_up: ProgramLookup,
}

impl Programs {
    /// `look_up` finds a program on `PATH`.
    #[must_use]
    pub const fn new(off_main: Arc<OffMain>, look_up: ProgramLookup) -> Self {
        Self { off_main, look_up }
    }
}

/// The error `execFileAsync` throws. One of the host has a text and nothing of the run.
fn failure(error: ExecError) -> BoardError {
    let failed = match error {
        ExecError::Failed(failed) => *failed,
        ExecError::HostTimeout { .. } | ExecError::HostExited(_) | ExecError::Other(_) => {
            return BoardError::Other(error.to_string());
        }
    };
    let exit = failed.exit_code.map(CommandCode::Exit);
    BoardError::Command(CommandFailure {
        message: failed.message,
        stderr: Some(failed.stderr),
        code: exit.or_else(|| failed.code.map(CommandCode::Name)),
        killed: failed.killed,
    })
}

#[async_trait]
impl Commands for Programs {
    async fn find(&self, name: &str) -> Option<String> {
        (self.look_up)(name.to_owned()).await.into_iter().next()
    }

    fn environment(&self) -> Vec<(String, String)> {
        child_process_env([]).into_iter().collect()
    }

    async fn run(&self, request: CommandRequest) -> Result<CommandOutput, BoardError> {
        let options = ExecOptions {
            cwd: request.folder,
            env: Some(request.environment.into_iter().collect()),
            timeout: Some(request.time_limit),
            max_buffer: Some(request.output_limit),
            windows_hide: false,
        };
        let ran = self
            .off_main
            .exec_file_async(&request.program, &request.arguments, options);
        let output = ran.await.map_err(failure)?;
        Ok(CommandOutput {
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use futures_util::FutureExt;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_agent_common::utility_process::off_main_exec::{
        ExecCommand, ExecFailure, ExecOutput, HostExecRequest,
    };

    use super::*;

    /// A computer that starts nothing: every run goes to the host that the test plays.
    struct NoProcesses;

    impl Processes for NoProcesses {
        fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
            panic!("{command} was started here")
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            panic!("a process was signalled")
        }
    }

    type Asked = Arc<Mutex<Vec<HostExecRequest>>>;

    fn programs(answer: Result<ExecOutput, ExecError>, found: &[&str]) -> (Programs, Asked) {
        let asked = Asked::default();
        let off_main = OffMain::new(Arc::new(NoProcesses), Platform::Windows, None);
        let requests = Arc::clone(&asked);
        off_main.set_executor(Some(Arc::new(move |request, _| {
            requests.lock().unwrap().push(request);
            std::future::ready(answer.clone()).boxed()
        })));
        let found: Vec<String> = found.iter().map(|&path| path.to_owned()).collect();
        let look_up: ProgramLookup = Arc::new(move |_| std::future::ready(found.clone()).boxed());
        (Programs::new(Arc::new(off_main), look_up), asked)
    }

    fn request() -> CommandRequest {
        CommandRequest {
            program: "az".to_owned(),
            arguments: vec!["version".to_owned()],
            environment: vec![("PATH".to_owned(), "/usr/bin".to_owned())],
            folder: Some("/work".to_owned()),
            time_limit: Duration::from_secs(30),
            output_limit: 7,
        }
    }

    async fn failed(error: ExecError) -> BoardError {
        programs(Err(error), &[])
            .0
            .run(request())
            .await
            .unwrap_err()
    }

    #[tokio::test]
    async fn hands_the_whole_request_on() {
        let output = ExecOutput {
            stdout: "out".to_owned(),
            stderr: "warning".to_owned(),
        };
        let (programs, asked) = programs(Ok(output), &[]);
        let ran = programs.run(request()).await.unwrap();
        assert_eq!(
            (ran.stdout.as_str(), ran.stderr.as_str()),
            ("out", "warning")
        );
        let options = ExecOptions {
            cwd: Some("/work".to_owned()),
            env: Some(request().environment.into_iter().collect()),
            timeout: Some(Duration::from_secs(30)),
            max_buffer: Some(7),
            windows_hide: false,
        };
        let command = ExecCommand::File {
            file: "az".to_owned(),
            args: vec!["version".to_owned()],
        };
        let expected = HostExecRequest {
            command,
            options,
            caller: None,
        };
        assert_eq!(*asked.lock().unwrap(), [expected]);
    }

    #[tokio::test]
    async fn keeps_what_the_run_says_of_its_failure() {
        let failure = ExecFailure {
            message: "Command failed: az version\nno".to_owned(),
            code: None,
            exit_code: Some(1),
            killed: false,
            signal: None,
            stdout: String::new(),
            stderr: "no".to_owned(),
            cmd: None,
        };
        let expected = CommandFailure {
            message: "Command failed: az version\nno".to_owned(),
            stderr: Some("no".to_owned()),
            code: Some(CommandCode::Exit(1)),
            killed: false,
        };
        let ended = failed(ExecError::Failed(Box::new(failure.clone()))).await;
        assert_eq!(ended, expected.clone().into());

        let missing = ExecFailure {
            code: Some("ENOENT".to_owned()),
            exit_code: None,
            ..failure.clone()
        };
        let code = Some(CommandCode::Name("ENOENT".to_owned()));
        let missing = failed(ExecError::Failed(Box::new(missing))).await;
        assert_eq!(
            missing,
            CommandFailure {
                code,
                ..expected.clone()
            }
            .into()
        );

        let stopped = ExecFailure {
            exit_code: None,
            killed: true,
            ..failure
        };
        let stopped = failed(ExecError::Failed(Box::new(stopped))).await;
        let expected = CommandFailure {
            code: None,
            killed: true,
            ..expected
        };
        assert_eq!(stopped, expected.into());
    }

    #[tokio::test]
    async fn a_failure_of_the_host_is_a_plain_error() {
        let method = "exec".to_owned();
        let late = failed(ExecError::HostTimeout { method }).await;
        let text = "The pty host did not answer exec in time".to_owned();
        assert_eq!(late, BoardError::Other(text));
    }

    #[tokio::test]
    async fn takes_the_first_program_found() {
        let found = async |paths| {
            programs(Ok(ExecOutput::default()), paths)
                .0
                .find("az")
                .await
        };
        assert_eq!(found(&["/a/az", "/b/az"]).await.as_deref(), Some("/a/az"));
        assert_eq!(found(&[]).await, None);
    }
}
