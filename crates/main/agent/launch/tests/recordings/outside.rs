//! What the tests put in place of programs and the log.

use std::fmt::{Debug, Write};
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

/// Every run that was asked for.
#[derive(Clone, Default)]
pub struct Runs(Arc<Mutex<Vec<HostExecRequest>>>);

impl Runs {
    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    /// What `describe` says of each, from its program, its arguments and the request.
    pub fn asked(
        &self,
        describe: impl Fn(&str, &[String], &HostExecRequest) -> Value,
    ) -> Vec<Value> {
        let describe = |request: &HostExecRequest| match &request.command {
            ExecCommand::File { file, args } => describe(file, args, request),
            ExecCommand::Line(line) => json!(line),
        };
        self.0.lock().unwrap().iter().map(describe).collect()
    }
}

/// Runs of programs that `answer` answers, from the program's name.
pub fn programs(
    platform: Platform,
    answer: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
) -> (Arc<OffMain>, Runs) {
    let runs = Runs::default();
    let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
    let asked = runs.clone();
    off_main.set_executor(Some(Arc::new(move |request, _budget| {
        let answer = match &request.command {
            ExecCommand::File { file, .. } => answer(file),
            ExecCommand::Line(line) => answer(line),
        };
        asked.0.lock().unwrap().push(request);
        Box::pin(async move { answer })
    })));
    (Arc::new(off_main), runs)
}

pub fn printed(stdout: &str) -> Result<ExecOutput, ExecError> {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

/// A run that failed, by how it ended.
pub fn failed(how: &str) -> Result<ExecOutput, ExecError> {
    let exit_code = match how {
        "untracked" => Some(1),
        "refused" => Some(128),
        _ => None,
    };
    Err(ExecError::Failed(Box::new(ExecFailure {
        message: how.to_owned(),
        code: (how == "not-started").then(|| "ENOENT".to_owned()),
        exit_code,
        killed: how == "timeout",
        signal: (how == "timeout").then(|| "SIGTERM".to_owned()),
        stdout: String::new(),
        stderr: String::new(),
        cmd: None,
    })))
}

/// Keeps the message of each line of the log.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

struct Message<'a>(&'a mut String);

impl Visit for Message<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("kangentic_agent_launch")
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Message(&mut line));
        self.0.lock().unwrap().push(line);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// The answer of `work`, with what it wrote to the log on this thread.
pub fn logged<Answer>(work: impl FnOnce() -> Answer) -> (Answer, Vec<String>) {
    let log = Log::default();
    kangentic_port_fixtures::keep_every_line();
    let answer = tracing::subscriber::with_default(log.clone(), work);
    let lines = std::mem::take(&mut *log.0.lock().unwrap());
    (answer, lines)
}
