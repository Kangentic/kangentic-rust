//! Scripts for the tests, none of which runs.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_boards_import_script::{
    HostCommand, HostCommandResult, HostCommands, HostFolder, LocalScripts, ScriptEvent,
    ScriptHosts, ScriptInvocation, ScriptProcess,
};
use kangentic_boards_shared::error::BoardError;

/// A script that does these things, one after the other, and then nothing.
struct FakeProcess {
    events: VecDeque<ScriptEvent>,
    stopped: Arc<Mutex<u32>>,
}

#[async_trait]
impl ScriptProcess for FakeProcess {
    async fn next(&mut self) -> ScriptEvent {
        match self.events.pop_front() {
            Some(event) => event,
            None => std::future::pending().await,
        }
    }

    fn stop_tree(&mut self) {
        *self.stopped.lock().unwrap() += 1;
    }
}

/// Runs of scripts, here and on a host, with what each does.
#[derive(Default)]
pub(crate) struct FakeScripts {
    pub(crate) runs: Mutex<VecDeque<Vec<ScriptEvent>>>,
    pub(crate) started: Mutex<Vec<(ScriptInvocation, String)>>,
    pub(crate) stopped: Arc<Mutex<u32>>,
    pub(crate) is_remote: bool,
    pub(crate) is_offline: bool,
    pub(crate) answers: Mutex<VecDeque<Result<HostCommandResult, BoardError>>>,
    pub(crate) commands: Arc<Mutex<Vec<HostCommand>>>,
}

#[async_trait]
impl LocalScripts for FakeScripts {
    async fn shell(&self) -> Result<String, BoardError> {
        Ok("/bin/zsh".to_owned())
    }

    fn invocation(&self, shell: &str, script: &str) -> ScriptInvocation {
        ScriptInvocation {
            program: shell.to_owned(),
            arguments: vec!["-c".to_owned(), script.to_owned()],
            windows_verbatim_arguments: false,
        }
    }

    fn start(&self, invocation: ScriptInvocation, folder: &str) -> Box<dyn ScriptProcess> {
        self.started
            .lock()
            .unwrap()
            .push((invocation, folder.to_owned()));
        let events = self.runs.lock().unwrap().pop_front().unwrap();
        Box::new(FakeProcess {
            events: events.into(),
            stopped: self.stopped.clone(),
        })
    }
}

struct FakeHost(
    Mutex<Option<Result<HostCommandResult, BoardError>>>,
    Arc<Mutex<Vec<HostCommand>>>,
);

#[async_trait]
impl HostCommands for FakeHost {
    async fn run(&self, command: HostCommand) -> Result<HostCommandResult, BoardError> {
        self.1.lock().unwrap().push(command);
        self.0.lock().unwrap().take().unwrap()
    }
}

impl ScriptHosts for FakeScripts {
    fn host_of(&self, project_path: &str) -> Option<HostFolder> {
        self.is_remote.then(|| HostFolder {
            host_id: "host-1".to_owned(),
            folder: format!("/remote{project_path}"),
        })
    }

    fn access(&self, _host_id: &str) -> Option<Arc<dyn HostCommands>> {
        if self.is_offline {
            return None;
        }
        let answer = self.answers.lock().unwrap().pop_front();
        Some(Arc::new(FakeHost(
            Mutex::new(answer),
            self.commands.clone(),
        )))
    }
}
