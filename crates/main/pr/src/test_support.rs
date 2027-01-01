//! What the tests here share: a git that is only a script, where no program runs, and the real one.

pub(crate) mod agents;
pub(crate) mod board;
pub(crate) mod play;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::{ProgramLookup, look_up_on_path};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, NodeError, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions, SystemProcesses,
};
use kangentic_agent_common::shared::child_env::{Environment, process_environment};
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteGitUnavailableError, RemoteLineCount,
    RemoteWorkingFile,
};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::{Git, GitParts};
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::shared::remotes::GitRemote;

/// What a line of git does.
#[derive(Debug, Clone)]
pub(crate) enum Answer {
    Ends {
        code: i64,
        stdout: String,
        stderr: String,
    },
    /// It runs on.
    Never,
    /// The program or the host fails.
    CannotStart,
    /// The host cannot be reached.
    Unreachable(String),
}

impl Answer {
    pub fn printed(stdout: &str) -> Self {
        Self::Ends {
            code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    pub fn failed(code: i64, stderr: &str) -> Self {
        Self::Ends {
            code,
            stdout: String::new(),
            stderr: stderr.to_owned(),
        }
    }
}

/// It gets the folder git runs in, and the line.
type Script = Arc<dyn Fn(Option<&str>, &str) -> Answer + Send + Sync>;

struct ScriptedChild {
    status: Mutex<ExitStatus>,
    /// Held, so that a child that runs on stays there.
    _events: UnboundedSender<ChildEvent>,
}

impl ChildHandle for ScriptedChild {
    fn pid(&self) -> Option<u32> {
        Some(4321)
    }

    fn exit_status(&self) -> ExitStatus {
        self.status.lock().unwrap().clone()
    }

    fn write_stdin(&self, _chunk: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        true
    }
}

struct ScriptedProcesses {
    script: Script,
    lines: Arc<Mutex<Vec<String>>>,
    environments: Arc<Mutex<Vec<Environment>>>,
}

impl Processes for ScriptedProcesses {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let line = [&[command.to_owned()], args].concat().join(" ");
        self.lines.lock().unwrap().push(line.clone());
        self.environments.lock().unwrap().push(options.env.clone());
        let (events, receiver) = mpsc::unbounded_channel();
        let mut status = ExitStatus::default();
        let told = match (self.script)(options.cwd.as_deref(), &line) {
            Answer::Ends {
                code,
                stdout,
                stderr,
            } => {
                status.code = Some(code);
                vec![
                    ChildEvent::Spawned,
                    ChildEvent::Stdout(stdout.into_bytes()),
                    ChildEvent::Stderr(stderr.into_bytes()),
                    ChildEvent::Exit(status.clone()),
                    ChildEvent::Close(status.clone()),
                ]
            }
            Answer::Never => vec![ChildEvent::Spawned],
            Answer::CannotStart | Answer::Unreachable(_) => vec![
                ChildEvent::Failed(NodeError {
                    message: "spawn git ENOENT".to_owned(),
                    code: Some("ENOENT".to_owned()),
                }),
                ChildEvent::Close(ExitStatus::default()),
            ],
        };
        for event in told {
            events.send(event).unwrap();
        }
        Child {
            handle: Arc::new(ScriptedChild {
                status: Mutex::new(status),
                _events: events,
            }),
            events: receiver,
        }
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        Ok(())
    }
}

struct ScriptedHost {
    script: Script,
    lines: Arc<Mutex<Vec<String>>>,
}

impl RemoteGitRunner for ScriptedHost {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        _timeout: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        let line = format!("git {}", args.join(" "));
        self.lines.lock().unwrap().push(line.clone());
        Box::pin(async move {
            match (self.script)(None, &line) {
                Answer::Ends {
                    code,
                    stdout,
                    stderr,
                } => Ok(RemoteGitResult {
                    code,
                    stdout: stdout.into_bytes(),
                    stderr,
                }),
                Answer::Never => std::future::pending().await,
                Answer::CannotStart => Err(PlainError::new("the host failed").into()),
                Answer::Unreachable(message) => {
                    Err(RemoteGitUnavailableError::new(message, None).into())
                }
            }
        })
    }

