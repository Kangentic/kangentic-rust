//! The fakes the tests share: a clock, random bytes that count, and a folder in memory.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_app_traits::PartError;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::{
    ArtifactCopySource, ArtifactDirEntry, ArtifactFileHash, ArtifactFs, ArtifactReadHandle,
};
use kangentic_artifacts::outside::Machine;
use kangentic_port_fixtures::Case;
use kangentic_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_shared_types::ValueLocation;
use tokio::task::yield_now;

pub fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.0
    }
}

/// The bytes a recording gets: zeros, and a count at the end.
#[derive(Default)]
pub struct Counting(AtomicU64);

impl RandomSource for Counting {
    fn fill(&self, bytes: &mut [u8]) -> std::result::Result<(), RandomError> {
        let count = (self.0.fetch_add(1, Ordering::SeqCst) + 1).to_be_bytes();
        bytes.fill(0);
        let length = bytes.len().min(6);
        let start = bytes.len() - length;
        bytes[start..].copy_from_slice(&count[8 - length..]);
        Ok(())
    }
}

/// 2026-01-02T03:04:05.678Z, the time the recordings hold.
pub const NOW_MS: i64 = 1_767_323_045_678;

pub fn machine_at(now_ms: i64) -> Machine {
    Machine {
        clock: Arc::new(FixedClock(now_ms)),
        random: Arc::new(Counting::default()),
    }
}

pub fn machine() -> Machine {
    machine_at(NOW_MS)
}

pub fn plain_error(message: &str) -> PartError {
    PartError::Failed(Caught::named("Error", message))
}

pub const ROOT: &str = "/p/.kangentic/artifacts";

/// The folder `record.ts` keeps in memory, with the same rules.
#[derive(Default)]
pub struct MemoryFs {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    fail_at: Mutex<Vec<String>>,
    gone: Mutex<Option<String>>,
    hashes: std::sync::atomic::AtomicBool,
    on_host: std::sync::atomic::AtomicBool,
}

impl MemoryFs {
    /// From now on it says its files are on a host.
    pub fn is_on_host(&self) {
        self.on_host
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on it works hashes out where the files are, as a host does.
    pub fn works_hashes_out(&self) {
        self.hashes.store(true, Ordering::SeqCst);
    }

    pub fn put(&self, path: &str, text: &str) {
        let bytes = text.as_bytes().to_vec();
        self.files.lock().unwrap().insert(path.to_owned(), bytes);
    }

    /// `renameFolder:/v2` makes each rename to a path with that end fail, and `renameFolder:/v2:once` the next one.
    pub fn fail_at(&self, failure: &str) {
        self.fail_at.lock().unwrap().push(failure.to_owned());
    }

    /// From now on a list of this folder finds nothing, as when another program took the folder away a moment ago.
    pub fn takes_away(&self, folder: &str) {
        *self.gone.lock().unwrap() = Some(folder.to_owned());
    }

    pub fn mend(&self) {
        self.fail_at.lock().unwrap().clear();
    }

    pub fn tree(&self) -> BTreeMap<String, String> {
        let files = self.files.lock().unwrap();
        files
            .iter()
            .map(|(path, bytes)| (path.clone(), String::from_utf8_lossy(bytes).into_owned()))
            .collect()
    }

    fn check(&self, call: &str, target: &str) -> Result<()> {
        let mut fail_at = self.fail_at.lock().unwrap();
        let failure = fail_at.iter().position(|failure| {
            let (name, end) = failure.split_once(':').unwrap();
            name == call && target.ends_with(end.trim_end_matches(":once"))
        });
        let Some(failure) = failure else {
            return Ok(());
        };
        if fail_at[failure].ends_with(":once") {
            fail_at.remove(failure);
        }
        Err(plain_error(&format!("no {call}")))
    }

    fn beneath(&self, folder: &str) -> Vec<String> {
        let files = self.files.lock().unwrap();
        let inside = format!("{folder}/");
        files
            .keys()
            .filter(|path| path.starts_with(&inside))
            .cloned()
            .collect()
    }

    fn bytes_of(&self, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(path).cloned()
    }
}

struct MemoryHandle(Vec<u8>);

#[async_trait]
impl ArtifactReadHandle for MemoryHandle {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn modified_ms(&self) -> Option<f64> {
        Some(1.0)
    }

