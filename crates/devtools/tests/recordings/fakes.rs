//! Stand-ins for what reaches outside.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_browser_driver::{
    CommandError, CpuSpeedLimit, DevTools, EventListener, FrameOptions, FrameReply, Host, HostGapMark,
    Machine, Page, PageDriver, Reply, ShotFile, ShotFiles, ShotFolder, Subscription, Surface, WindowState,
};
use kangentic_devtools::preview::lockfile::Lockfiles;
use serde_json::Value;
use tokio::runtime::Handle;

use crate::memory::MemoryFiles;

/// A clock that stands still.
pub struct At(pub i64);

impl Clock for At {
    fn now_ms(&self) -> i64 {
        self.0
    }
}

/// The processes that live, and those another user has. Starts nothing.
#[derive(Default)]
pub struct Living {
    pub own: Vec<u32>,
    pub of_others: Vec<u32>,
    pub asked: Mutex<Vec<u32>>,
}

impl Processes for Living {
    fn spawn(&self, _: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("nothing is started here")
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        let SignalTarget::Process(pid) = target else {
            panic!("a group is never asked for")
        };
        assert_eq!(signal, None);
        self.asked.lock().unwrap().push(pid);
        match pid {
            pid if self.own.contains(&pid) => Ok(()),
            pid if self.of_others.contains(&pid) => Err(SignalError::NotPermitted),
            _ => Err(SignalError::NoSuchProcess),
        }
    }
}

/// The screenshots, in the same files as the rest.
pub struct Shots(pub Arc<MemoryFiles>);

impl ShotFiles for Shots {
    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        self.0.create_directories(&in_memory(folder))
    }

    fn files(&self, _: &Path) -> io::Result<Vec<ShotFile>> {
        Ok(Vec::new())
    }

    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        self.0.write(&in_memory(file), bytes)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        self.0.remove_file(&in_memory(file))
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        self.0.remove_tree(&in_memory(folder))
    }

    fn random(&self) -> [u8; 3] {
        [0; 3]
    }
}

fn in_memory(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub fn lockfiles(files: &Arc<MemoryFiles>, processes: Arc<Living>, now_ms: i64) -> Lockfiles {
    Lockfiles {
        files: Arc::clone(files) as Arc<dyn Files>,
        shots: Arc::new(Shots(Arc::clone(files))),
        processes,
        clock: Arc::new(At(now_ms)),
        platform: Platform::Linux,
    }
}

pub fn memory(files: &BTreeMap<String, String>) -> Arc<MemoryFiles> {
    Arc::new(MemoryFiles::new(files))
}

type Answer = dyn Fn(&str, &Value) -> Result<Value, CommandError> + Send + Sync;

/// A page that answers each command with what the test says, and keeps the commands.
pub struct FakePage {
    answer: Box<Answer>,
    commands: Mutex<Vec<(String, Value)>>,
}

impl FakePage {
    pub fn new(answer: impl Fn(&str, &Value) -> Result<Value, CommandError> + Send + Sync + 'static) -> Self {
        Self {
            answer: Box::new(answer),
            commands: Mutex::default(),
        }
    }

    /// What this command was sent with, each time.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let commands = self.commands.lock().unwrap();
        let sent = commands.iter().filter(|(sent, _)| sent == method);
        sent.map(|(_, params)| params.clone()).collect()
    }
}

impl DevTools for FakePage {
    fn send(&self, _: &str, method: &str, params: Option<Value>) -> Reply {
        let params = params.unwrap_or_default();
        let answer = (self.answer)(method, &params);
        self.commands.lock().unwrap().push((method.to_owned(), params));
        Box::pin(async { answer })
    }

    fn listen(&self, _: EventListener) -> Result<Subscription, CommandError> {
        Ok(Subscription::new(()))
    }
}

impl Surface for FakePage {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: false,
            visible: true,
        })
    }

    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Page for FakePage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        None
    }

    fn zoom_factor(&self) -> f64 {
        1.0
    }

    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }

    fn on_document_commit(&self, _: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

struct FakeMachine;

impl Machine for FakeMachine {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }

    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::None
    }

    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }

    fn shot_folder(&self) -> Option<ShotFolder> {
        None
    }
}

/// The driver of a page, connected to it.
pub fn attached_driver(page: &Arc<FakePage>) -> PageDriver {
    let page = Arc::clone(page) as Arc<dyn Page>;
    let driver = PageDriver::new(page, Arc::new(FakeMachine), Handle::current());
    assert!(driver.attach());
    driver
}
