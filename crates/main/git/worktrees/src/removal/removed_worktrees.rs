//! `removed-worktrees.ts`: worktrees that were set aside, and the one that deletes them in the background.
//!
//! A removal renames the worktree into `.kangentic/removed-worktrees/`, which is over at once. The delete goes
//! in small batches and waits between two of them while a Post-Worktree Script runs, so it does not take the
//! disk from an install. Nothing is kept of it but the folder. The next open of the project goes on with it.
//!
//! [`Worktrees::delete_tree_without_following_links`] never enters a link. What a link in a removed worktree
//! names can be the live code of a task that came back. An entry that will not go keeps only itself and the folders
//! around it. All else is deleted first.

use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, join_all};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_mobile_bridge_relay::uploads::sweep::{DeletingTree, SweepOutside, TreeDeletion};
use kangentic_shared_types::ProjectFolderLeft;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use crate::create::worktree_creation_registry::path_key;
use crate::disk::{DiskError, DiskResult, WorktreeDisk};
use crate::error::WorktreeError;
use crate::removal::link_check::is_link_entry;
use crate::removal::refused_copies::{
    FolderLeftListener, Refusal, RefusedCopies, SECOND_LOOK_AFTER,
};
use crate::removal::removal_block::{RemovalBlock, blocked_path_inside, is_access_refusal};
use crate::worktrees::{Worktrees, lock, random_hex};

/// `REMOVED_WORKTREES_FOLDER`
pub const REMOVED_WORKTREES_FOLDER: &str = "removed-worktrees";

/// Entries that go together between two looks at whether to go on.
const DELETE_BATCH_SIZE: usize = 8;

const TRANSIENT_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
];

/// How many entries of one tree may use up their retries before each other one gets a single try. Else a folder of a
/// thousand held files would take 700 ms for each. The entries of a batch go together, so the last one can be passed by
/// seven.
const MAX_LASTING_FAILURES_RETRIED: usize = 3;

/// 2026-01-01. A name with an older "time" has a word there.
const EARLIEST_ASIDE_TIME_MS: i64 = 1_767_225_600_000;

/// `removedWorktreesRootFor(projectPath)`
#[must_use]
pub fn removed_worktrees_root_for(project_path: &str, platform: Platform) -> String {
    platform.join(&[project_path, ".kangentic", REMOVED_WORKTREES_FOLDER])
}

/// `assertRemovedWorktreeEntry(projectPath, entryPath)`
///
/// # Errors
/// When the path is not right in the folder for removed worktrees.
pub fn assert_removed_worktree_entry(
    project_path: &str,
    entry_path: &str,
    platform: Platform,
) -> Result<(), WorktreeError> {
    let root = platform.resolve(&[&removed_worktrees_root_for(project_path, platform)]);
    let relative = platform.relative(&root, &platform.resolve(&[entry_path]));
    let is_direct_child = !relative.is_empty()
        && relative != ".."
        && !platform.is_absolute(&relative)
        && !relative.contains(platform.separator())
        && !relative.contains('/');
    if is_direct_child {
        Ok(())
    } else {
        let message =
            format!("Refusing to delete {entry_path}: it is not a direct child of {root}.");
        Err(WorktreeError::plain(message))
    }
}

/// `value.toString(36)`
fn in_base_36(value: i64) -> String {
    let mut rest = value.unsigned_abs();
    let mut digits = Vec::new();
    loop {
        digits.extend(
            u32::try_from(rest % 36)
                .ok()
                .and_then(|digit| char::from_digit(digit, 36)),
        );
        rest /= 36;
        if rest == 0 {
            return digits.iter().rev().collect();
        }
    }
}

/// `asideTimeOf(name)`: when a folder with this name was set aside, or `None` for a name this did not make.
#[must_use]
pub fn aside_time_of(name: &str) -> Option<i64> {
    let (rest, random) = name.rsplit_once('-')?;
    let (_, time) = rest.rsplit_once('-')?;
    let is_random = random.len() == 6
        && random
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    let is_time = !time.is_empty()
        && time
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase());
    if !is_random || !is_time {
        return None;
    }
    // A number too large for this is in the far future, and so is what it becomes.
    let moved_at = i64::from_str_radix(time, 36).unwrap_or(i64::MAX);
    (moved_at >= EARLIEST_ASIDE_TIME_MS).then_some(moved_at)
}

/// Whether an entry is the folder a delete was asked for, or something in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    Root,
    Inside,
}

type Remove = fn(&dyn WorktreeDisk, Platform, &str) -> DiskResult<()>;

fn remove_directory(disk: &dyn WorktreeDisk, _platform: Platform, path: &str) -> DiskResult<()> {
    disk.rmdir(path)
}

/// Removes the link itself.
fn remove_link(disk: &dyn WorktreeDisk, platform: Platform, path: &str) -> DiskResult<()> {
    match disk.unlink_path(path) {
        Err(error) if platform.is_windows() && error.is("EPERM") => disk.rmdir(path),
        result => result,
    }
}

/// Windows removes no file that is read-only.
fn remove_file(disk: &dyn WorktreeDisk, platform: Platform, path: &str) -> DiskResult<()> {
    match disk.unlink_path(path) {
        Err(error) if platform.is_windows() && error.is("EPERM") => {
            disk.chmod(path, 0o666)?;
            disk.unlink_path(path)
        }
        result => result,
    }
}

/// Removes an entry. In a folder that may not be written, on macOS and Linux, it makes the folder writable
/// once. Never for the root, whose folder is the user's own.
fn with_writable_parent(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    path: &str,
    position: Position,
    remove: Remove,
) -> DiskResult<()> {
    match remove(disk, platform, path) {
        Err(error)
            if position == Position::Inside
                && !platform.is_windows()
                && matches!(error.code(), "EACCES" | "EPERM") =>
        {
            disk.chmod(&platform.dirname(path), 0o700)?;
            remove(disk, platform, path)
        }
        result => result,
    }
}

/// How an entry goes, or `None` for a folder, which has to be emptied first.
fn way_to_remove(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    path: &str,
) -> DiskResult<Option<Remove>> {
    let stat = disk.lstat(path)?;
    let is_directory = stat.kind == EntryKind::Directory;
    Ok(if is_link_entry(disk, platform, path, &stat)? {
        // `lstat` may call a junction a folder. This takes the junction, and leaves what it points at.
        Some(if is_directory {
            remove_directory
        } else {
            remove_link
        })
    } else if is_directory {
        None
    } else {
        Some(remove_file)
    })
}

/// What a delete asks and tells on its way.
pub(crate) trait DeletionWatch: Send + Sync {
    /// False stops before the next batch.
    fn before_batch(&self) -> BoxFuture<'_, bool>;

    fn on_removed(&self) {}

    /// Told the code of each entry that stays, not only of the one the delete fails with.
    fn on_kept(&self, _code: &str) {}
}

/// Passes all on, and notes whether an entry answered `EACCES`, which is what an access rule of macOS gives.
struct NotingRules<'a> {
    watch: &'a dyn DeletionWatch,
    is_denied: AtomicBool,
}

impl DeletionWatch for NotingRules<'_> {
    fn before_batch(&self) -> BoxFuture<'_, bool> {
        self.watch.before_batch()
    }

    fn on_removed(&self) {
        self.watch.on_removed();
    }

    fn on_kept(&self, code: &str) {
        self.is_denied.fetch_or(code == "EACCES", Ordering::Relaxed);
    }
}

/// Goes on until this says so.
pub(crate) struct While<Goes>(pub Goes);

impl<Goes: Fn() -> bool + Send + Sync> DeletionWatch for While<Goes> {
    fn before_batch(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { (self.0)() })
    }
}

/// The delete of one tree: what it asks, and what it could not remove so far.
struct Walk<'a> {
    watch: &'a dyn DeletionWatch,
    failure: Mutex<Option<DiskError>>,
    /// The entries that failed through every retry.
    lasting_failures: AtomicUsize,
}

