//! Runs a script, on this computer or on the project's host: `runner.ts`.
//!
//! Programs, shells and hosts belong to other parts of the app, which hand them in here.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_shared_domain::js::last_units;
use regex::Regex;

use crate::error::BoardError;
use crate::js::{pattern, trim};

/// How long a script may take.
pub(super) const TIME_LIMIT: Duration = Duration::from_secs(15);
const MAX_STDOUT_BYTES: usize = 256 * 1024;
const STDERR_TAIL_UNITS: usize = 4 * 1024;
const STDERR_LINES_SHOWN: usize = 3;
pub(super) const OUTPUT_TOO_LARGE: &str = "The script printed more than an import can read.";

/// A script as a shell runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptInvocation {
    /// The shell.
    pub program: String,
    /// Its arguments, the script among them.
    pub arguments: Vec<String>,
    /// Whether Windows gets the arguments as they are, because they are quoted already.
    pub windows_verbatim_arguments: bool,
}

/// What a running script did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptEvent {
    /// It printed this.
    Stdout(Vec<u8>),
    /// It printed this on its error stream.
    Stderr(Vec<u8>),
    /// It did not start, or cannot be reached.
    Failed(String),
    /// It ended, and everything it printed has arrived.
    Closed {
        /// Its exit code.
        code: Option<i64>,
        /// Whether a signal ended it.
        by_signal: bool,
    },
}

/// A script that runs. Dropping it does not stop it.
#[async_trait]
pub trait ScriptProcess: Send {
    /// What it does next. A caller may stop waiting and ask again, and misses nothing.
    async fn next(&mut self) -> ScriptEvent;

    /// `stop('treeNow')`: ends it and everything it started.
    fn stop_tree(&mut self);
}

/// Scripts on this computer.
#[async_trait]
pub trait LocalScripts: Send + Sync {
    /// The shell the user chose, or the computer's own.
    ///
    /// # Errors
    ///
    /// When there is none.
    async fn shell(&self) -> Result<String, BoardError>;

    /// `resolveScriptInvocation`: how this shell runs a script.
    fn invocation(&self, shell: &str, script: &str) -> ScriptInvocation;

    /// Starts it in this folder, with nothing to read, in the environment of `childProcessEnv` and as a
    /// command of the user's own. A failed start is its first event.
    fn start(&self, invocation: ScriptInvocation, folder: &str) -> Box<dyn ScriptProcess>;
}

/// Where a project's folder is on its host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFolder {
    /// The host.
    pub host_id: String,
    /// The folder, as the host names it.
    pub folder: String,
}

/// A program to run on a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCommand {
    /// The program.
    pub program: String,
    /// Its arguments.
    pub arguments: Vec<String>,
    /// The folder it runs in.
    pub folder: String,
    /// How long it may take.
    pub time_limit: Duration,
}

/// How a program on a host ended.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostCommandResult {
    /// Its exit code.
    pub code: Option<i64>,
    /// What it printed.
    pub stdout: String,
    /// What it printed on its error stream.
    pub stderr: Option<String>,
    /// Whether it was stopped at its time limit.
    pub timed_out: bool,
    /// What went wrong around it.
    pub error: Option<String>,
}

/// A host that can be reached now.
#[async_trait]
pub trait HostCommands: Send + Sync {
    /// `runCommand`
    ///
    /// # Errors
    ///
    /// When the host does not answer.
    async fn run(&self, command: HostCommand) -> Result<HostCommandResult, BoardError>;
}

/// The hosts projects are on.
pub trait ScriptHosts: Send + Sync {
    /// `agentPathsForProjectPath`: where the project is on its host. `None` for one on this computer.
    fn host_of(&self, project_path: &str) -> Option<HostFolder>;

    /// `hostAccessFor`. `None` when the host is not connected.
    fn access(&self, host_id: &str) -> Option<Arc<dyn HostCommands>>;
}