    fn read_object<'a>(
        &'a self,
        _object_name: &'a str,
        _options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        panic!("nothing here reads an object")
    }

    fn read_working_file<'a>(
        &'a self,
        _relative_path: &'a str,
        _max_bytes: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        panic!("nothing here reads a file of the host")
    }

    fn count_untracked<'a>(
        &'a self,
        _relative_paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        panic!("nothing here counts lines")
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        panic!("nothing here watches the host")
    }
}

/// Remotes as git lists them.
fn remotes_of(urls: &[String]) -> Arc<[GitRemote]> {
    let named = urls.iter().enumerate().map(|(index, url)| GitRemote {
        name: match index {
            0 => "origin".to_owned(),
            index => format!("other{index}"),
        },
        url: url.clone(),
    });
    named.collect()
}

pub(crate) struct NoTelemetry;

impl Telemetry for NoTelemetry {
    fn track_event(&self, _name: &str, _properties: serde_json::Map<String, serde_json::Value>) {}

    fn report_handled_error(&self, _report: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

pub(crate) struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _error: &Caught, _details: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// A clock that stands still.
struct StillClock;

impl Clock for StillClock {
    fn now_ms(&self) -> i64 {
        0
    }
}

/// A [`Git`] that answers each line, such as `git status`, from a script.
pub(crate) struct ScriptedGit {
    pub git: Git,
    lines: Arc<Mutex<Vec<String>>>,
    environments: Arc<Mutex<Vec<Environment>>>,
}

/// A git that starts its programs here.
fn git_over(
    processes: Arc<dyn Processes>,
    environment: fn() -> Environment,
    look_up: ProgramLookup,
) -> Git {
    let platform = Platform::current();
    Git::new(GitParts {
        off_main: Arc::new(OffMain::new(processes, platform, None)),
        files: Arc::new(SystemFiles),
        platform,
        environment: Arc::new(environment),
        current_directory: Arc::new(|| None),
        look_up,
        clock: Arc::new(StillClock),
        reports: Arc::new(NoReports),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("the test has no worker"))),
        line_count_policy: UtilityRestartPolicy::new(
            line_count_policy_options(),
            Arc::new(NoTelemetry),
            Arc::default(),
        ),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    })
}

/// The git of this computer.
pub(crate) fn real_git() -> Git {
    let environment = Arc::new(process_environment);
    let look_up = look_up_on_path(Arc::new(SystemFiles), environment, Platform::current());
    git_over(Arc::new(SystemProcesses), process_environment, look_up)
}

impl ScriptedGit {
    /// On this computer.
    pub fn local(script: impl Fn(&str) -> Answer + Send + Sync + 'static) -> Self {
        Self::local_in(move |_folder, line| script(line))
    }

    /// On this computer, with a script that hears of the folder too.
    pub fn local_in(script: impl Fn(Option<&str>, &str) -> Answer + Send + Sync + 'static) -> Self {
        let lines = Arc::new(Mutex::default());
        let environments = Arc::new(Mutex::default());
        let processes = ScriptedProcesses {
            script: Arc::new(script),
            lines: Arc::clone(&lines),
            environments: Arc::clone(&environments),
        };
        let git = git_over(
            Arc::new(processes),
            Environment::default,
            Arc::new(|_program| Box::pin(async { Vec::new() })),
        );
        Self {
            git,
            lines,
            environments,
        }
    }

    /// On a host that has every folder.
    pub fn remote(script: impl Fn(&str) -> Answer + Send + Sync + 'static) -> Self {
        let scripted = Self::local(|line| unreachable!("{line} ran on this computer"));
        let host: Arc<dyn RemoteGitRunner> = Arc::new(ScriptedHost {
            script: Arc::new(move |_folder, line| script(line)),
            lines: Arc::clone(&scripted.lines),
        });
        scripted
            .git
            .set_remote_git_resolver(Some(Arc::new(move |_directory| Some(Arc::clone(&host)))));
        scripted
    }

    /// The environment of the newest run on this computer.
    pub fn last_environment(&self) -> Environment {
        self.environments.lock().unwrap().last().unwrap().clone()
    }
}