impl Walk<'_> {
    /// `recordFailure`: notes an entry that stays, and the rest still goes. The first one that is refused counts, or else
    /// the first. A program lets go of what it holds, and a refusal does not end by itself.
    fn record(&self, error: DiskError) {
        self.watch.on_kept(error.code());
        let mut failure = lock(&self.failure);
        let counts_more = failure.as_ref().is_none_or(|known| {
            !is_access_refusal(known.code()) && is_access_refusal(error.code())
        });
        if counts_more {
            *failure = Some(error);
        }
    }

    /// The waits before each further try of an entry.
    fn retry_delays(&self) -> &'static [Duration] {
        if self.lasting_failures.load(Ordering::Relaxed) >= MAX_LASTING_FAILURES_RETRIED {
            &[]
        } else {
            &TRANSIENT_RETRY_DELAYS
        }
    }
}

/// What came of emptying a folder.
enum Emptied {
    Whole,
    /// Something in it would not go.
    Partly,
    Stopped,
}

/// `RemovedWorktreeDeletionPhase`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Deleting,
    WaitingForInitScript,
}

struct Progress {
    phase: Phase,
    removed_entries: usize,
    /// More was set aside meanwhile, so the folder has to be listed again.
    rerun: bool,
    /// What would not go. A rerun does not walk it again. The next open of the project does, and so does a second look,
    /// which clears this.
    failed: HashSet<String>,
}

/// The delete that runs for one project.
struct Drain {
    project_path: String,
    progress: Mutex<Progress>,
    stop: CancellationToken,
    done: CancellationToken,
}

/// The deletes of every project. They and the second looks are under one lock, so that no second look starts a delete
/// while the project is told to stop.
#[derive(Default)]
pub(crate) struct Drains {
    running: Mutex<RunningDrains>,
    left_listener: Mutex<Option<FolderLeftListener>>,
}

#[derive(Default)]
struct RunningDrains {
    by_project: HashMap<String, Arc<Drain>>,
    refused: RefusedCopies,
}

impl RunningDrains {
    fn forget(&mut self, key: &str, drain: &Arc<Drain>) {
        if self
            .by_project
            .get(key)
            .is_some_and(|known| Arc::ptr_eq(known, drain))
        {
            self.by_project.remove(key);
        }
    }
}

/// A drain while it runs. However it ends, whoever waits for it hears of it.
struct RunningDrain {
    worktrees: Worktrees,
    key: String,
    drain: Arc<Drain>,
}

impl Drop for RunningDrain {
    fn drop(&mut self) {
        lock(&self.drain.progress).phase = Phase::Idle;
        lock(&self.worktrees.drains().running).forget(&self.key, &self.drain);
        self.drain.done.cancel();
    }
}

impl RunningDrain {
    fn should_stop(&self) -> bool {
        self.drain.stop.is_cancelled() || self.worktrees.is_shutting_down()
    }

    async fn run(&self) {
        let platform = self.worktrees.platform();
        let root = removed_worktrees_root_for(&self.drain.project_path, platform);
        loop {
            lock(&self.drain.progress).rerun = false;
            for name in self.worktrees.list_removed_worktrees(&root).await {
                if self.should_stop() {
                    return;
                }
                let has_failed = lock(&self.drain.progress).failed.contains(&name);
                if !has_failed {
                    self.delete(&root, &name).await;
                }
            }
            if self.should_stop() {
                return;
            }
            // A schedule holds the same lock. So it is seen here, or it finds no drain and starts one.
            let mut drains = lock(&self.worktrees.drains().running);
            if !lock(&self.drain.progress).rerun {
                drains.forget(&self.key, &self.drain);
                return;
            }
        }
    }

    /// `deleteOneEntry(drain, entryPath, name)`
    async fn delete(&self, root: &str, name: &str) {
        let platform = self.worktrees.platform();
        let entry_path = platform.join(&[root, name]);
        let started_at = self.worktrees.now_ms();
        let removed_before = lock(&self.drain.progress).removed_entries;
        let watch = DrainWatch {
            running: self,
            name,
            waited_ms: AtomicI64::new(0),
        };
        let project_path = &self.drain.project_path;
        let deletion = self
            .worktrees
            .delete_removed_worktree(project_path, &entry_path, &watch);
        // A panic ends the delete of this copy, never of the ones after it. The hook for panics has reported it.
        let outcome = AssertUnwindSafe(deletion)
            .catch_unwind()
            .await
            .unwrap_or_else(|_| Err(WorktreeError::plain("The delete ended in a panic")));
        match &outcome {
            Ok(TreeDeletion::Deleted) => {
                let mut drains = lock(&self.worktrees.drains().running);
                drains.refused.forget(&entry_path);
                drop(drains);
                tracing::info!(
                    "[REMOVED-WORKTREES] Deleted {name}: {} entries in {}ms (waited {}ms for init scripts)",
                    lock(&self.drain.progress).removed_entries - removed_before,
                    self.worktrees.now_ms() - started_at,
                    watch.waited_ms.load(Ordering::Relaxed)
                );
            }
            Ok(TreeDeletion::Stopped) => {}
            Err(error) => {
                lock(&self.drain.progress).failed.insert(name.to_owned());
                tracing::warn!(
                    "[REMOVED-WORKTREES] Could not delete {name} (code={}), will try again later: {error}",
                    error.disk_code()
                );
                self.note_refused_copy(&entry_path, name, error).await;
            }
        }
    }

    /// `noteRefusedCopy`: plans a second look at a copy that access is refused to, and after that one reports it and
    /// tells the user, once. A copy of an earlier run is tried again in silence: the user was told then, or not at all.
    async fn note_refused_copy(&self, entry_path: &str, name: &str, error: &WorktreeError) {
        let worktrees = &self.worktrees;
        if aside_time_of(name).is_none_or(|set_aside| set_aside < worktrees.started_at()) {
            return;
        }
        let blocked_by = worktrees.removal_block_of(error).await;
        if matches!(blocked_by, RemovalBlock::Held | RemovalBlock::Other) {
            return;
        }
        let blocked_path = blocked_path_inside(entry_path, error, worktrees.platform());
        {
            let mut drains = lock(&worktrees.drains().running);
            if self.should_stop() {
                return;
            }
            let now = worktrees.now_ms();
            match drains.refused.note(entry_path, blocked_path.clone(), now) {
                Refusal::Lasting => {}
                Refusal::Told => return,
                Refusal::TooEarly => {
                    worktrees.plan_second_look(&mut drains, &self.key, &self.drain.project_path);
                    return;
                }
            }
        }
        let is_reported = crate::error::report(
            worktrees.git().worktree_reporter(),
            error,
            &[("stage", "removed_drain")],
            &[("blocked_by", blocked_by.as_str())],
            ReportLevel::Error,
        );
        let listener = lock(&worktrees.drains().left_listener).clone();
        if let Some(listener) = listener {
            listener(ProjectFolderLeft {
                path: entry_path.to_owned(),
                reported: is_reported,
                blocked_path,
            });
        }
    }
}

struct DrainWatch<'a> {
    running: &'a RunningDrain,
    name: &'a str,
    waited_ms: AtomicI64,
}

impl DeletionWatch for DrainWatch<'_> {
    fn before_batch(&self) -> BoxFuture<'_, bool> {
        Box::pin(async {
            let RunningDrain {
                worktrees, drain, ..
            } = self.running;
            if self.running.should_stop() {
                return false;
            }
            if worktrees.is_any_init_script_running() {
                lock(&drain.progress).phase = Phase::WaitingForInitScript;
                let started_at = worktrees.now_ms();
                tracing::info!(
                    "[REMOVED-WORKTREES] Waiting for init scripts to finish before deleting more of {}",
                    self.name
                );
                // One can start the moment the last one ends.
                while worktrees.is_any_init_script_running() && !self.running.should_stop() {
                    tokio::select! {
                        () = worktrees.when_no_init_script_runs() => {}
                        () = drain.stop.cancelled() => {}
                    }
                }
                self.waited_ms
                    .fetch_add(worktrees.now_ms() - started_at, Ordering::Relaxed);
                lock(&drain.progress).phase = Phase::Deleting;
            }
            !self.running.should_stop()
        })
    }

    fn on_removed(&self) {
        lock(&self.running.drain.progress).removed_entries += 1;
    }
}

