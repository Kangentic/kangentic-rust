//! What an adapter is made from, with a disk, databases and programs only a test has.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_adapters_shared::opencode_goose::spawn::{AdapterServices, PluginFolders};
use kangentic_agent_adapters_shared::opencode_goose::store::{
    AgentDatabases, StoreAccess, untimed,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, CliTargets, WslShellSpec, WslTags,
};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::wsl_distro::{
    NetworkingMode, WslDistroFacts, WslDistros, WslExec,
};
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, Processes, Signal, SignalError, SignalTarget,
    SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecError, ExecOutput, HostExecRequest,
};
use rusqlite::Connection;

use crate::fake_disk::FakeDisk;
use crate::fake_server::FakeServer;

/// A program that was started, and what it was started with.
pub struct Started {
    pub command: String,
    pub args: Vec<String>,
    pub options: SpawnOptions,
    stdin: Mutex<String>,
}

impl Started {
    pub fn stdin(&self) -> String {
        self.stdin.lock().unwrap().clone()
    }
}

impl ChildHandle for Started {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        let chunk = String::from_utf8_lossy(chunk);
        self.stdin.lock().unwrap().push_str(&chunk);
    }

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        unreachable!("a test ended {}", self.command)
    }
}

/// Programs that print what a test told them to and end with that code. No process is started.
#[derive(Default)]
pub struct Replays {
    pub prints: Mutex<VecDeque<(String, i64)>>,
    pub started: Mutex<Vec<Arc<Started>>>,
}

impl Processes for Replays {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let Some((text, code)) = self.prints.lock().unwrap().pop_front() else {
            unreachable!("a test started {command}")
        };
        let started = Arc::new(Started {
            command: command.to_owned(),
            args: args.to_vec(),
            options: options.clone(),
            stdin: Mutex::default(),
        });
        self.started.lock().unwrap().push(Arc::clone(&started));
        let (tell, events) = tokio::sync::mpsc::unbounded_channel();
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        for event in [
            ChildEvent::Spawned,
            ChildEvent::Stdout(text.into_bytes()),
            ChildEvent::Exit(status.clone()),
            ChildEvent::Close(status),
        ] {
            tell.send(event).unwrap();
        }
        Child {
            handle: started,
            events,
        }
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        _names: &[String],
        _inherited_wsl_env: Option<&str>,
    ) -> Environment {
        environment
    }

    fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _output: &str) -> Option<String> {
        None
    }
}

/// Every path opens a new database that these statements made.
#[derive(Default)]
pub struct SqlDatabases(pub Mutex<Vec<String>>, Mutex<Vec<String>>);

impl SqlDatabases {
    /// The databases that were opened to write to.
    pub fn opened(&self) -> Vec<String> {
        self.1.lock().unwrap().clone()
    }
}

impl AgentDatabases for SqlDatabases {
    fn open_read_only(&self, _path: &str) -> rusqlite::Result<Connection> {
        let connection = Connection::open_in_memory()?;
        for statement in &*self.0.lock().unwrap() {
            connection.execute_batch(statement)?;
        }
        Ok(connection)
    }

    fn open_writable(&self, path: &str) -> rusqlite::Result<Connection> {
        self.1.lock().unwrap().push(path.to_owned());
        self.open_read_only(path)
    }
}

/// What programs answer, one after another, and what was asked of them.
#[derive(Default)]
pub struct Programs {
    /// What `wsl.exe` prints when the app asks a distro about itself.
    pub distro: Mutex<VecDeque<String>>,
    /// `wsl.exe` fails each time.
    pub no_distro: AtomicBool,
    pub answers: Mutex<VecDeque<Result<ExecOutput, ExecError>>>,
    pub asked: Mutex<Vec<HostExecRequest>>,
}

pub struct Bench {
    pub disk: Arc<FakeDisk>,
    pub databases: Arc<SqlDatabases>,
    pub programs: Arc<Programs>,
    pub replays: Arc<Replays>,
    pub server: Arc<FakeServer>,
    pub services: AdapterServices,
}

impl Bench {
    pub fn new(platform: Platform, environment: Environment) -> Self {
        Self::with_hook(platform, environment, "/app/kangentic-hook")
    }

