//! What an import needs of this computer: the shell that runs a project's own script, and the user's browser for a
//! sign-in.
//!
//! The guard on programs decides whether a script starts. Outside the test container it starts none, and the import
//! says so.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{ChildEvent, CliStopMode, ExitStatus, SpawnOptions};
use kangentic_agent_common::shared::child_env::child_process_env;
use kangentic_agent_common::utility_process::off_main_cli::{OffMain, OffMainChild};
use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::import_script::{
    HostCommands, HostFolder, LocalScripts, ScriptEvent, ScriptHosts, ScriptInvocation, ScriptProcess,
};
use kangentic_boards_github_linear::outside::Browser;
use kangentic_pty_lifecycle::spawn::script_invocation::resolve_script_invocation;
use kangentic_pty_lifecycle::spawn::shell_launch::{ShellLaunchTarget, resolve_shell_launch};

use super::live_sessions::SessionsAfar;

use super::window_link::WindowLink;
use crate::window_messages::WindowCall;

/// The browser the user has, opened by the window's program.
pub struct UsersBrowser(pub WindowLink);

#[async_trait]
impl Browser for UsersBrowser {
    async fn open(&self, url: &str) -> Result<(), BoardError> {
        let opened = self.0.ask::<()>(WindowCall::OpenLink(url.to_owned()));
        opened.await.map_err(|error| BoardError::Other(error.to_string()))
    }
}

/// `liveImportScriptRunner`, for a project on this computer.
pub struct ScriptsHere {
    /// They know the shell the user chose. Without agents there are none.
    pub sessions: Option<SessionsAfar>,
    pub off_main: Arc<OffMain>,
}

#[async_trait]
impl LocalScripts for ScriptsHere {
    async fn shell(&self) -> Result<String, BoardError> {
        let refused = || BoardError::refusal("The core runs no import scripts outside the test container");
        let sessions = self.sessions.as_ref().ok_or_else(refused)?;
        let (answer, answered) = tokio::sync::oneshot::channel();
        sessions.0.tell(move |manager| {
            let shell = manager.shell();
            tokio::task::spawn_local(async move {
                // Nobody waits any more when this fails.
                let _ = answer.send(shell.await);
            });
        });
        answered
            .await
            .map_err(|error| BoardError::Other(error.to_string()))
    }

    fn invocation(&self, shell: &str, script: &str) -> ScriptInvocation {
        let resolved = resolve_script_invocation(shell, script);
        ScriptInvocation {
            program: resolved.shell.exe,
            arguments: resolved.shell.args,
            windows_verbatim_arguments: resolved.windows_verbatim_arguments,
        }
    }

    fn start(&self, invocation: ScriptInvocation, folder: &str) -> Box<dyn ScriptProcess> {
        let platform = Platform::current();
        let target = ShellLaunchTarget::Program {
            file: &invocation.program,
            args: &invocation.arguments,
        };
        let launch = resolve_shell_launch(target, platform, || None);
        let options = SpawnOptions {
            cwd: Some(folder.to_owned()),
            env: child_process_env([]),
            detached: !platform.is_windows(),
            user_command: true,
            windows_verbatim_arguments: invocation.windows_verbatim_arguments,
            ..SpawnOptions::default()
        };
        let run = self.off_main.spawn_off_main(&launch.file, &launch.args, &options);
        run.child.handle.end_stdin();
        Box::new(RunningScript(run))
    }
}

struct RunningScript(OffMainChild);

#[async_trait]
impl ScriptProcess for RunningScript {
    async fn next(&mut self) -> ScriptEvent {
        while let Some(event) = self.0.child.events.recv().await {
            match event {
                ChildEvent::Stdout(printed) => return ScriptEvent::Stdout(printed),
                ChildEvent::Stderr(printed) => return ScriptEvent::Stderr(printed),
                ChildEvent::Failed(error) => return ScriptEvent::Failed(error.message),
                ChildEvent::Close(status) => return closed(&status),
                ChildEvent::Spawned | ChildEvent::StdinFailed(_) | ChildEvent::Exit(_) => {}
            }
        }
        closed(&self.0.child.handle.exit_status())
    }

    fn stop_tree(&mut self) {
        self.0.stopper.stop(CliStopMode::TreeNow);
    }
}

fn closed(status: &ExitStatus) -> ScriptEvent {
    ScriptEvent::Closed {
        code: status.code,
        by_signal: status.signal.is_some(),
    }
}

/// Every project is on this computer. #104 connects the hosts.
pub struct NoScriptHosts;

impl ScriptHosts for NoScriptHosts {
    fn host_of(&self, _project_path: &str) -> Option<HostFolder> {
        None
    }

    fn access(&self, _host_id: &str) -> Option<Arc<dyn HostCommands>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kangentic_agent_common::process::{Child, ChildHandle, Processes, Signal, SignalError, SignalTarget};
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    /// Starts nothing. Each child has done `tells` already.
    #[derive(Default)]
    struct Played {
        tells: Vec<ChildEvent>,
        started: Mutex<Vec<SpawnOptions>>,
    }

    struct Handle;

    impl ChildHandle for Handle {
        fn pid(&self) -> Option<u32> {
            None
        }

        fn exit_status(&self) -> ExitStatus {
            ExitStatus::default()
        }

        fn write_stdin(&self, _chunk: &[u8]) {}

        fn end_stdin(&self) {}

        fn kill(&self, _signal: Signal) -> bool {
            false
        }
    }

    impl Processes for Played {
        fn spawn(&self, _command: &str, _args: &[String], options: &SpawnOptions) -> Child {
            self.started.lock().unwrap().push(options.clone());
            let (tell, events) = unbounded_channel();
            for event in &self.tells {
                tell.send(event.clone()).unwrap();
            }
            Child {
                handle: Arc::new(Handle),
                events,
            }
        }

        fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
            Err(SignalError::NoSuchProcess)
        }
    }

    fn scripts(processes: &Arc<Played>) -> ScriptsHere {
        ScriptsHere {
            sessions: None,
            off_main: Arc::new(OffMain::new(processes.clone(), Platform::current(), None)),
        }
    }

    #[tokio::test]
    async fn a_script_runs_in_the_projects_folder_and_tells_how_it_ended() {
        let status = ExitStatus {
            code: Some(3),
            signal: None,
        };
        let processes = Arc::new(Played {
            tells: vec![
                ChildEvent::Spawned,
                ChildEvent::Stdout(b"[]".to_vec()),
                ChildEvent::Exit(status.clone()),
                ChildEvent::Close(status),
            ],
            started: Mutex::default(),
        });
        let scripts = scripts(&processes);
        let invocation = scripts.invocation("/bin/sh", "echo []");
        assert_eq!(invocation.program, "/bin/sh");
        let mut script = scripts.start(invocation, "/projects/one");
        let options = processes.started.lock().unwrap().pop().unwrap();
        assert_eq!(options.cwd.as_deref(), Some("/projects/one"));
        assert!(options.user_command);
        assert_eq!(script.next().await, ScriptEvent::Stdout(b"[]".to_vec()));
        let ended = ScriptEvent::Closed {
            code: Some(3),
            by_signal: false,
        };
        assert_eq!(script.next().await, ended);
    }

    #[tokio::test]
    async fn without_agents_a_script_is_refused() {
        let refused = scripts(&Arc::default()).shell().await;
        assert!(matches!(refused, Err(BoardError::Refusal(_))));
    }
}