impl Worktrees {
    /// `moveIntoFolderWithUniqueName(root, sourcePath)`. When it fails, nothing moved.
    pub(crate) async fn move_into_folder_with_unique_name(
        &self,
        root: &str,
        source_path: &str,
    ) -> DiskResult<String> {
        let platform = self.platform();
        let name = platform.basename(source_path);
        let unique_name = format!("{name}-{}-{}", in_base_36(self.now_ms()), random_hex(6));
        let destination = platform.join(&[root, &unique_name]);
        let folder = root.to_owned();
        self.on_disk(move |disk| disk.mkdir_all(&folder)).await?;
        let moves = &self.parts().directory_moves;
        moves.rename_with_retry(source_path, &destination).await?;
        Ok(destination)
    }

    /// `moveIntoRemovedWorktrees(projectPath, worktreePath)`: where it is now, or `None` when something holds
    /// it, or the folder is on another volume. Then nothing moved.
    pub async fn move_into_removed_worktrees(
        &self,
        project_path: &str,
        worktree_path: &str,
    ) -> Option<String> {
        let root = removed_worktrees_root_for(project_path, self.platform());
        self.move_into_folder_with_unique_name(&root, worktree_path)
            .await
            .inspect_err(|error| {
                tracing::warn!(
                    "[REMOVED-WORKTREES] Could not move {worktree_path} aside (code={}): {error}",
                    error.code()
                );
            })
            .ok()
    }

    /// Removes one entry, again while another program holds it for a moment. One that is gone is removed.
    async fn remove_entry(
        &self,
        walk: &Walk<'_>,
        path: &str,
        position: Position,
        remove: Remove,
    ) -> DiskResult<()> {
        let platform = self.platform();
        let mut delays = walk.retry_delays().iter();
        loop {
            let target = path.to_owned();
            let removed = self
                .on_disk(move |disk| {
                    with_writable_parent(disk, platform, &target, position, remove)
                })
                .await;
            let error = match removed {
                Err(error) if !error.is("ENOENT") => error,
                _ => return Ok(()),
            };
            if !self.parts().directory_moves.is_transient(error.code()) {
                return Err(error);
            }
            match delays.next() {
                Some(delay) => sleep(*delay).await,
                None => {
                    walk.lasting_failures.fetch_add(1, Ordering::Relaxed);
                    return Err(error);
                }
            }
        }
    }

    /// `removeUnlessDirectory(entryPath, position)`: whether it was removed. A folder is not.
    async fn remove_unless_directory(
        &self,
        walk: &Walk<'_>,
        path: &str,
        position: Position,
    ) -> DiskResult<bool> {
        let platform = self.platform();
        let target = path.to_owned();
        let way = self
            .on_disk(move |disk| way_to_remove(disk, platform, &target))
            .await;
        match way {
            Ok(None) => Ok(false),
            Ok(Some(remove)) => self
                .remove_entry(walk, path, position, remove)
                .await
                .map(|()| true),
            Err(error) if error.is("ENOENT") => Ok(true),
            // Nobody can tell whether it is a link, so it stays.
            Err(error) => Err(error),
        }
    }

    /// Deletes an entry of a folder. One that is a folder itself stays, and its path comes back.
    async fn delete_or_give_back(
        &self,
        walk: &Walk<'_>,
        path: String,
    ) -> DiskResult<Option<String>> {
        if !self
            .remove_unless_directory(walk, &path, Position::Inside)
            .await?
        {
            return Ok(Some(path));
        }
        walk.watch.on_removed();
        Ok(None)
    }