    async fn read(&self, start: u64, length: u64) -> Result<Vec<u8>> {
        let start = usize::try_from(start).unwrap();
        let length = usize::try_from(length).unwrap();
        Ok(self.0.iter().skip(start).take(length).copied().collect())
    }
}

#[async_trait]
impl ArtifactFs for MemoryFs {
    fn location(&self) -> ValueLocation {
        if self.on_host.load(std::sync::atomic::Ordering::SeqCst) {
            return ValueLocation::Host;
        }
        ValueLocation::Local
    }

    fn root(&self) -> &str {
        ROOT
    }

    fn join(&self, parts: &[&str]) -> String {
        Platform::Linux.join(parts)
    }

    async fn read_file(&self, file_path: &str, max_bytes: u64) -> Result<Option<Vec<u8>>> {
        yield_now().await;
        self.check("readFile", file_path)?;
        let bytes = self.bytes_of(file_path);
        if bytes
            .as_ref()
            .is_some_and(|bytes| bytes.len() as u64 > max_bytes)
        {
            return Err(plain_error("too large"));
        }
        Ok(bytes)
    }

    async fn open_read(&self, file_path: &str) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        yield_now().await;
        let bytes = self.bytes_of(file_path);
        Ok(bytes.map(|bytes| Arc::new(MemoryHandle(bytes)) as Arc<dyn ArtifactReadHandle>))
    }

    async fn write_file(&self, file_path: &str, bytes: &[u8]) -> Result<()> {
        yield_now().await;
        self.check("writeFile", file_path)?;
        self.files
            .lock()
            .unwrap()
            .insert(file_path.to_owned(), bytes.to_vec());
        Ok(())
    }

    async fn copy_in(&self, file_path: &str, source: &ArtifactCopySource) -> Result<u64> {
        yield_now().await;
        self.check("copyIn", file_path)?;
        self.put(file_path, &format!("copy of {}", source.path));
        Ok(source.size)
    }

    async fn list_dir(&self, folder_path: &str) -> Result<Option<Vec<ArtifactDirEntry>>> {
        yield_now().await;
        if self.gone.lock().unwrap().as_deref() == Some(folder_path) {
            return Ok(None);
        }
        let found: BTreeSet<(String, bool)> = self
            .beneath(folder_path)
            .iter()
            .map(|path| {
                let rest = &path[folder_path.len() + 1..];
                rest.split_once('/').map_or_else(
                    || (rest.to_owned(), false),
                    |(name, _)| (name.to_owned(), true),
                )
            })
            .collect();
        let entries = found
            .into_iter()
            .map(|(name, is_directory)| ArtifactDirEntry { name, is_directory });
        let entries: Vec<_> = entries.collect();
        Ok((!entries.is_empty()).then_some(entries))
    }

    async fn tree_bytes(&self, folder_path: &str) -> Result<u64> {
        yield_now().await;
        let inside = self.beneath(folder_path);
        Ok(inside
            .iter()
            .map(|path| self.bytes_of(path).unwrap().len() as u64)
            .sum())
    }

    fn hashes_trees(&self) -> bool {
        self.hashes.load(Ordering::SeqCst)
    }

    async fn hash_tree(&self, folder_path: &str) -> Result<Option<Vec<ArtifactFileHash>>> {
        yield_now().await;
        let listed: Vec<ArtifactFileHash> = self
            .beneath(folder_path)
            .iter()
            .map(|path| {
                let bytes = self.bytes_of(path).unwrap();
                ArtifactFileHash {
                    path: path[folder_path.len() + 1..].to_owned(),
                    size: bytes.len() as u64,
                    hash: Some(format!("hash of {}", String::from_utf8_lossy(&bytes))),
                }
            })
            .collect();
        Ok((!listed.is_empty()).then_some(listed))
    }

    async fn rename_folder(&self, from_path: &str, to_path: &str) -> Result<()> {
        yield_now().await;
        self.check("renameFolder", to_path)?;
        for path in self.beneath(from_path) {
            let mut files = self.files.lock().unwrap();
            let bytes = files.remove(&path).unwrap();
            files.insert(format!("{to_path}{}", &path[from_path.len()..]), bytes);
        }
        Ok(())
    }

    async fn remove_tree(&self, folder_path: &str) -> Result<()> {
        yield_now().await;
        self.check("removeTree", folder_path)?;
        for path in self.beneath(folder_path) {
            self.files.lock().unwrap().remove(&path);
        }
        Ok(())
    }
}
