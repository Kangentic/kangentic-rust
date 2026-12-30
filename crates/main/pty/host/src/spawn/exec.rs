//! `runHostExec` of `host-exec.ts`: a program run to its end for the app.

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::process::{Child, ChildHandle, ExitStatus, Signal, SpawnOptions};
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecFailure, ExecOptions, ExecOutput, run_exec,
};
use kangentic_remote_link::error::RemoteError;

use super::own_executable::{REFUSAL, SpawnKind, leading_executable};
use super::starter::ProgramStarter;
use crate::protocol::{ExecAnswer, ExecPrinted, ExecRequest, HostExecFailure, Outcome};

/// The failure of a request that never ran.
pub(super) fn not_run(message: &str) -> ExecAnswer {
    Outcome(Err(Box::new(HostExecFailure {
        error: RemoteError::new(message).into(),
        exit_code: None,
        killed: false,
        signal: None,
        stdout: String::new(),
        stderr: String::new(),
        cmd: None,
    })))
}

/// `runHostExec(request)`
pub async fn run_host_exec(request: ExecRequest, starter: &ProgramStarter) -> ExecAnswer {
    let (is_own, executable, command, options, caller) = match request {
        ExecRequest::Exec {
            command,
            options,
            caller,
        } => {
            let is_own = starter.own.is_started_by_line(&command);
            let executable = leading_executable(&command);
            (
                is_own,
                executable,
                ExecCommand::Line(command),
                options,
                caller,
            )
        }
        ExecRequest::ExecFile {
            file,
            args,
            options,
            caller,
        } => {
            let is_own = starter.own.is_program(&file);
            let executable = file.clone();
            (
                is_own,
                executable,
                ExecCommand::File { file, args },
                options,
                caller,
            )
        }
    };
    if is_own {
        return not_run(REFUSAL);
    }
    let kill_signal = match options.kill_signal.as_deref() {
        Some("SIGKILL") => Some(Signal::Kill),
        Some("SIGINT") => Some(Signal::Interrupt),
        _ => None,
    };
    let options = ExecOptions {
        cwd: options.cwd,
        env: options.env,
        timeout: options.timeout.map(Duration::from_millis),
        max_buffer: options
            .max_buffer
            .map(|bytes| usize::try_from(bytes).unwrap_or(usize::MAX)),
        windows_hide: options.windows_hide.unwrap_or(false),
    };
    let was_refused = Cell::new(false);
    let start = |command: &str, args: &[String], options: &SpawnOptions| {
        let child = starter.spawn(
            SpawnKind::Exec,
            &executable,
            caller.as_deref(),
            command,
            args,
            options,
        );
        was_refused.set(is_refused(&*child.handle));
        match kill_signal {
            Some(signal) => killed_with(child, signal),
            None => child,
        }
    };
    let result = run_exec(&command, options, start).await;
    Outcome(match result {
        Ok(ExecOutput { stdout, stderr }) => Ok(ExecPrinted { stdout, stderr }),
        Err(failure) => Err(Box::new(failure_of(failure, was_refused.get()))),
    })
}

/// Whether Node throws for this start. It then hands out no child, so nothing knows of the command.
fn is_refused(child: &dyn ChildHandle) -> bool {
    child.pid().is_none() && child.exit_status().code.is_none()
}

/// `failure(error, stdout, stderr)`
fn failure_of(failure: ExecFailure, was_refused: bool) -> HostExecFailure {
    let mut error = RemoteError::new(failure.message);
    error.code = failure.code;
    HostExecFailure {
        error: error.into(),
        exit_code: failure.exit_code,
        killed: failure.killed,
        signal: failure.signal,
        stdout: failure.stdout,
        stderr: failure.stderr,
        cmd: failure.cmd.filter(|_| !was_refused),
    }
}