    /// `deleteDirectoryContents(directoryPath, walk)`. An entry that will not go is noted, and the rest still goes.
    fn delete_contents<'a>(&'a self, walk: &'a Walk<'_>, folder: String) -> BoxFuture<'a, Emptied> {
        Box::pin(async move {
            let platform = self.platform();
            let path = folder.clone();
            let names = match self
                .on_disk(move |disk| disk.readdir(&path, platform))
                .await
            {
                Ok(names) => names,
                Err(error) if error.is("ENOENT") => return Emptied::Whole,
                Err(error) => {
                    walk.record(error);
                    return Emptied::Partly;
                }
            };
            let mut emptied = Emptied::Whole;
            for batch in names.chunks(DELETE_BATCH_SIZE) {
                if !walk.watch.before_batch().await {
                    return Emptied::Stopped;
                }
                // Each one is waited for, so nothing of the batch still runs when this stops.
                let entries = batch.iter().map(|name| platform.join(&[&folder, name]));
                let outcomes = join_all(entries.map(|path| self.delete_or_give_back(walk, path)));
                let mut folders = Vec::new();
                for outcome in outcomes.await {
                    match outcome {
                        Ok(folder) => folders.extend(folder),
                        Err(error) => {
                            walk.record(error);
                            emptied = Emptied::Partly;
                        }
                    }
                }
                for folder in folders {
                    match self.delete_contents(walk, folder.clone()).await {
                        Emptied::Stopped => return Emptied::Stopped,
                        // It cannot go while something is in it, so nothing spends its retries on that.
                        Emptied::Partly => emptied = Emptied::Partly,
                        Emptied::Whole => {
                            let removed = self
                                .remove_entry(walk, &folder, Position::Inside, remove_directory)
                                .await;
                            match removed {
                                Ok(()) => walk.watch.on_removed(),
                                Err(error) => {
                                    walk.record(error);
                                    emptied = Emptied::Partly;
                                }
                            }
                        }
                    }
                }
            }
            emptied
        })
    }

    /// `deleteTreeWithoutFollowingLinks(rootPath, deletion)`: a folder and all in it. A link goes as a link.
    ///
    /// What will not go keeps only itself and the folders around it. Then this fails with the error of one such entry,
    /// which names it: the first one that is refused, or else the first.
    pub(crate) async fn delete_tree_without_following_links(
        &self,
        root: &str,
        watch: &dyn DeletionWatch,
    ) -> DiskResult<TreeDeletion> {
        let walk = Walk {
            watch,
            failure: Mutex::default(),
            lasting_failures: AtomicUsize::new(0),
        };
        if self
            .remove_unless_directory(&walk, root, Position::Root)
            .await?
        {
            return Ok(TreeDeletion::Deleted);
        }
        if matches!(
            self.delete_contents(&walk, root.to_owned()).await,
            Emptied::Stopped
        ) {
            return Ok(TreeDeletion::Stopped);
        }
        let failure = lock(&walk.failure).take();
        if let Some(error) = failure {
            return Err(error);
        }
        self.remove_entry(&walk, root, Position::Root, remove_directory)
            .await?;
        Ok(TreeDeletion::Deleted)
    }

    /// Deletes one folder that was set aside in this project, and refuses any other path.
    async fn delete_removed_worktree(
        &self,
        project_path: &str,
        entry_path: &str,
        watch: &dyn DeletionWatch,
    ) -> Result<TreeDeletion, WorktreeError> {
        assert_removed_worktree_entry(project_path, entry_path, self.platform())?;
        let noting = NotingRules {
            watch,
            is_denied: AtomicBool::new(false),
        };
        let first = self
            .delete_tree_without_following_links(entry_path, &noting)
            .await;
        let error = match first {
            Ok(deletion) => return Ok(deletion),
            Err(error) => error,
        };
        // A refusal to remove the folder itself ends the delete, so it is in the error alone.
        noting.on_kept(error.code());
        // The error may be the `EPERM` of another entry.
        let may_be_a_rule = self.platform() == Platform::MacOs
            && noting.is_denied.load(Ordering::Relaxed)
            && is_access_refusal(error.code());
        if !may_be_a_rule {
            return Err(error.into());
        }
        if !watch.before_batch().await {
            return Ok(TreeDeletion::Stopped);
        }
        let is_cleared = self.clear_access_rules(entry_path).await;
        let again = self.delete_tree_without_following_links(entry_path, watch);
        Ok(again.await.map_err(|error| DiskError {
            is_after_rules_cleared: is_cleared,
            ..error
        })?)
    }

    /// `setRemovedWorktreeLeftListener(listener)`: told of a worktree that was set aside in this run and stays on the
    /// disk, once.
    pub fn set_removed_worktree_left_listener(&self, listener: Option<FolderLeftListener>) {
        *lock(&self.drains().left_listener) = listener;
    }

    /// `scheduleConfirmation(projectPath)`: looks at the copies of this project again once a refusal had time to end. A
    /// project has one such look at a time.
    fn plan_second_look(&self, drains: &mut RunningDrains, key: &str, project_path: &str) {
        let Some(called_off) = drains.refused.plan(key) else {
            return;
        };
        let (worktrees, key) = (self.clone(), key.to_owned());
        let project_path = project_path.to_owned();
        tokio::spawn(carry_project_log(async move {
            tokio::select! {
                () = sleep(SECOND_LOOK_AFTER) => {}
                () = called_off.cancelled() => return,
            }
            let mut drains = lock(&worktrees.drains().running);
            // It can be called off in the same moment.
            if called_off.is_cancelled() {
                return;
            }
            drains.refused.take_plan(&key);
            if worktrees.is_shutting_down() {
                return;
            }
            // A delete that still runs skips what failed in it, which is the copy to look at.
            if let Some(drain) = drains.by_project.get(&key) {
                lock(&drain.progress).failed.clear();
            }
            worktrees.schedule_in(&mut drains, key, &project_path);
        }));
    }

    /// `scheduleRemovedWorktreeDeletion(projectPath)`: deletes what was set aside in this project, in the
    /// background. While that runs, a second call makes it look once more. Has to be called inside the
    /// runtime.
    pub fn schedule_removed_worktree_deletion(&self, project_path: &str) {
        let key = path_key(self.platform(), project_path);
        self.schedule_in(&mut lock(&self.drains().running), key, project_path);
    }

    fn schedule_in(&self, drains: &mut RunningDrains, key: String, project_path: &str) {
        if let Some(existing) = drains.by_project.get(&key) {
            // One that was told to stop ends because its project moves or goes. Nothing starts after it.
            // The next open of the project sweeps the folder.
            if !existing.stop.is_cancelled() {
                lock(&existing.progress).rerun = true;
            }
            return;
        }
        let drain = Arc::new(Drain {
            project_path: project_path.to_owned(),
            progress: Mutex::new(Progress {
                phase: Phase::Deleting,
                removed_entries: 0,
                rerun: false,
                failed: HashSet::new(),
            }),
            stop: CancellationToken::new(),
            done: CancellationToken::new(),
        });
        drains.by_project.insert(key.clone(), Arc::clone(&drain));
        let running = RunningDrain {
            worktrees: self.clone(),
            key,
            drain,
        };
        tokio::spawn(carry_project_log(async move { running.run().await }));
    }

    /// `stopRemovedWorktreeDeletion(projectPath)`: until the deleter let go of the folder. For a project that
    /// is about to move or go.
    pub async fn stop_removed_worktree_deletion(&self, project_path: &str) {
        let key = path_key(self.platform(), project_path);
        let drain = {
            let mut drains = lock(&self.drains().running);
            // A second look would start a delete in the folder later, whether or not one runs now.
            if let Some(second_look) = drains.refused.take_plan(&key) {
                second_look.cancel();
            }
            // Under the lock, so that no other delete starts between the look and the stop.
            drains
                .by_project
                .get(&key)
                .inspect(|drain| drain.stop.cancel())
                .cloned()
        };
        if let Some(drain) = drain {
            drain.done.cancelled().await;
        }
    }

    /// `deleteRemovedWorktreesNow(projectPath)`, for a project that is deleted, whose whole `.kangentic/` goes
    /// next. True when something is left that may hold a link.
    pub async fn delete_removed_worktrees_now(&self, project_path: &str) -> bool {
        self.stop_removed_worktree_deletion(project_path).await;
        let platform = self.platform();
        let root = removed_worktrees_root_for(project_path, platform);
        for name in self.list_removed_worktrees(&root).await {
            let entry_path = platform.join(&[&root, &name]);
            let watch = While(|| true);
            let deletion = self.delete_removed_worktree(project_path, &entry_path, &watch);
            let Ok(outcome) = AssertUnwindSafe(deletion).catch_unwind().await else {
                // The hook for panics has reported it. The copies after this one still go.
                tracing::warn!("[REMOVED-WORKTREES] The delete of {name} ended in a panic");
                continue;
            };
            if let Err(error) = outcome {
                // The removal of `.kangentic/` tries this one again, and reports as an error what stays then.
                let blocked_by = self.removal_block_of(&error).await;
                crate::error::report(
                    self.git().worktree_reporter(),
                    &error,
                    &[("stage", "removed_delete")],
                    &[("blocked_by", blocked_by.as_str())],
                    ReportLevel::Warning,
                );
                tracing::warn!(
                    "[REMOVED-WORKTREES] Could not delete {name} (code={}): {error}",
                    error.disk_code()
                );
            }
        }
        self.on_disk(move |disk| may_hold_link(disk, platform, root))
            .await
    }

    /// `listRemovedWorktrees(root)`
    async fn list_removed_worktrees(&self, root: &str) -> Vec<String> {
        let platform = self.platform();
        let folder = root.to_owned();
        let names = self
            .on_disk(move |disk| disk.readdir(&folder, platform))
            .await;
        names.unwrap_or_else(|error| {
            if !error.is("ENOENT") {
                tracing::warn!(
                    "[REMOVED-WORKTREES] Could not list {root} (code={})",
                    error.code()
                );
            }
            Vec::new()
        })
    }
}

/// `mayHoldLink(rootPath)`: whether a link is in what is left, or it cannot be read far enough to tell.
fn may_hold_link(disk: &dyn WorktreeDisk, platform: Platform, root: String) -> bool {
    let look = |path: &str| -> DiskResult<Option<Vec<String>>> {
        let stat = disk.lstat(path)?;
        if is_link_entry(disk, platform, path, &stat)? {
            return Ok(None);
        }
        if stat.kind != EntryKind::Directory {
            return Ok(Some(Vec::new()));
        }
        disk.readdir(path, platform).map(Some)
    };
    let mut pending = vec![root];
    while let Some(current) = pending.pop() {
        match look(&current) {
            Ok(Some(names)) => {
                pending.extend(names.iter().map(|name| platform.join(&[&current, name])))
            }
            Err(error) if error.is("ENOENT") => {}
            Ok(None) | Err(_) => return true,
        }
    }
    false
}

/// For the uploads of a phone, which are deleted the same way.
impl SweepOutside for Worktrees {
    fn is_shutting_down(&self) -> bool {
        Self::is_shutting_down(self)
    }

    fn delete_tree<'a>(&'a self, folder: &'a Path) -> DeletingTree<'a> {
        Box::pin(async move {
            let watch = While(|| !Self::is_shutting_down(self));
            let folder = folder.to_string_lossy();
            Ok(self
                .delete_tree_without_following_links(&folder, &watch)
                .await?)
        })
    }
}

