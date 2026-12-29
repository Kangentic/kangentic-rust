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
    /// What `withPrograms` of `record/computer.ts` notes of each.
    pub fn asked(&self) -> Vec<Value> {
        let describe = |request: &HostExecRequest| {
            let options = &request.options;
            let run = match &request.command {
                ExecCommand::Line(line) => json!(line),
                ExecCommand::File { file, args } => std::iter::once(file)
                    .chain(args)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into(),
            };
            json!({
                "run": run,
                "cwd": options.cwd,
                "timeout": options.timeout.map(|timeout| timeout.as_millis() as u64),
                "maxBuffer": options.max_buffer,
                "windowsHide": options.windows_hide.then_some(true),
            })
        };
        self.0.lock().unwrap().iter().map(describe).collect()
    }
}

/// Runs of programs that `answer` answers, from the program and its arguments.
pub fn programs(
    platform: Platform,
    answer: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
) -> (Arc<OffMain>, Runs) {
    let runs = Runs::default();
    let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
    let asked = runs.clone();
    off_main.set_executor(Some(Arc::new(move |request, _budget| {
        let answer = match &request.command {
            ExecCommand::File { file, args } => answer(&format!("{file} {}", args.join(" "))),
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

/// `Answer` of `record/computer.ts`
pub fn answered(answer: &Value) -> Result<ExecOutput, ExecError> {
    let text = |name| answer.get(name).and_then(Value::as_str);
    if let Some(stdout) = text("stdout") {
        return Ok(ExecOutput {
            stdout: stdout.to_owned(),
            stderr: text("stderr").unwrap_or_default().to_owned(),
        });
    }
    let is_missing = answer.get("missing").is_some();
    let how = match answer.get("timedOut") {
        Some(_) => "timeout",
        None if is_missing => "not-started",
        None => "untracked",
    };
    let message = if is_missing {
        "spawn ENOENT"
    } else {
        "Command failed"
    };
    failed(how).map_err(|error| match error {
        ExecError::Failed(failure) => ExecError::Failed(Box::new(ExecFailure {
            message: message.to_owned(),
            ..*failure
        })),
        error => error,
    })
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
        metadata
            .target()
            .starts_with(&env!("CARGO_PKG_NAME").replace('-', "_"))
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