    pub fn with_hook(platform: Platform, environment: Environment, hook: &str) -> Self {
        let disk = Arc::new(FakeDisk::default());
        let databases = Arc::new(SqlDatabases::default());
        let programs = Arc::new(Programs::default());
        let server = Arc::new(FakeServer::default());
        let replays = Arc::new(Replays::default());
        let off_main = Arc::new(OffMain::new(replays.clone(), platform, None));
        let asked = Arc::clone(&programs);
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            asked.asked.lock().unwrap().push(request);
            let answer = asked.answers.lock().unwrap().pop_front().unwrap();
            Box::pin(async move { answer })
        })));
        let answers = Arc::clone(&programs);
        let run: WslExec = Arc::new(move |_, _: Duration| {
            if answers.no_distro.load(Ordering::Relaxed) {
                return Box::pin(async { Err(ExecError::Other("no such distro".to_owned())) });
            }
            let Some(text) = answers.distro.lock().unwrap().pop_front() else {
                unreachable!("a test asked a distro")
            };
            Box::pin(async move { printed(&text) })
        });
        let distros = Arc::new(WslDistros::new(run, Arc::new(SystemClock)));
        let targets = CliTargets::new(
            Arc::clone(&off_main),
            Arc::clone(&distros),
            Arc::new(NoTags),
            platform,
        );
        let targets = Arc::new(targets);
        let read = environment.clone();
        let mut detection = DetectionServices::new(
            disk.clone(),
            Arc::clone(&off_main),
            distros,
            Arc::clone(&targets),
            Arc::new(SystemClock),
            platform,
        );
        detection.environment = Arc::new(move || read.clone());
        detection.look_up = Arc::new(|_| Box::pin(async { Vec::new() }));
        let runs = CliRuns::new(off_main, Arc::clone(&targets), disk.clone(), platform);
        let services = AdapterServices {
            disk: disk.clone(),
            store: StoreAccess {
                files: disk.clone(),
                databases: databases.clone(),
                time_sync_work: untimed(),
            },
            detection: Arc::new(detection),
            targets,
            runs: Arc::new(runs),
            answers: Arc::new(AnswerDirectories::new(
                disk.clone(),
                Arc::new(SystemClock),
                platform,
                None,
                if platform.is_windows() {
                    r"C:\Temp"
                } else {
                    "/tmp"
                },
            )),
            http: server.clone(),
            hook: AgentHook::new(hook, platform),
            start_hook_inbox: Arc::new(|_, _| Box::new(())),
            plugins: PluginFolders {
                program: "/app".to_owned(),
                working: "/work".to_owned(),
            },
            platform,
            environment: Arc::new(move || environment.clone()),
            home: "/home/dev".to_owned(),
        };
        Self {
            disk,
            databases,
            programs,
            replays,
            server,
            services,
        }
    }
}

impl Programs {
    pub fn have_no_distro(&self) {
        self.no_distro.store(true, Ordering::Relaxed);
    }

    /// A distro named Ubuntu on a network of its own, whose shell sets these variables too.
    pub fn have_a_distro(&self, variables: &str) {
        let shell = format!(
            "__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/usr/bin\n{variables}\n__KANGENTIC_ENV_END__\n"
        );
        let paths =
            "\\\\wsl.localhost\\Ubuntu\\home\\dev\n\\\\wsl.localhost\\Ubuntu\\\nnat\n".to_owned();
        self.distro.lock().unwrap().extend([shell, paths]);
    }
}

pub fn printed(stdout: &str) -> Result<ExecOutput, ExecError> {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

pub fn variables<const COUNT: usize>(entries: [(&str, &str); COUNT]) -> Environment {
    Environment::from_iter(entries.map(|(name, value)| (name.to_owned(), value.to_owned())))
}

/// A CLI in a WSL distribution.
pub fn distro_target(linux_cli_path: &str) -> CliTarget {
    let facts = WslDistroFacts {
        distro: "Ubuntu".to_owned(),
        home_linux: "/home/dev".to_owned(),
        home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
        unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
        interactive_path: "/usr/bin".to_owned(),
        env: indexmap::IndexMap::new(),
        networking_mode: NetworkingMode::Nat,
    };
    let place = kangentic_agent_common::agent::cli::cli_target::WslCliPlace {
        distro: "Ubuntu".to_owned(),
        facts,
        linux_cli_path: None,
    };
    CliTarget::new(CliPlace::Wsl(place), linux_cli_path)
}