/// `killSignal`: ends a run past its limits with this signal.
fn killed_with(child: Child, signal: Signal) -> Child {
    struct KilledWith(Arc<dyn ChildHandle>, Signal);

    impl ChildHandle for KilledWith {
        fn pid(&self) -> Option<u32> {
            self.0.pid()
        }

        fn exit_status(&self) -> ExitStatus {
            self.0.exit_status()
        }

        fn write_stdin(&self, chunk: &[u8]) {
            self.0.write_stdin(chunk);
        }

        fn end_stdin(&self) {
            self.0.end_stdin();
        }

        fn kill(&self, _signal: Signal) -> bool {
            self.0.kill(self.1)
        }
    }

    Child {
        handle: Arc::new(KilledWith(child.handle, signal)),
        events: child.events,
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{ChildEvent, Processes};

    use super::*;
    use crate::protocol::ExecRequestOptions;
    use crate::spawn::testing::{Asked, FakeProcesses, OWN_PROGRAM, starter_over};

    fn git(options: ExecRequestOptions) -> ExecRequest {
        ExecRequest::ExecFile {
            file: "git".to_owned(),
            args: vec!["x".to_owned()],
            options,
            caller: None,
        }
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[tokio::test]
    async fn refuses_to_start_the_app_itself() {
        let processes = Arc::new(FakeProcesses::default());
        let starter = starter_over(&processes, Platform::Linux);
        let file = ExecRequest::ExecFile {
            file: OWN_PROGRAM.to_owned(),
            args: Vec::new(),
            options: ExecRequestOptions::default(),
            caller: None,
        };
        let line = ExecRequest::Exec {
            command: format!("\"{OWN_PROGRAM}\" --version"),
            options: ExecRequestOptions::default(),
            caller: None,
        };
        for request in [file, line] {
            let failure = run_host_exec(request, &starter).await.0.unwrap_err();
            assert_eq!(failure.error.to_string(), REFUSAL);
        }
        assert!(processes.started().is_empty());
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[tokio::test]
    async fn a_failed_run_has_its_exit_code_its_output_and_its_command() {
        let processes = Arc::new(FakeProcesses::default());
        let starter = starter_over(&processes, Platform::Linux);
        let play = async {
            let child = processes.next().await;
            child.tell(ChildEvent::Stdout(b"partial".to_vec()));
            child.tell(ChildEvent::Stderr(b"boom".to_vec()));
            child.exits(1);
        };
        let run = run_host_exec(git(ExecRequestOptions::default()), &starter);
        let (answer, ()) = tokio::join!(run, play);
        let failure = answer.0.unwrap_err();
        assert_eq!(
            *failure,
            HostExecFailure {
                error: RemoteError::new("Command failed: git x\nboom").into(),
                exit_code: Some(1),
                killed: false,
                signal: None,
                stdout: "partial".to_owned(),
                stderr: "boom".to_owned(),
                cmd: Some("git x".to_owned()),
            }
        );
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[tokio::test]
    async fn a_run_that_ends_well_answers_its_output_and_gets_its_options() {
        let env: kangentic_agent_common::shared::child_env::Environment =
            [("A".to_owned(), "1".to_owned())].into_iter().collect();
        let options = ExecRequestOptions {
            cwd: Some("/repo".to_owned()),
            env: Some(env.clone()),
            windows_hide: Some(true),
            ..ExecRequestOptions::default()
        };
        let line = ExecRequest::Exec {
            command: "git status".to_owned(),
            options: options.clone(),
            caller: None,
        };
        for (request, asked) in [(line, "git status"), (git(options), "git x")] {
            let is_line = matches!(request, ExecRequest::Exec { .. });
            let processes = Arc::new(FakeProcesses::default());
            let starter = starter_over(&processes, Platform::Linux);
            let play = async {
                let child = processes.next().await;
                child.tell(ChildEvent::Stdout(b"clean".to_vec()));
                child.tell(ChildEvent::Stderr(b"a hint".to_vec()));
                child.exits(0);
            };
            let (answer, ()) = tokio::join!(run_host_exec(request, &starter), play);
            let printed = ExecPrinted {
                stdout: "clean".to_owned(),
                stderr: "a hint".to_owned(),
            };
            assert_eq!(answer, Outcome(Ok(printed)));
            let child = processes.last();
            assert_eq!(child.line(), asked);
            assert_eq!(child.options.shell, is_line);
            assert_eq!(child.options.cwd.as_deref(), Some("/repo"));
            assert_eq!(child.options.env, env);
            assert!(child.options.windows_hide);
        }
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[tokio::test]
    async fn a_start_node_refuses_names_no_command() {
        // Node gives a program that is not there an exit code, and throws for any other failure.
        for (code, exit_code, cmd) in [("EINVAL", None, None), ("ENOENT", Some(-2), Some("git x"))]
        {
            let processes = Arc::new(FakeProcesses::default());
            processes.refuse_next("spawn git", code, exit_code);
            let starter = starter_over(&processes, Platform::Linux);
            let answer = run_host_exec(git(ExecRequestOptions::default()), &starter).await;
            let failure = answer.0.unwrap_err();
            assert_eq!(failure.error.0.code.as_deref(), Some(code));
            assert_eq!(failure.cmd.as_deref(), cmd);
        }
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[tokio::test(start_paused = true)]
    async fn a_run_past_its_time_is_ended_with_the_signal_it_names() {
        let processes = Arc::new(FakeProcesses::default());
        let starter = starter_over(&processes, Platform::MacOs);
        let options = ExecRequestOptions {
            timeout: Some(500),
            kill_signal: Some("SIGKILL".to_owned()),
            ..ExecRequestOptions::default()
        };
        let play = async {
            let child = processes.next().await;
            tokio::time::sleep(Duration::from_millis(501)).await;
            assert_eq!(child.asked(), [Asked::Kill(Signal::Kill)]);
            child.exits(1);
        };
        let (answer, ()) = tokio::join!(run_host_exec(git(options), &starter), play);
        assert!(answer.0.unwrap_err().killed);
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[test]
    fn a_child_with_a_signal_of_its_own_is_the_same_child_but_for_that() {
        let processes = Arc::new(FakeProcesses::default());
        let child = processes.spawn("git", &[], &SpawnOptions::default());
        let started = processes.last();
        let killed = killed_with(child, Signal::Interrupt).handle;
        assert_eq!(killed.pid(), Some(started.pid));
        killed.write_stdin(b"y");
        killed.end_stdin();
        assert!(killed.kill(Signal::Terminate));
        assert_eq!(
            started.asked(),
            [
                Asked::Write("y".to_owned()),
                Asked::EndStdin,
                Asked::Kill(Signal::Interrupt),
            ]
        );
        started.exits(3);
        assert_eq!(killed.exit_status().code, Some(3));
    }

    // runs-here: every program it asks for is a fake, so none is started or ended.
    #[tokio::test(start_paused = true)]
    async fn a_run_past_its_time_is_ended_with_sigint_when_it_names_it() {
        let processes = Arc::new(FakeProcesses::default());
        let starter = starter_over(&processes, Platform::MacOs);
        let options = ExecRequestOptions {
            timeout: Some(500),
            kill_signal: Some("SIGINT".to_owned()),
            ..ExecRequestOptions::default()
        };
        let play = async {
            let child = processes.next().await;
            tokio::time::sleep(Duration::from_millis(501)).await;
            assert_eq!(child.asked(), [Asked::Kill(Signal::Interrupt)]);
            child.exits(1);
        };
        let (answer, ()) = tokio::join!(run_host_exec(git(options), &starter), play);
        assert!(answer.0.unwrap_err().killed);
    }
}