#[cfg(test)]
#[cfg(target_os = "macos")]
mod real_rules_tests;
#[cfg(test)]
mod refused_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{
        FakeWorktrees, FaultyDisk, Log, TempFolder, fake_worktrees_on, make_link,
    };
    use kangentic_port_fixtures::load;

    const ASIDE: &str = ".kangentic/removed-worktrees";

    /// A project with worktrees that were set aside, each with a link to a folder outside of it.
    struct Project {
        folder: TempFolder,
        disk: FaultyDisk,
        fake: FakeWorktrees,
    }

    impl Project {
        fn on(platform: Platform, copies: &[&str]) -> Self {
            let folder = TempFolder::new();
            folder.write("live/kept.txt", "kept");
            let disk = FaultyDisk::default();
            let fake = fake_worktrees_on(platform, disk.clone());
            let project = Self { folder, disk, fake };
            for copy in copies {
                project.set_aside(copy);
            }
            project
        }

        fn new(copies: &[&str]) -> Self {
            Self::on(Platform::current(), copies)
        }

        fn set_aside(&self, copy: &str) {
            for number in 0..10 {
                self.folder
                    .write(&format!("{ASIDE}/{copy}/src/{number}.txt"), "x");
            }
            let link = format!("{ASIDE}/{copy}/src/link");
            make_link(&self.folder, "live", &link, LinkKind::Junction);
        }

        fn schedule(&self) {
            let worktrees = &self.fake.worktrees;
            worktrees.schedule_removed_worktree_deletion(&self.folder.path());
        }

        async fn stop(&self) {
            let worktrees = &self.fake.worktrees;
            worktrees
                .stop_removed_worktree_deletion(&self.folder.path())
                .await;
        }

        fn drain(&self) -> Option<Arc<Drain>> {
            let worktrees = &self.fake.worktrees;
            let key = path_key(worktrees.platform(), &self.folder.path());
            lock(&worktrees.drains().running)
                .by_project
                .get(&key)
                .cloned()
        }

        fn state(&self) -> Option<(Phase, usize)> {
            let drain = self.drain()?;
            let progress = lock(&drain.progress);
            Some((progress.phase, progress.removed_entries))
        }

        async fn idle(&self) {
            while let Some(drain) = self.drain() {
                drain.done.cancelled().await;
            }
        }

        async fn waits_for_a_script(&self) {
            while self
                .state()
                .is_none_or(|(phase, _)| phase != Phase::WaitingForInitScript)
            {
                sleep(Duration::from_millis(5)).await;
            }
        }

        fn left(&self) -> Vec<String> {
            let mut names = self.folder.names_in(ASIDE);
            names.sort();
            names
        }

        async fn delete(&self, copy: &str) -> Result<TreeDeletion, String> {
            let path = self.folder.at(&format!("{ASIDE}/{copy}"));
            let watch = While(|| true);
            let worktrees = &self.fake.worktrees;
            let deletion = worktrees.delete_tree_without_following_links(&path, &watch);
            deletion.await.map_err(|error| error.code().to_owned())
        }

        fn has(&self, name: &str) -> bool {
            self.folder.exists(&format!("{ASIDE}/{name}"))
        }

        /// A copy `a` with a folder `denied`, a link, and more beside it than two batches hold.
        fn with_a_folder_to_deny() -> Self {
            let project = Self::new(&[]);
            let write = |name: &str| project.folder.write(&format!("{ASIDE}/a/{name}"), "x");
            write("nested/denied/inner.txt");
            for number in 0..20 {
                write(&format!("nested/{number}.txt"));
            }
            write("nested/later/deeper/last.txt");
            write("after.txt");
            let link = format!("{ASIDE}/a/nested/link");
            make_link(&project.folder, "live", &link, LinkKind::Junction);
            project
        }

        fn assert_only_the_denied_folder_is_left(&self) {
            assert_eq!(self.folder.names_in(&format!("{ASIDE}/a")), ["nested"]);
            assert_eq!(
                self.folder.names_in(&format!("{ASIDE}/a/nested")),
                ["denied"]
            );
        }

        /// Deletes the copy `a`, and gives the error itself.
        async fn delete_noting(&self, watch: &Noting) -> DiskResult<TreeDeletion> {
            let path = self.folder.at(&format!("{ASIDE}/a"));
            let worktrees = &self.fake.worktrees;
            worktrees
                .delete_tree_without_following_links(&path, watch)
                .await
        }
    }

    /// Counts what went, and stops after so many batches.
    struct Noting {
        removed: AtomicUsize,
        batches_left: AtomicUsize,
    }

    impl Noting {
        fn stopping_after(batches: usize) -> Self {
            Self {
                removed: AtomicUsize::new(0),
                batches_left: AtomicUsize::new(batches),
            }
        }

        fn endless() -> Self {
            Self::stopping_after(usize::MAX)
        }
    }

    impl DeletionWatch for Noting {
        fn before_batch(&self) -> BoxFuture<'_, bool> {
            let take_one = |left: usize| left.checked_sub(1);
            let may_go = self
                .batches_left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, take_one)
                .is_ok();
            Box::pin(async move { may_go })
        }

        fn on_removed(&self) {
            self.removed.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            assert!(
                self.folder.exists("live/kept.txt"),
                "it went through the link"
            );
        }
    }

    #[test]
    fn only_what_lies_in_the_folder_may_be_deleted() {
        for (fixture, platform) in [
            ("removed-entry-win32", Platform::Windows),
            ("removed-entry-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let [project, entry] = [0, 1].map(|index| case.argument::<String>(index));
                let refused = assert_removed_worktree_entry(&project, &entry, platform).err();
                case.assert_returns(&refused.map(|error| error.to_string()));
            }
        }
    }

    /// The check stands in front of the delete itself, not only in a function beside it.
    #[tokio::test]
    async fn deletes_nothing_outside_the_folder_of_what_was_set_aside() {
        let project = Project::new(&["a"]);
        project
            .folder
            .write("other/.kangentic/removed-worktrees/a/kept.txt", "kept");
        let (watch, folder) = (While(|| true), project.folder.path());
        let delete = |path: String| {
            let (worktrees, folder, watch) = (&project.fake.worktrees, &folder, &watch);
            async move {
                worktrees
                    .delete_removed_worktree(folder, &path, watch)
                    .await
            }
        };
        for path in [
            "live",
            ".kangentic",
            ASIDE,
            ".kangentic/removed-worktrees/a/src",
            ".kangentic/removed-worktrees/../../live",
            "other/.kangentic/removed-worktrees/a",
        ] {
            let error = delete(project.folder.at(path)).await.unwrap_err();
            assert!(error.to_string().starts_with("Refusing to "), "{error}");
            assert_eq!(error.disk_code(), "unknown");
        }
        for call in ["unlink", "rmdir", "lstat"] {
            assert!(project.disk.calls(call).is_empty(), "{call}");
        }
        assert!(
            project
                .folder
                .exists("other/.kangentic/removed-worktrees/a/kept.txt")
        );
        let entry = project.folder.at(&format!("{ASIDE}/a"));
        assert_eq!(delete(entry).await.unwrap(), TreeDeletion::Deleted);
        assert!(!project.has("a"));
    }

    /// The log says what became of each copy, for nobody sees this work.
    #[tokio::test]
    async fn says_what_it_deleted_what_stayed_and_why() {
        let project = Project::new(&["a", "b"]);
        let root = project.folder.at(ASIDE);
        project.disk.fail_always("rmdir", "b", "ENAMETOOLONG");
        let script = project.fake.worktrees.running_scripts().start();
        let log = Log::listen();
        project.schedule();
        project.waits_for_a_script().await;
        project.fake.clock.advance(70);
        drop(script);
        project.idle().await;
        let platform = Platform::current();
        let refusal = format!(
            "ENAMETOOLONG: name too long, rmdir '{}'",
            platform.join(&[&root, "b"])
        );
        // Ten files, a link and the folder they lie in.
        let deleted =
            "INFO [REMOVED-WORKTREES] Deleted a: 12 entries in 70ms (waited 70ms for init scripts)";
        assert_eq!(
            log.take_with_times(),
            [
                "INFO [REMOVED-WORKTREES] Waiting for init scripts to finish before deleting more of a",
                deleted,
                &format!(
                    "WARN [REMOVED-WORKTREES] Could not delete b (code=ENAMETOOLONG), will try again later: {refusal}"
                ),
            ]
        );
        let folder = project.folder.path();
        assert!(
            !project
                .fake
                .worktrees
                .delete_removed_worktrees_now(&folder)
                .await
        );
        assert_eq!(
            log.take(),
            [format!(
                "WARN [REMOVED-WORKTREES] Could not delete b (code=ENAMETOOLONG): {refusal}"
            )]
        );
        project.disk.heal();
        project
            .disk
            .fail_always("scandir", "removed-worktrees", "EACCES");
        project.schedule();
        project.idle().await;
        assert_eq!(
            log.take(),
            [format!(
                "WARN [REMOVED-WORKTREES] Could not list {root} (code=EACCES)"
            )]
        );
        let worktrees = &project.fake.worktrees;
        project.disk.fail_always("rename", "live", "EBUSY");
        let live = project.folder.at("live");
        assert_eq!(
            worktrees.move_into_removed_worktrees(&folder, &live).await,
            None
        );
        let lines = log.take();
        let start =
            format!("WARN [REMOVED-WORKTREES] Could not move {live} aside (code=EBUSY): EBUSY: ");
        assert!(
            lines.len() == 1 && lines[0].starts_with(&start),
            "{lines:?}"
        );
    }

    /// Two that delete in one folder would trip over each other, and the project's own folder goes next.
    #[tokio::test]
    async fn a_delete_for_a_project_that_goes_ends_the_one_in_the_background() {
        let project = Project::new(&["a"]);
        let worktrees = &project.fake.worktrees;
        let _script = worktrees.running_scripts().start();
        project.schedule();
        project.waits_for_a_script().await;
        let drain = project.drain().unwrap();
        let folder = project.folder.path();
        assert!(!worktrees.delete_removed_worktrees_now(&folder).await);
        assert!(drain.done.is_cancelled());
        assert!(project.left().is_empty());
    }

    /// A folder inside a copy that goes, or that nobody may read.
    #[tokio::test]
    async fn a_folder_inside_that_is_gone_is_deleted_and_one_that_is_shut_stays() {
        for (code, expected) in [
            ("ENOENT", Ok(TreeDeletion::Deleted)),
            ("EACCES", Err("EACCES".to_owned())),
        ] {
            let project = Project::new(&["a"]);
            project
                .folder
                .write(&format!("{ASIDE}/a/shut/work.txt"), "work");
            let shut = project.folder.at(&format!("{ASIDE}/a/shut"));
            if code == "ENOENT" {
                project.disk.on("scandir", "shut", move || {
                    std::fs::remove_dir_all(shut).unwrap();
                });
            }
            project.disk.fail_always("scandir", "shut", code);
            assert_eq!(project.delete("a").await, expected);
            assert_eq!(project.has("a/shut/work.txt"), code == "EACCES");
        }
    }

    #[test]
    fn reads_the_time_from_a_name() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "aside-time") {
            case.assert_returns(&aside_time_of(&case.argument::<String>(0)));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "base-36") {
            case.assert_returns(&in_base_36(case.argument(0)));
        }
    }

    #[tokio::test]
    async fn sets_a_worktree_aside_under_a_name_of_its_own() {
        let project = Project::new(&[]);
        let now = EARLIEST_ASIDE_TIME_MS + 5;
        project.fake.clock.advance(now);
        let (root, source) = (project.folder.path(), project.folder.at("worktrees/5"));
        project.folder.write("worktrees/5/a.txt", "a");
        let worktrees = &project.fake.worktrees;
        let moved = worktrees
            .move_into_removed_worktrees(&root, &source)
            .await
            .unwrap();
        let name = Platform::current().basename(&moved).to_owned();
        assert!(name.starts_with("5-") && aside_time_of(&name) == Some(now));
        assert!(project.has(&format!("{name}/a.txt")) && !project.folder.exists("worktrees/5"));
        project.folder.write("worktrees/5/a.txt", "a");
        project.disk.fail_always("rename", "5", "EBUSY");
        assert_eq!(
            worktrees.move_into_removed_worktrees(&root, &source).await,
            None
        );
        assert!(project.folder.exists("worktrees/5/a.txt"));
    }

    #[tokio::test]
    async fn deletes_every_copy_in_the_background() {
        let project = Project::new(&["a", "b"]);
        project.schedule();
        project.idle().await;
        assert_eq!(project.left(), [""; 0]);
        project.schedule();
        project.idle().await;
    }

    #[tokio::test]
    async fn waits_while_a_script_runs_and_stops_when_told() {
        let project = Project::new(&["a"]);
        let script = project.fake.worktrees.running_scripts().start();
        project.schedule();
        project.waits_for_a_script().await;
        assert_eq!(project.state(), Some((Phase::WaitingForInitScript, 0)));
        // One that comes while it stops starts nothing.
        let ((), ()) = tokio::join!(project.stop(), async { project.schedule() });
        assert_eq!(
            (project.state(), project.left()),
            (None, vec!["a".to_owned()])
        );
        // And one after that does.
        project.schedule();
        project.waits_for_a_script().await;
        drop(script);
        project.idle().await;
        assert!(!project.has("a"));
    }

    #[tokio::test]
    async fn ends_between_two_batches_when_the_app_closes() {
        let project = Project::new(&["a", "b"]);
        let reports = Arc::clone(&project.fake.reports);
        project
            .disk
            .on("unlink", "3.txt", move || reports.set_shutting_down(true));
        project.schedule();
        project.idle().await;
        // The folder `src`, with 8 of its 11 entries gone.
        assert_eq!(project.left().len(), 2);
        let left = project.folder.names_in(&format!("{ASIDE}/a/src")).len()
            + project.folder.names_in(&format!("{ASIDE}/b/src")).len();
        assert_eq!(left, 22 - 8);
    }

    #[tokio::test]
    async fn a_copy_that_stays_does_not_stop_the_others() {
        let project = Project::new(&["a", "b"]);
        project.disk.fail_always("unlink", "4.txt", "ENAMETOOLONG");
        let (folder, worktrees) = (project.folder.path(), project.fake.worktrees.clone());
        let fault = project.disk.clone();
        // While the last copy is on its way, one more comes.
        project.disk.on("lstat", "b", move || {
            fault.heal();
            std::fs::create_dir_all(format!("{folder}/{ASIDE}/c/src")).unwrap();
            worktrees.schedule_removed_worktree_deletion(&folder);
        });
        project.schedule();
        project.idle().await;
        // The first is not walked again, though it would go now. Only the one file of it stayed.
        assert_eq!(project.left(), ["a"]);
        assert_eq!(
            project.folder.names_in(&format!("{ASIDE}/a/src")),
            ["4.txt"]
        );
        project.schedule();
        project.idle().await;
        assert_eq!(project.left(), [""; 0]);
    }

    /// Somebody put a link where the copies are.
    #[tokio::test]
    async fn a_copy_that_is_a_link_itself_goes_without_what_it_names() {
        let project = Project::new(&[]);
        make_link(
            &project.folder,
            "live",
            &format!("{ASIDE}/a"),
            LinkKind::Junction,
        );
        assert_eq!(project.delete("a").await, Ok(TreeDeletion::Deleted));
        assert!(!project.has("a") && project.folder.exists("live/kept.txt"));
    }

    /// Something else deletes there too.
    #[tokio::test]
    async fn what_goes_while_it_deletes_is_no_failure() {
        let project = Project::new(&["a"]);
        project.disk.fail_always("unlink", "4.txt", "ENOENT");
        let gone = project.folder.at(&format!("{ASIDE}/a/src/4.txt"));
        project.disk.on("unlink", "4.txt", move || {
            std::fs::remove_file(gone).unwrap()
        });
        assert_eq!(project.delete("a").await, Ok(TreeDeletion::Deleted));
        assert!(!project.has("a"));
    }

    /// Git Bash can make one, and Windows takes the dot off unless it is told not to.
    #[cfg(windows)]
    #[tokio::test]
    async fn deletes_a_name_windows_would_change() {
        let project = Project::new(&["a"]);
        let folder = project.folder.at(&format!("{ASIDE}/a/src"));
        project.folder.write(&format!("{ASIDE}/a/src/foo"), "x");
        for name in ["foo.", "nul"] {
            std::fs::write(format!(r"\\?\{folder}\{name}"), "x").unwrap();
        }
        std::fs::create_dir(format!(r"\\?\{folder}\deep.")).unwrap();
        std::fs::write(format!(r"\\?\{folder}\deep.\inner.txt"), "x").unwrap();
        assert_eq!(project.delete("a").await, Ok(TreeDeletion::Deleted));
        assert!(!project.has("a"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_file_that_stays_keeps_nothing_beside_it() {
        let project = Project::new(&["a"]);
        project.disk.fail_always("unlink", "0.txt", "ENAMETOOLONG");
        project.disk.fail_times("unlink", "1.txt", "EBUSY", 2);
        assert_eq!(project.delete("a").await, Err("ENAMETOOLONG".to_owned()));
        assert_eq!(
            project.folder.names_in(&format!("{ASIDE}/a/src")),
            ["0.txt"]
        );
    }

    /// On Windows it may be a link into the project, so nothing of it is touched.
    #[tokio::test]
    async fn a_denied_folder_stays_alone_and_is_named() {
        let project = Project::with_a_folder_to_deny();
        let (call, code) = if cfg!(windows) {
            ("readlink", "EPERM")
        } else {
            ("scandir", "EACCES")
        };
        project.disk.fail_always(call, "denied", code);
        let watch = Noting::endless();
        let error = project.delete_noting(&watch).await.unwrap_err();
        let denied = project.folder.at(&format!("{ASIDE}/a/nested/denied"));
        assert_eq!(
            (error.code(), error.syscall, &error.path),
            (code, call, &denied)
        );
        project.assert_only_the_denied_folder_is_left();
        assert!(project.has("a/nested/denied/inner.txt"));
        for call in ["unlink", "chmod", "rmdir"] {
            let calls = project.disk.calls(call);
            assert!(
                !calls.iter().any(|path| path.starts_with(&denied)),
                "{call}"
            );
        }
        assert_eq!(
            project.disk.calls("scandir").contains(&denied),
            !cfg!(windows)
        );
        // The folders around it cannot go, so nobody asks.
        for around in ["a", "a/nested"] {
            let path = project.folder.at(&format!("{ASIDE}/{around}"));
            assert!(!project.disk.calls("rmdir").contains(&path), "{around}");
        }
        // The link, 22 files, and the folders `later` and `deeper`.
        assert_eq!(watch.removed.load(Ordering::SeqCst), 25);
    }

    /// A folder without any right, as a user's computer had it. Its rights are not ours to change.
    // runs-here: the only program is `icacls`, for a folder of its own.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_folder_windows_really_denies_stays_alone_with_its_rights() {
        struct Denied(String);
        impl Denied {
            fn set(&self, rights: &str) -> bool {
                let mut icacls = std::process::Command::new("icacls");
                let done = icacls.args([&self.0, rights]).output();
                done.is_ok_and(|done| done.status.success())
            }
        }
        impl Drop for Denied {
            fn drop(&mut self) {
                // A second panic would end every other test too.
                assert!(self.set("/reset") || std::thread::panicking());
            }
        }
        let project = Project::with_a_folder_to_deny();
        let path = project.folder.at(&format!("{ASIDE}/a/nested/denied"));
        let denied = Denied(path.clone());
        assert!(denied.set("/inheritance:r"));
        if std::fs::read_dir(&path).is_ok() {
            // An administrator may read everything.
            return;
        }
        let error = project.delete_noting(&Noting::endless()).await.unwrap_err();
        // `lstat` still answers, and `readlink` is what says that nobody can tell.
        assert_eq!(
            (error.code(), error.syscall, &error.path),
            ("EPERM", "readlink", &path)
        );
        project.assert_only_the_denied_folder_is_left();
        assert!(std::fs::read_dir(&path).is_err());
        drop(denied);
        assert!(project.has("a/nested/denied/inner.txt"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_folder_that_will_not_go_keeps_no_later_one() {
        let project = Project::new(&[]);
        for number in 0..11 {
            let name = format!("{ASIDE}/a/folder-{number}/inner.txt");
            project.folder.write(&name, "x");
        }
        project.disk.fail_always("rmdir", "folder-0", "ENOTEMPTY");
        assert_eq!(project.delete("a").await, Err("ENOTEMPTY".to_owned()));
        assert_eq!(project.folder.names_in(&format!("{ASIDE}/a")), ["folder-0"]);
    }

    #[tokio::test]
    async fn a_stop_after_a_failure_is_still_a_stop() {
        let project = Project::new(&[]);
        for number in 0..20 {
            project
                .folder
                .write(&format!("{ASIDE}/a/{number}.txt"), "x");
        }
        project.disk.fail_times("unlink", ".txt", "ENAMETOOLONG", 1);
        let stopped = project.delete_noting(&Noting::stopping_after(1)).await;
        assert!(matches!(stopped, Ok(TreeDeletion::Stopped)));
        assert_eq!(project.folder.names_in(&format!("{ASIDE}/a")).len(), 13);
    }

    /// A folder full of held files would take minutes.
    #[tokio::test(start_paused = true)]
    async fn a_held_file_gets_one_try_after_three_that_used_up_theirs() {
        let project = Project::new(&[]);
        for folder in ["a", "b", "c", "d", "e"] {
            let name = format!("{ASIDE}/a/{folder}/held.txt");
            project.folder.write(&name, "x");
        }
        project.disk.fail_always("unlink", "held.txt", "EBUSY");
        assert_eq!(project.delete("a").await, Err("EBUSY".to_owned()));
        let calls = project.disk.calls("unlink");
        let tries: Vec<usize> = calls
            .chunk_by(|one, next| one == next)
            .map(<[String]>::len)
            .collect();
        assert_eq!(tries, [4, 4, 4, 1, 1]);
    }

    /// A program lets go of a held file. The refusal is what somebody has to hear of.
    #[tokio::test(start_paused = true)]
    async fn names_what_is_refused_before_what_is_held() {
        let project = Project::new(&[]);
        for name in [
            "held.txt",
            "deeper/refused-1/b.txt",
            "deeper/last/refused-2/c.txt",
        ] {
            project.folder.write(&format!("{ASIDE}/a/{name}"), "x");
        }
        project.disk.fail_always("unlink", "held.txt", "EBUSY");
        project.disk.fail_always("scandir", "refused-1", "EACCES");
        project.disk.fail_always("scandir", "refused-2", "EACCES");
        let first = project
            .delete_noting(&Noting::endless())
            .await
            .unwrap_err()
            .path;
        let refused = project.disk.calls("scandir");
        let refused = refused.iter().find(|path| path.contains("refused"));
        assert_eq!(Some(&first), refused);
        assert_eq!(project.disk.calls("unlink").len(), 4);
    }

    /// Neither failure is a refusal, so the one that came first is named.
    #[tokio::test]
    async fn names_the_first_of_two_that_fail_alike() {
        let project = Project::new(&[]);
        for name in ["first.txt", "later/second.txt"] {
            project.folder.write(&format!("{ASIDE}/a/{name}"), "x");
        }
        project
            .disk
            .fail_always("unlink", "first.txt", "ENAMETOOLONG");
        project.disk.fail_always("unlink", "second.txt", "EXDEV");
        let error = project.delete_noting(&Noting::endless()).await.unwrap_err();
        let first = project.folder.at(&format!("{ASIDE}/a/first.txt"));
        assert_eq!((error.code(), &error.path), ("ENAMETOOLONG", &first));
    }

    /// They failed at once, so a file that is held for a moment after them still gets its tries.
    #[tokio::test(start_paused = true)]
    async fn what_fails_without_a_retry_uses_up_none() {
        let project = Project::new(&[]);
        for name in ["0.stuck", "1.stuck", "2.stuck", "later/held.txt"] {
            project.folder.write(&format!("{ASIDE}/a/{name}"), "x");
        }
        project.disk.fail_always("unlink", ".stuck", "ENAMETOOLONG");
        project.disk.fail_times("unlink", "held.txt", "EBUSY", 1);
        assert_eq!(project.delete("a").await, Err("ENAMETOOLONG".to_owned()));
        assert!(!project.has("a/later") && project.has("a/0.stuck"));
    }

    /// A fault of ours in one copy, not an answer of the disk.
    #[tokio::test]
    async fn a_panic_in_one_copy_ends_the_delete_of_no_other() {
        let project = Project::new(&["a", "b"]);
        project.disk.on("unlink", "3.txt", || panic!("a fault"));
        project.schedule();
        project.idle().await;
        assert_eq!(project.left().len(), 1);
        project.schedule();
        project.idle().await;
        assert!(project.left().is_empty());
        // The hook for panics reports it, and nobody does so a second time.
        assert!(project.fake.reports.all().is_empty());
    }

    #[tokio::test]
    async fn a_panic_in_one_copy_of_a_project_that_goes_keeps_no_other() {
        let project = Project::new(&["a", "b"]);
        project.disk.on("unlink", "3.txt", || panic!("a fault"));
        let folder = project.folder.path();
        let worktrees = &project.fake.worktrees;
        worktrees.delete_removed_worktrees_now(&folder).await;
        assert_eq!(project.left().len(), 1);
        assert!(project.fake.reports.all().is_empty());
    }

    #[tokio::test]
    async fn a_project_that_goes_reports_a_copy_nobody_may_read() {
        let project = Project::new(&["a"]);
        project.disk.fail_always("scandir", "src", "EACCES");
        let folder = project.folder.path();
        let worktrees = &project.fake.worktrees;
        assert!(worktrees.delete_removed_worktrees_now(&folder).await);
        let reports = project.fake.reports.all();
        assert!(
            reports.len() == 1 && reports[0].contains("blocked_by=no_access "),
            "{reports:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn tries_a_folder_again_that_is_held_for_a_moment() {
        let project = Project::new(&["a", "b"]);
        project.disk.fail_times("rmdir", "src", "ENOTEMPTY", 3);
        assert_eq!(project.delete("a").await, Ok(TreeDeletion::Deleted));
        project.disk.fail_times("rmdir", "src", "ENOTEMPTY", 4);
        assert_eq!(project.delete("b").await, Err("ENOTEMPTY".to_owned()));
        assert!(project.has("b/src"));
        project.disk.fail_times("rmdir", "src", "EXDEV", 1);
        assert_eq!(project.delete("b").await, Err("EXDEV".to_owned()));
        assert_eq!(project.delete("b").await, Ok(TreeDeletion::Deleted));
        assert_eq!(project.delete("b").await, Ok(TreeDeletion::Deleted));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn clears_the_mark_of_a_read_only_file() {
        let project = Project::new(&["a"]);
        project.disk.fail_times("unlink", "2.txt", "EPERM", 1);
        assert_eq!(project.delete("a").await, Ok(TreeDeletion::Deleted));
        assert_eq!(project.disk.calls("chmod").len(), 1);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_link_that_reads_as_a_folder_is_still_a_link() {
        // `unlink` refuses it, or `lstat` calls it a folder.
        for lies in [false, true] {
            let project = Project::new(&["a"]);
            project.disk.call_a_link_a_folder(lies);
            if !lies {
                project.disk.fail_always("unlink", "link", "EPERM");
            }
            assert_eq!(project.delete("a").await, Ok(TreeDeletion::Deleted));
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn never_enters_what_may_be_a_link() {
        let project = Project::new(&["a"]);
        project.disk.fail_always("readlink", "src", "EACCES");
        assert_eq!(project.delete("a").await, Err("EACCES".to_owned()));
        assert_eq!(project.folder.names_in(&format!("{ASIDE}/a/src")).len(), 11);
    }

    #[tokio::test(start_paused = true)]
    async fn makes_the_folder_of_an_entry_writable_once_but_never_the_project() {
        for code in ["EACCES", "EPERM"] {
            let project = Project::on(Platform::Linux, &["a"]);
            project.disk.fail_times("unlink", "5.txt", code, 1);
            project.disk.skip("chmod");
            project.disk.fail_always("rmdir", "a", code);
            assert_eq!(project.delete("a").await, Err(code.to_owned()));
            assert_eq!(project.folder.names_in(&format!("{ASIDE}/a")), [""; 0]);
            let made_writable = project.disk.calls("chmod");
            assert!(made_writable.len() == 1 && made_writable[0].ends_with("src"));
        }
    }

    #[tokio::test]
    async fn a_project_that_goes_hears_of_a_link_that_is_left() {
        let project = Project::new(&["a", "b"]);
        let folder = project.folder.path();
        let now = || project.fake.worktrees.delete_removed_worktrees_now(&folder);
        // A script that runs does not hold this up.
        let script = project.fake.worktrees.running_scripts().start();
        for call in ["unlink", "rmdir"] {
            project.disk.fail_always(call, "link", "ENAMETOOLONG");
        }
        assert!(now().await);
        assert_eq!(project.left(), ["a", "b"]);
        let reports = project.fake.reports.all();
        // The same failure of both copies is one report.
        assert_eq!(reports.len(), 1);
        assert!(reports[0].contains("stage=removed_delete source=git_worktree"));
        // The removal of the whole folder comes next, and reports what stays then.
        assert!(reports[0].contains("blocked_by=other ") && reports[0].ends_with(" warning"));
        for copy in ["a", "b"] {
            let left = project.folder.names_in(&format!("{ASIDE}/{copy}/src"));
            assert_eq!(left, ["link"]);
        }
        project.disk.heal();
        // A file that stays leads nowhere.
        project.folder.write(&format!("{ASIDE}/c/held.txt"), "x");
        project
            .disk
            .fail_always("unlink", "held.txt", "ENAMETOOLONG");
        assert!(!now().await);
        assert_eq!(project.left(), ["c"]);
        project.disk.fail_always("lstat", "held.txt", "EACCES");
        assert!(now().await);
        drop(script);
    }

    #[tokio::test]
    async fn deletes_the_uploads_of_a_phone_the_same_way() {
        let project = Project::new(&["a"]);
        let path = project.folder.at(&format!("{ASIDE}/a"));
        let delete = async || {
            let outside: &dyn SweepOutside = &project.fake.worktrees;
            outside.delete_tree(Path::new(&path)).await.unwrap()
        };
        let is_closing = || SweepOutside::is_shutting_down(&project.fake.worktrees);
        project.fake.reports.set_shutting_down(true);
        assert!(is_closing());
        assert_eq!(delete().await, TreeDeletion::Stopped);
        project.fake.reports.set_shutting_down(false);
        assert!(!is_closing());
        assert_eq!(delete().await, TreeDeletion::Deleted);
        assert!(project.fake.reports.all().is_empty());
    }

    /// What cannot be listed may hold a link. Nothing in it is known, so nothing in it goes.
    #[tokio::test]
    async fn a_folder_of_copies_that_cannot_be_listed_may_hold_a_link() {
        let project = Project::new(&["a"]);
        let folder = project.folder.path();
        project
            .disk
            .fail_always("scandir", "removed-worktrees", "EACCES");
        project.schedule();
        project.idle().await;
        let worktrees = &project.fake.worktrees;
        assert!(worktrees.delete_removed_worktrees_now(&folder).await);
        assert_eq!(project.folder.names_in(&format!("{ASIDE}/a/src")).len(), 11);
        project.disk.heal();
        project.schedule();
        project.idle().await;
        assert!(!project.has("a"));
    }

    #[tokio::test]
    async fn deletes_nothing_more_when_the_app_closes_while_a_script_runs() {
        let project = Project::new(&[]);
        // In its first batch, which is the one that waits.
        project.folder.write(&format!("{ASIDE}/a/work.txt"), "work");
        let script = project.fake.worktrees.running_scripts().start();
        project.schedule();
        project.waits_for_a_script().await;
        project.fake.reports.set_shutting_down(true);
        drop(script);
        project.idle().await;
        assert!(project.has("a/work.txt"));
    }
}