/// `ImportScriptRunResult`: how a script went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ScriptRun {
    Ended {
        code: Option<i64>,
        stdout: String,
        stderr: String,
    },
    TimedOut,
    NotStarted(String),
    /// Something the user can put right.
    Refused(String),
}

/// `stderrTailLines`: the last lines a script wrote about its failure, without their colors.
pub(super) fn stderr_tail_lines(stderr: &str) -> String {
    static COLOR: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1B\[[0-9;]*[A-Za-z]"));
    let plain = COLOR.replace_all(stderr, "");
    let lines: Vec<&str> = plain
        .split('\n')
        .map(trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(STDERR_LINES_SHOWN)..].join(" ")
}

/// `runImportScriptLocal`
pub(super) async fn run_local(
    scripts: &dyn LocalScripts,
    script: &str,
    folder: &str,
) -> Result<ScriptRun, BoardError> {
    let invocation = scripts.invocation(&scripts.shell().await?, script);
    let mut process = scripts.start(invocation, folder);
    let deadline = tokio::time::sleep(TIME_LIMIT);
    tokio::pin!(deadline);
    let (mut stdout, mut stderr) = (Vec::new(), String::new());
    loop {
        let event = tokio::select! {
            biased;
            () = &mut deadline => {
                process.stop_tree();
                return Ok(ScriptRun::TimedOut);
            }
            event = process.next() => event,
        };
        match event {
            ScriptEvent::Stdout(printed) => {
                if stdout.len() + printed.len() > MAX_STDOUT_BYTES {
                    process.stop_tree();
                    return Ok(ScriptRun::Refused(OUTPUT_TOO_LARGE.to_owned()));
                }
                stdout.extend(printed);
            }
            ScriptEvent::Stderr(printed) => {
                // The original decodes each piece by itself, so a letter cut in two is lost.
                stderr.push_str(&String::from_utf8_lossy(&printed));
                stderr = last_units(&stderr, STDERR_TAIL_UNITS).to_owned();
            }
            ScriptEvent::Failed(error) => return Ok(ScriptRun::NotStarted(error)),
            ScriptEvent::Closed { code, by_signal } => {
                return Ok(ScriptRun::Ended {
                    code: Some(code.unwrap_or_else(|| by_signal.into())),
                    stdout: String::from_utf8_lossy(&stdout).into_owned(),
                    stderr,
                });
            }
        }
    }
}

/// `runImportScriptOnHost`
pub(super) async fn run_on_host(
    hosts: &dyn ScriptHosts,
    host: HostFolder,
    script: &str,
) -> Result<ScriptRun, BoardError> {
    static TOO_LARGE_RESULT: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i-u)printed more than|byte limit"));
    static TOO_LARGE_REPLY: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i-u)over the [0-9]+ byte limit"));
    let too_large = || Ok(ScriptRun::Refused(OUTPUT_TOO_LARGE.to_owned()));
    let Some(access) = hosts.access(&host.host_id) else {
        let refusal = "This project's host is not available, so the script did not run.";
        return Ok(ScriptRun::Refused(refusal.to_owned()));
    };
    let command = HostCommand {
        program: "sh".to_owned(),
        arguments: vec!["-c".to_owned(), script.to_owned()],
        folder: host.folder,
        time_limit: TIME_LIMIT,
    };
    let result = match access.run(command).await {
        Ok(result) => result,
        Err(error) if TOO_LARGE_REPLY.is_match(&error.to_string()) => return too_large(),
        Err(error) => return Err(error),
    };
    let error = result.error.filter(|error| !error.is_empty());
    Ok(match error {
        Some(error) if TOO_LARGE_RESULT.is_match(&error) => return too_large(),
        _ if result.timed_out => ScriptRun::TimedOut,
        Some(error) => ScriptRun::Refused(error),
        None => ScriptRun::Ended {
            code: result.code,
            stdout: result.stdout,
            stderr: last_units(&result.stderr.unwrap_or_default(), STDERR_TAIL_UNITS).to_owned(),
        },
    })
}
