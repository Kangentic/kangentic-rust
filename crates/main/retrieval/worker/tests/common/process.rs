//! What a test gives the worker's loop, which runs over real databases in a folder of the test's own.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_retrieval_index::worker::worker_messages::{FromWorkerMessage, ToWorkerMessage};
use kangentic_retrieval_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_retrieval_worker::worker::process::WorkerSetup;
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::RecordedStamps;
use super::agents::World;

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

struct NoPhones;

impl PhoneTranscripts for NoPhones {
    fn window(
        &self,
        _conversation: &ResolvedTaskTranscript,
        _before_index: Option<Number>,
        _limit: Option<Number>,
    ) -> Value {
        unreachable!("no phone is paired")
    }

    fn new_sync(&self) -> Box<dyn PhoneSync> {
        unreachable!("no phone is paired")
    }
}

pub fn paths(folder: &Path) -> AppPaths {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text(&folder.join("data"))),
        app_data: Some(text(&folder.join("settings"))),
        home: text(folder),
    })
    .unwrap()
}

pub fn setup(folder: &Path) -> WorkerSetup {
    WorkerSetup {
        paths: paths(folder),
        agents: World::default().agents(),
        phones: Arc::new(NoPhones),
        off_main: Arc::new(OffMain::new(Arc::new(NoProcesses), Platform::Windows, None)),
        platform: Platform::Windows,
        is_development: true,
        development: None,
    }
}

/// The app's own databases, which are made and brought up to date before the worker opens one.
pub fn owner(folder: &Path) -> Databases {
    Databases::new(
        paths(folder),
        Arc::new(LocalDisk),
        Arc::new(RecordedStamps),
        ProjectAccess::Owner,
    )
}

pub fn init(paths: &AppPaths) -> ToWorkerMessage {
    ToWorkerMessage::Init {
        projects_dir: paths.projects_dir().to_string_lossy().into_owned(),
        app_nap_held: false,
    }
}

pub fn request(id: u64, method: &str, params: Value) -> ToWorkerMessage {
    ToWorkerMessage::Request {
        id,
        method: method.to_owned(),
        params,
    }
}

/// The next message that is no log line, no slow step, no long write and nothing about macOS.
pub async fn next(messages: &mut UnboundedReceiver<FromWorkerMessage>) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), messages.recv());
        let message = message.await.unwrap().unwrap();
        if !matches!(
            message,
            FromWorkerMessage::Log { .. }
                | FromWorkerMessage::SlowSpan { .. }
                | FromWorkerMessage::WriteHold { .. }
                | FromWorkerMessage::AppNapState { .. }
        ) {
            return json!(message);
        }
    }
}
