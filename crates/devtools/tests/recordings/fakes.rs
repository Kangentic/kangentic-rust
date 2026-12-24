//! Stand-ins for what reaches outside.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_browser_driver::{ShotFile, ShotFiles};
use kangentic_devtools::preview::lockfile::Lockfiles;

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
