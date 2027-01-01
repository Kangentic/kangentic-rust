//! The files of a project's artifacts, on this computer ([`local`]) or on the project's host ([`host`]).
//!
//! Each file system holds one folder under `.kangentic/`, and refuses every path outside it.

use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use kangentic_agent_common::Platform;
use kangentic_shared_types::ValueLocation;
use regex::Regex;

use crate::error::{Result, failed};
use crate::outside::Machine;
use kangentic_app_access::PartError;

pub mod host;
pub mod local;
pub mod source_files;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactDirEntry {
    pub name: String,
    pub is_directory: bool,
}

/// Tells a copy to stop: `AbortSignal`.
#[derive(Debug, Clone, Default)]
pub struct CopyStop(Arc<Mutex<Option<PartError>>>);

impl CopyStop {
    /// Stops the copies that were given it. The first reason stays.
    pub fn stop(&self, reason: PartError) {
        crate::lock(&self.0).get_or_insert(reason);
    }

    /// Why the copy has to stop, or `None` while it may go on.
    #[must_use]
    pub fn reason(&self) -> Option<PartError> {
        crate::lock(&self.0).clone()
    }
}

/// Told how many bytes of how many were sent.
pub type CopyProgress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// A file that is taken by its path, so its bytes never pass through the app.
#[derive(Clone)]
pub struct ArtifactCopySource {
    pub place: ValueLocation,
    pub path: String,
    pub size: u64,
    pub stop: Option<CopyStop>,
    pub on_progress: Option<CopyProgress>,
}

impl ArtifactCopySource {
    #[must_use]
    pub const fn new(place: ValueLocation, path: String, size: u64) -> Self {
        Self {
            place,
            path,
            size,
            stop: None,
            on_progress: None,
        }
    }
}

/// An open file. It closes when it is dropped.
#[async_trait]
pub trait ArtifactReadHandle: Send + Sync {
    fn size(&self) -> u64;
    /// `mtimeMs`, or `None` for a file on a host.
    fn modified_ms(&self) -> Option<f64>;
    /// The bytes from `start` on. Fewer than `length` only at the end of the file.
    async fn read(&self, start: u64, length: u64) -> Result<Vec<u8>>;
}

/// One file of a version. `hash` is its SHA-256 in hex, or `None` when nobody has worked it out.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ArtifactFileHash {
    pub path: String,
    pub size: u64,
    pub hash: Option<String>,
}

#[async_trait]
pub trait ArtifactFs: Send + Sync {
    fn location(&self) -> ValueLocation;
    /// The one folder this holds.
    fn root(&self) -> &str;
    fn join(&self, parts: &[&str]) -> String;
    /// `None` for a file that is not there, or that a link leads out of the folder.
    async fn read_file(&self, file_path: &str, max_bytes: u64) -> Result<Option<Vec<u8>>>;
    /// [`ArtifactFs::read_file`] for each path, at most `limit` at once, with the answers in their order.
    async fn read_files(
        &self,
        file_paths: &[String],
        max_bytes: u64,
        limit: usize,
    ) -> Result<Vec<Option<Vec<u8>>>> {
        map_in_batches(file_paths, limit, |path| self.read_file(path, max_bytes)).await
    }
    /// `None` as in [`ArtifactFs::read_file`].
    async fn open_read(&self, file_path: &str) -> Result<Option<Arc<dyn ArtifactReadHandle>>>;
    async fn write_file(&self, file_path: &str, bytes: &[u8]) -> Result<()>;
    /// The size of the copy.
    async fn copy_in(&self, file_path: &str, source: &ArtifactCopySource) -> Result<u64>;
    /// `None` for a folder that is not there.
    async fn list_dir(&self, folder_path: &str) -> Result<Option<Vec<ArtifactDirEntry>>>;
    async fn tree_bytes(&self, folder_path: &str) -> Result<u64>;
    /// Whether [`ArtifactFs::hash_tree`] can be asked. Only a host works the hashes out where the files are.
    fn hashes_trees(&self) -> bool {
        false
    }
    /// `None` for a folder that is not there.
    async fn hash_tree(&self, _folder_path: &str) -> Result<Option<Vec<ArtifactFileHash>>> {
        Ok(None)
    }
    async fn rename_folder(&self, from_path: &str, to_path: &str) -> Result<()>;
    /// One that is not there is fine.
    async fn remove_tree(&self, folder_path: &str) -> Result<()>;
}

/// The name of the folder a save is written to before it takes its place.
pub(crate) fn staging_name(machine: &Machine, base: &str) -> Result<String> {
    let now = machine.now_ms();
    Ok(format!(
        ".{base}.staging-{now:x}-{}",
        machine.random_hex::<5>()?
    ))
}

#[expect(clippy::expect_used, reason = "the pattern is a constant")]
static STAGING_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\.[^\n\r\u{2028}\u{2029}]*\.staging-([0-9a-f]+)-[0-9a-f]+$")
        .expect("a constant pattern")
});

/// How old a staging folder is before it counts as left behind by a quit.
pub const ABANDONED_STAGING_MS: i64 = 24 * 60 * 60 * 1000;

/// Whether a folder is what a save that never ended left, a day ago or more.
#[must_use]
pub fn is_abandoned_staging(name: &str, now_ms: i64) -> bool {
    let Some(made) = STAGING_FOLDER
        .captures(name)
        .and_then(|found| found.get(1))
        .map(|digits| digits.as_str())
    else {
        return false;
    };
    // `parseInt` reads any number of digits. One past an `i64` is far in the future.
    i64::from_str_radix(made, 16).is_ok_and(|made| now_ms - made > ABANDONED_STAGING_MS)
}

/// Runs the work for each item, at most `limit` at once, and gives the answers in the items' order. After a
/// failure no more begin. What runs is waited for, and then the first failure is the answer.
///
/// # Errors
/// The first failure.
pub async fn map_in_batches<Item, Output, Failure, Work>(
    items: impl IntoIterator<Item = Item>,
    limit: usize,
    mut work: impl FnMut(Item) -> Work,
) -> std::result::Result<Vec<Output>, Failure>
where
    Work: Future<Output = std::result::Result<Output, Failure>>,
{
    let mut waiting = items.into_iter().enumerate();
    let mut running = FuturesUnordered::new();
    let mut results = Vec::new();
    let mut failure = None;
    loop {
        while failure.is_none() && running.len() < limit {
            let Some((index, item)) = waiting.next() else {
                break;
            };
            let answer = work(item);
            running.push(async move { (index, answer.await) });
        }
        match running.next().await {
            None => break,
            Some((index, Ok(result))) => results.push((index, result)),
            Some((_, Err(error))) => failure = failure.or(Some(error)),
        }
    }
    if let Some(failure) = failure {
        return Err(failure);
    }
    results.sort_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, result)| result).collect())
}

/// Whether a path is beneath the root, and not the root itself.
#[must_use]
pub fn is_inside_root(platform: Platform, root: &str, candidate: &str) -> bool {
    let relative = platform.relative(root, candidate);
    if relative.is_empty() || platform.is_absolute(&relative) {
        return false;
    }
    relative != ".." && !relative.starts_with(&format!("..{}", platform.separator()))
}

/// `Refused a path outside the artifacts folder: <name>`
#[track_caller]
pub(crate) fn outside_folder(folder: &str, name: &str) -> PartError {
    failed(&format!(
        "Refused a path outside the {folder} folder: {name}"
    ))
}
