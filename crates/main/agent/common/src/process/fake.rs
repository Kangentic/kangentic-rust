//! Processes that only exist in a test.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::{self, UnboundedSender};

use super::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions,
};
use crate::lock;

/// What was asked of a [`FakeChild`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    Write(String),
    EndStdin,
    Kill(Signal),
    StopTree(CliStopMode),
}

/// A child a test plays.
pub(crate) struct FakeChild {
    pub command: String,
    pub args: Vec<String>,
    pub options: SpawnOptions,
    pid: Option<u32>,
    hosted: bool,
    status: Mutex<ExitStatus>,
    asked: Mutex<Vec<Asked>>,
    events: UnboundedSender<ChildEvent>,
}

impl FakeChild {
    pub fn start(
        command: &str,
        args: &[String],
        options: &SpawnOptions,
        pid: Option<u32>,
        hosted: bool,
    ) -> (Arc<Self>, Child) {
        let (events, receiver) = mpsc::unbounded_channel();
        let fake = Arc::new(Self {
            command: command.to_owned(),
            args: args.to_vec(),
            options: options.clone(),
            pid,
            hosted,
            status: Mutex::default(),
            asked: Mutex::default(),
            events,
        });
        let child = Child {
            handle: fake.clone(),
            events: receiver,
        };
        (fake, child)
    }

    pub fn tell(&self, event: ChildEvent) {
        if let ChildEvent::Exit(status) = &event {
            *lock(&self.status) = status.clone();
        }
        let _ = self.events.send(event);
    }

    pub fn prints(&self, text: &str) {
        self.tell(ChildEvent::Stdout(text.as_bytes().to_vec()));
    }

    pub fn complains(&self, text: &str) {
        self.tell(ChildEvent::Stderr(text.as_bytes().to_vec()));
    }

    /// `exit` and then `close`.
    pub fn exits(&self, code: i64) {
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        self.tell(ChildEvent::Exit(status.clone()));
        self.tell(ChildEvent::Close(status));
    }

    pub fn asked(&self) -> Vec<Asked> {
        lock(&self.asked).clone()
    }
}

impl ChildHandle for FakeChild {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn exit_status(&self) -> ExitStatus {
        lock(&self.status).clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        lock(&self.asked).push(Asked::Write(String::from_utf8_lossy(chunk).into_owned()));
    }

    fn end_stdin(&self) {
        lock(&self.asked).push(Asked::EndStdin);
    }

    fn kill(&self, signal: Signal) -> bool {
        lock(&self.asked).push(Asked::Kill(signal));
        true
    }

    fn is_hosted(&self) -> bool {
        self.hosted
    }

    fn stop_tree(&self, mode: CliStopMode) {
        lock(&self.asked).push(Asked::StopTree(mode));
    }
}

/// Hands out a [`FakeChild`] for each start, numbered from 4321, and notes each signal.
#[derive(Default)]
pub(crate) struct FakeProcesses {
    started: Mutex<Vec<Arc<FakeChild>>>,
    signals: Mutex<Vec<(SignalTarget, Option<Signal>)>>,
    gone: Mutex<HashSet<u32>>,
}

impl FakeProcesses {
    pub fn started(&self) -> Vec<Arc<FakeChild>> {
        lock(&self.started).clone()
    }

    /// The newest child.
    pub fn last(&self) -> Arc<FakeChild> {
        self.started().pop().unwrap()
    }

    /// Every start as one line.
    pub fn lines(&self) -> Vec<String> {
        self.started()
            .iter()
            .map(|child| {
                [std::slice::from_ref(&child.command), child.args.as_slice()]
                    .concat()
                    .join(" ")
            })
            .collect()
    }

    pub fn signals(&self) -> Vec<(SignalTarget, Option<Signal>)> {
        lock(&self.signals).clone()
    }

    /// No signal reaches this process or group any more.
    pub fn is_gone(&self, pid: u32) {
        lock(&self.gone).insert(pid);
    }
}

impl Processes for FakeProcesses {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let mut started = lock(&self.started);
        let pid = 4321 + u32::try_from(started.len()).unwrap();
        let (fake, child) = FakeChild::start(command, args, options, Some(pid), false);
        started.push(fake);
        child
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        lock(&self.signals).push((target, signal));
        let (SignalTarget::Process(pid) | SignalTarget::Group(pid)) = target;
        if lock(&self.gone).contains(&pid) {
            return Err(SignalError::NoSuchProcess);
        }
        Ok(())
    }
}
