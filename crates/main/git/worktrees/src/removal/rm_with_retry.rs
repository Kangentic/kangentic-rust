//! `rm-with-retry.ts`: a folder and all in it, tried again while another program holds something in it.
//!
//! [`TreeRemoval`] is `fs.promises.rm(path, { recursive: true, force: true, ... })` of Node, which Rust has no
//! equal of: it goes on after an entry it cannot remove, and it says which entry that was.
//!
//! It differs from Node in one place. Where Windows refuses to unlink an entry, Node looks at what the entry
//! leads to, and enters it when that is a folder. For a junction that is the folder it points at, outside the
//! tree. This one never enters a link, and answers with the refusal.

use std::error::Error;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::{BoxFuture, join_all};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::abort_utils::AbortError;
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

use crate::disk::{DiskError, DiskResult, WorktreeDisk};
use crate::error::WorktreeError;
use crate::removal::link_check::is_link_entry;
use crate::worktrees::{Worktrees, blocking, lock};

const RETRY_DELAYS: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_millis(200),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];
/// How many entries of one tree are worked on at once, as many as Node has threads for it.
const THREADS: usize = 4;
/// How many entries one of them takes.
const CHUNK: usize = 32;

/// `WorktreeRemovalTimeoutError`
#[derive(Debug, Clone)]
pub struct WorktreeRemovalTimeoutError {
    target_path: String,
    /// How long it had.
    pub budget: Duration,
    /// How long it took.
    pub elapsed: Duration,
    /// Why the last try failed.
    pub cause: Option<DiskError>,
}

impl WorktreeRemovalTimeoutError {
    /// `error.name`
    pub const NAME: &'static str = "WorktreeRemovalTimeoutError";
}

impl fmt::Display for WorktreeRemovalTimeoutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "removeWithRetry gave up on {} after {}ms (budget {}ms)",
            self.target_path,
            self.elapsed.as_millis(),
            self.budget.as_millis()
        )
    }
}

impl Error for WorktreeRemovalTimeoutError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_ref().map(|cause| cause as _)
    }
}

/// `RemoveWithRetryOptions`
#[derive(Debug, Clone)]
pub struct RemoveWithRetryOptions {
    /// How long to wait before each try.
    pub delays: Vec<Duration>,
    /// How often each entry is tried again. Not read with a `budget`.
    pub inner_max_retries: u32,
    /// The first wait before that, which grows by itself. Not read with a `budget`.
    pub inner_retry_delay: Duration,
    /// Tries until this long has passed, the last delay over and over.
    pub budget: Option<Duration>,
}

impl Default for RemoveWithRetryOptions {
    fn default() -> Self {
        Self {
            delays: RETRY_DELAYS.to_vec(),
            inner_max_retries: 10,
            inner_retry_delay: Duration::from_millis(200),
            budget: None,
        }
    }
}

impl RemoveWithRetryOptions {
    /// `{ budgetMs }`
    #[must_use]
    pub fn within(budget: Duration) -> Self {
        Self {
            budget: Some(budget),
            ..Self::default()
        }
    }

    /// `{ delays: [0], innerMaxRetries: 0 }`
    #[must_use]
    pub fn once() -> Self {
        Self {
            delays: vec![Duration::ZERO],
            inner_max_retries: 0,
            ..Self::default()
        }
    }
}

/// What one look at an entry came to.
enum Step {
    Gone,
    /// It is a folder with something in it.
    Children,
}

/// `rimraf` of Node.
#[derive(Clone)]
struct TreeRemoval {
    disk: Arc<dyn WorktreeDisk>,
    platform: Platform,
    max_retries: u32,
    retry_delay: Duration,
    threads: Arc<Semaphore>,
}

impl TreeRemoval {
    async fn remove(&self, path: &str) -> DiskResult<()> {
        let target = path.to_owned();
        let looked = self
            .run(move |disk, _| disk.lstat(&target).map(|_| ()))
            .await;
        match looked {
            Ok(()) => {}
            Err(error) if error.is("ENOENT") => return Ok(()),
            Err(error) => return Err(error),
        }
        let first = self.try_entry(path.to_owned()).await;
        self.settle(path.to_owned(), first).await
    }

    async fn run<Answer: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn WorktreeDisk, Platform) -> Answer + Send + 'static,
    ) -> Answer {
        // Nobody closes the semaphore, so there is always a permit in the end.
        let _permit = self.threads.acquire().await;
        let disk = Arc::clone(&self.disk);
        let platform = self.platform;
        blocking(move || work(&*disk, platform)).await
    }

    async fn try_entry(&self, path: String) -> DiskResult<Step> {
        self.run(move |disk, platform| try_entry(disk, platform, &path))
            .await
    }

    /// Goes on from the first try of an entry, to its end or its last retry.
    fn settle(&self, path: String, first: DiskResult<Step>) -> BoxFuture<'_, DiskResult<()>> {
        Box::pin(async move {
            let mut step = first;
            let mut retries = 0;
            loop {
                let result = match step {
                    Ok(Step::Gone) => Ok(()),
                    Ok(Step::Children) => self.remove_children(&path).await,
                    Err(error) => Err(error),
                };
                let Err(error) = result else { return Ok(()) };
                let is_passing = matches!(
                    error.code(),
                    "EBUSY" | "EMFILE" | "ENFILE" | "ENOTEMPTY" | "EPERM"
                );
                if is_passing && retries < self.max_retries {
                    retries += 1;
                    sleep(self.retry_delay * retries).await;
                    step = self.try_entry(path.clone()).await;
                } else if error.is("ENOENT") {
                    return Ok(());
                } else {
                    return Err(error);
                }
            }
        })
    }

    /// Empties a folder and removes it. An entry that stays does not stop the others.
    async fn remove_children(&self, folder: &str) -> DiskResult<()> {
        let path = folder.to_owned();
        let names = self
            .run(move |disk, platform| disk.readdir(&path, platform))
            .await?;
        let paths: Vec<String> = names
            .iter()
            .map(|name| self.platform.join(&[folder, name]))
            .collect();
        // The first that fails, as in Node. A later one may be of a kind that is not tried again.
        let failure: Mutex<Option<DiskError>> = Mutex::default();
        let chunks = paths.chunks(CHUNK);
        join_all(chunks.map(|chunk| self.remove_chunk(chunk.to_vec(), &failure))).await;
        if let Some(error) = failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
            return Err(error);
        }
        let path = folder.to_owned();
        self.run(move |disk, _| disk.rmdir(&path)).await
    }

    /// Removes some entries of a folder, and notes the first that fails.
    async fn remove_chunk(&self, chunk: Vec<String>, failure: &Mutex<Option<DiskError>>) {
        let firsts = self
            .run(move |disk, platform| {
                let tried = chunk.into_iter().map(|path| {
                    let step = try_entry(disk, platform, &path);
                    (path, step)
                });
                tried.collect::<Vec<_>>()
            })
            .await;
        let settling = firsts.into_iter().map(|(path, first)| async move {
            if let Err(error) = self.settle(path, first).await {
                lock(failure).get_or_insert(error);
            }
        });
        join_all(settling).await;
    }
}

/// `_rimraf`, as far as it goes without the entries of a folder.
fn try_entry(disk: &dyn WorktreeDisk, platform: Platform, path: &str) -> DiskResult<Step> {
    match disk.lstat(path) {
        Ok(stat) if stat.kind == EntryKind::Directory => {
            return remove_folder(disk, platform, path, None);
        }
        Err(error) if error.is("ENOENT") => return Ok(Step::Gone),
        Err(error) if platform.is_windows() && error.is("EPERM") => {
            return clear_read_only(disk, platform, path, error);
        }
        _ => {}
    }
    match disk.unlink_path(path) {
        Ok(()) => Ok(Step::Gone),
        Err(error) => match error.code() {
            "ENOENT" => Ok(Step::Gone),
            "EPERM" if platform.is_windows() => clear_read_only(disk, platform, path, error),
            "EISDIR" | "EPERM" => remove_folder(disk, platform, path, Some(error)),
            _ => Err(error),
        },
    }
}

/// `fixWinEPERM`: Windows removes no file that is read-only.
fn clear_read_only(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    path: &str,
    original: DiskError,
) -> DiskResult<Step> {
    let looked = disk.chmod(path, 0o666).and_then(|()| disk.stat_path(path));
    match looked {
        Ok(stat) if stat.kind == EntryKind::Directory => {
            remove_folder(disk, platform, path, Some(original))
        }
        Ok(_) => disk.unlink_path(path).map(|()| Step::Gone),
        Err(error) if error.is("ENOENT") => Ok(Step::Gone),
        Err(_) => Err(original),
    }
}

/// `_rmdir`. What is in a link is not in the tree, so a link that stays is an error here.
fn remove_folder(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    path: &str,
    original: Option<DiskError>,
) -> DiskResult<Step> {
    let Err(error) = disk.rmdir(path) else {
        return Ok(Step::Gone);
    };
    match error.code() {
        "ENOTEMPTY" | "EEXIST" | "EPERM" => {
            let stat = disk.lstat(path)?;
            if is_link_entry(disk, platform, path, &stat)? {
                return Err(original.unwrap_or(error));
            }
            Ok(Step::Children)
        }
        "ENOTDIR" => original.map_or(Ok(Step::Gone), Err),
        _ => Err(error),
    }
}

impl Worktrees {
    /// `fs.promises.rm(target, { recursive: true, force: true, maxRetries, retryDelay })`
    pub(crate) async fn remove_tree(
        &self,
        target: &str,
        max_retries: u32,
        retry_delay: Duration,
    ) -> DiskResult<()> {
        let removal = TreeRemoval {
            disk: Arc::clone(&self.parts().disk),
            platform: self.platform(),
            max_retries,
            retry_delay,
            threads: Arc::new(Semaphore::new(THREADS)),
        };
        removal.remove(target).await
    }

    /// `removeWithRetry(targetPath, options)`
    ///
    /// # Errors
    /// With the last try's error, or [`WorktreeRemovalTimeoutError`] when a budget ran out.
    pub async fn remove_with_retry(
        &self,
        target: &str,
        options: &RemoveWithRetryOptions,
    ) -> Result<(), WorktreeError> {
        let delays = if options.delays.is_empty() {
            &RETRY_DELAYS[..]
        } else {
            &options.delays
        };
        if let Some(budget) = options.budget {
            let pass = || self.remove_tree(target, 0, Duration::ZERO);
            return remove_until_deadline(target, delays, budget, pass, None).await;
        }
        let mut last = Ok(());
        for delay in delays {
            sleep_unless_zero(*delay).await;
            last = self
                .remove_tree(target, options.inner_max_retries, options.inner_retry_delay)
                .await;
            if last.is_ok() {
                break;
            }
        }
        Ok(last?)
    }
}

async fn sleep_unless_zero(delay: Duration) {
    if !delay.is_zero() {
        sleep(delay).await;
    }
}

/// `removeUntilDeadline(...)`. The first pass runs with no time left too, and when it is called off already.
pub(crate) async fn remove_until_deadline<Pass: Future<Output = DiskResult<()>>>(
    target: &str,
    delays: &[Duration],
    budget: Duration,
    mut remove_pass: impl FnMut() -> Pass,
    signal: Option<&CancellationToken>,
) -> Result<(), WorktreeError> {
    let started = Instant::now();
    let is_called_off = || signal.is_some_and(CancellationToken::is_cancelled);
    let mut cause = None;
    let mut delays = delays.iter().copied();
    let mut delay = Duration::ZERO;
    for attempt in 0_usize.. {
        delay = delays.next().unwrap_or(delay);
        if !delay.is_zero() {
            if started.elapsed() + delay >= budget {
                break;
            }
            match signal {
                Some(signal) => {
                    // Only the time that passed counts. The loop asks for the signal itself.
                    let _ = tokio::time::timeout(delay, signal.cancelled()).await;
                }
                None => sleep(delay).await,
            }
        }
        if attempt > 0 && is_called_off() {
            return Err(AbortError.into());
        }
        if attempt > 0 && started.elapsed() >= budget {
            break;
        }
        match remove_pass().await {
            Ok(()) => return Ok(()),
            Err(error) => cause = Some(error),
        }
    }
    Err(WorktreeError::RemovalTimeout(Box::new(
        WorktreeRemovalTimeoutError {
            target_path: target.to_owned(),
            budget,
            elapsed: started.elapsed(),
            cause,
        },
    )))
}

/// [`RETRY_DELAYS`], for a pass of a caller's own.
pub(crate) const fn retry_delays() -> &'static [Duration] {
    &RETRY_DELAYS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{
        FaultyDisk, TempFolder, fake_worktrees, fake_worktrees_on, make_link,
    };
    use kangentic_agent_common::files::Files;
    use std::cell::Cell;

    const SECOND: Duration = Duration::from_secs(1);

    fn code_of(result: Result<(), WorktreeError>) -> String {
        match result.unwrap_err() {
            WorktreeError::Disk(error) => error.code().to_owned(),
            other => other.to_string(),
        }
    }

    /// A folder with files, folders and a link to a folder outside of it.
    fn tree_with_a_way_out() -> TempFolder {
        let folder = TempFolder::new();
        folder.write("outside/kept.txt", "kept");
        for number in 0..70 {
            folder.write(&format!("tree/many/{number}.txt"), "x");
        }
        folder.write("tree/deep/er/a.txt", "a");
        folder.write("tree/read-only.txt", "a");
        folder.set_read_only("tree/read-only.txt");
        make_link(&folder, "outside", "tree/deep/out", LinkKind::Junction);
        folder
    }

    #[tokio::test]
    async fn removes_a_tree_and_not_what_its_links_point_at() {
        let folder = tree_with_a_way_out();
        let fake = fake_worktrees(FaultyDisk::default());
        let options = RemoveWithRetryOptions::default();
        let remove = async |name: &str| {
            fake.worktrees
                .remove_with_retry(&folder.at(name), &options)
                .await
                .unwrap();
        };
        remove("tree").await;
        assert!(!folder.exists("tree") && folder.exists("outside/kept.txt"));
        remove("tree").await;
        // The target itself can be a link, or a file.
        make_link(&folder, "outside", "link", LinkKind::Junction);
        remove("link").await;
        assert!(!folder.exists("link"));
        remove("outside/kept.txt").await;
        assert!(folder.exists("outside") && !folder.exists("outside/kept.txt"));
    }

    /// Node would go through the junction here, and empty the folder it points at.
    /// Only on Windows, because it joins paths with a backslash and the disk is the real one.
    #[cfg(windows)]
    #[tokio::test]
    async fn never_enters_a_link_that_cannot_be_removed() {
        for call in ["unlink", "rmdir"] {
            let folder = tree_with_a_way_out();
            let disk = FaultyDisk::default();
            disk.fail_always(call, "out", "EPERM");
            let fake = fake_worktrees_on(Platform::Windows, disk.clone());
            // Either way in is tried: what lies behind the link, and the link taken for a folder.
            disk.call_a_link_a_folder(call == "rmdir");
            let options = RemoveWithRetryOptions::once();
            let tree = folder.at("tree");
            let removed = fake.worktrees.remove_with_retry(&tree, &options);
            let result = removed.await;
            if call == "rmdir" {
                assert_eq!(code_of(result), "EPERM");
                assert!(folder.exists("tree/deep/out"));
            }
            assert!(folder.exists("outside/kept.txt"), "{call}");
            assert!(!folder.exists("tree/many"));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn tries_each_entry_again_and_then_the_whole_tree() {
        let folder = TempFolder::new();
        folder.write("tree/held.txt", "a");
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let tree = folder.at("tree");
        let options = RemoveWithRetryOptions {
            delays: vec![Duration::ZERO, SECOND],
            inner_max_retries: 2,
            inner_retry_delay: Duration::from_millis(100),
            budget: None,
        };
        disk.fail_always("unlink", "held.txt", "EBUSY");
        let started = Instant::now();
        let failed = fake.worktrees.remove_with_retry(&tree, &options).await;
        assert_eq!(code_of(failed), "EBUSY");
        // Two retries of the file, inside each of two retries of its folder, for each of two passes.
        assert_eq!(disk.calls("unlink").len(), 3 * 3 * 2);
        assert_eq!(
            started.elapsed(),
            SECOND + Duration::from_millis(300 * 4 * 2)
        );
        disk.heal();
        disk.fail_times("unlink", "held.txt", "EBUSY", 1);
        fake.worktrees
            .remove_with_retry(&tree, &options)
            .await
            .unwrap();
        assert!(!folder.exists("tree"));
        // What does not pass is not tried again by the entry.
        folder.write("tree/held.txt", "a");
        disk.heal();
        disk.fail_always("unlink", "held.txt", "ENAMETOOLONG");
        let before = disk.calls("unlink").len();
        let failed = fake.worktrees.remove_with_retry(&tree, &options).await;
        assert_eq!(code_of(failed), "ENAMETOOLONG");
        assert_eq!(disk.calls("unlink").len(), before + 2);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_the_budget_is_gone() {
        let folder = TempFolder::new();
        folder.write("tree/held.txt", "a");
        let disk = FaultyDisk::default();
        disk.fail_always("unlink", "held.txt", "EBUSY");
        let fake = fake_worktrees(disk.clone());
        let tree = folder.at("tree");
        let within = async |seconds: u32| {
            let options = RemoveWithRetryOptions::within(SECOND * seconds);
            let before = disk.calls("unlink").len();
            let result = fake.worktrees.remove_with_retry(&tree, &options).await;
            let Err(WorktreeError::RemovalTimeout(error)) = result else {
                panic!("it was removed");
            };
            assert_eq!(error.cause.as_ref().unwrap().code(), "EBUSY");
            (error, disk.calls("unlink").len() - before)
        };
        // After 0, 200, 700, 1700 and 3700 ms, and then every 2 seconds. It does not wait past its end.
        let (error, passes) = within(8).await;
        assert_eq!((passes, error.elapsed), (7, Duration::from_millis(7700)));
        assert_eq!(
            error.to_string(),
            format!("removeWithRetry gave up on {tree} after 7700ms (budget 8000ms)")
        );
        assert_eq!(within(0).await.1, 1);
    }

    /// Without delays of the caller's own: at once, and after 0.2, 0.5, 1 and 2 seconds more.
    #[tokio::test(start_paused = true)]
    async fn waits_longer_after_each_pass() {
        let folder = TempFolder::new();
        folder.write("tree/held.txt", "a");
        let disk = FaultyDisk::default();
        disk.fail_always("unlink", "held.txt", "ENAMETOOLONG");
        let fake = fake_worktrees(disk.clone());
        let options = RemoveWithRetryOptions {
            delays: Vec::new(),
            ..RemoveWithRetryOptions::default()
        };
        let started = Instant::now();
        let tree = folder.at("tree");
        let failed = fake.worktrees.remove_with_retry(&tree, &options).await;
        assert_eq!(code_of(failed), "ENAMETOOLONG");
        assert_eq!(disk.calls("unlink").len(), 5);
        assert_eq!(started.elapsed(), Duration::from_millis(3700));
    }

    /// A pass that takes longer than the time it has is the last one, also when the next would not wait.
    #[tokio::test(start_paused = true)]
    async fn no_pass_begins_after_the_end_of_the_budget() {
        let passes = Cell::new(0);
        let pass = || {
            passes.set(passes.get() + 1);
            async {
                sleep(SECOND * 2).await;
                let refusal = crate::test_support::system_error("EBUSY");
                Err(DiskError::new(&refusal, "unlink", "a"))
            }
        };
        let result = remove_until_deadline("a", &[Duration::ZERO], SECOND, pass, None).await;
        let Err(WorktreeError::RemovalTimeout(error)) = result else {
            panic!("it was removed");
        };
        assert_eq!((passes.get(), error.elapsed), (1, SECOND * 2));
        let cause = std::error::Error::source(&*error).unwrap();
        assert!(cause.to_string().starts_with("EBUSY: "), "{cause}");
    }

    #[tokio::test(start_paused = true)]
    async fn stops_when_called_off_but_not_before_the_first_pass() {
        let passes = Cell::new(0);
        let pass = || {
            passes.set(passes.get() + 1);
            async {
                Err(DiskError::new(
                    &crate::test_support::system_error("EBUSY"),
                    "unlink",
                    "a",
                ))
            }
        };
        let signal = CancellationToken::new();
        let run = || {
            remove_until_deadline(
                "a",
                &[Duration::ZERO, SECOND],
                SECOND * 30,
                pass,
                Some(&signal),
            )
        };
        let started = Instant::now();
        let (result, ()) = tokio::join!(run(), async {
            sleep(Duration::from_millis(1500)).await;
            signal.cancel();
        });
        assert!(matches!(result, Err(WorktreeError::Aborted(_))));
        assert_eq!(
            (passes.get(), started.elapsed()),
            (2, Duration::from_millis(1500))
        );
        assert!(run().await.is_err());
        assert_eq!(passes.get(), 3);
    }

    #[tokio::test]
    async fn a_target_that_cannot_be_looked_at_is_left() {
        let folder = TempFolder::new();
        folder.make_folder("tree");
        let disk = FaultyDisk::default();
        disk.fail_always("lstat", "tree", "EACCES");
        let fake = fake_worktrees(disk.clone());
        let options = RemoveWithRetryOptions::once();
        let failed = fake
            .worktrees
            .remove_with_retry(&folder.at("tree"), &options)
            .await;
        assert_eq!(code_of(failed), "EACCES");
        assert!(disk.exists(&folder.at("tree")));
    }

    fn tree_with_a_held_file() -> (TempFolder, FaultyDisk) {
        let folder = TempFolder::new();
        folder.write("tree/deep/held.txt", "a");
        (folder, FaultyDisk::default())
    }

    async fn remove_once(
        platform: Platform,
        folder: &TempFolder,
        disk: &FaultyDisk,
    ) -> Result<(), WorktreeError> {
        let fake = fake_worktrees_on(platform, disk.clone());
        let options = RemoveWithRetryOptions::once();
        let tree = folder.at("tree");
        fake.worktrees.remove_with_retry(&tree, &options).await
    }

    /// Windows looks at an entry it refuses once more, whichever call refused it.
    /// Only there, because it joins paths with a backslash and the disk is the real one.
    #[cfg(windows)]
    #[tokio::test]
    async fn windows_looks_once_more_at_an_entry_it_refuses() {
        for call in ["unlink", "lstat"] {
            let (folder, disk) = tree_with_a_held_file();
            disk.fail_times(call, "held.txt", "EPERM", 1);
            remove_once(Platform::Windows, &folder, &disk)
                .await
                .unwrap();
            assert_eq!(disk.calls("chmod").len(), 1, "{call}");
            assert!(!folder.exists("tree"));
        }
        // It says why the file stayed, and not why the second look failed.
        let (folder, disk) = tree_with_a_held_file();
        disk.fail_always("unlink", "held.txt", "EPERM");
        disk.fail_always("chmod", "held.txt", "EACCES");
        assert_eq!(
            code_of(remove_once(Platform::Windows, &folder, &disk).await),
            "EPERM"
        );
        assert!(folder.exists("tree/deep/held.txt"));
        // Another program took it away meanwhile.
        let (folder, disk) = tree_with_a_held_file();
        disk.fail_always("unlink", "held.txt", "EPERM");
        let gone = folder.at("tree/deep/held.txt");
        disk.on("chmod", "held.txt", move || {
            std::fs::remove_file(gone).unwrap()
        });
        remove_once(Platform::Windows, &folder, &disk)
            .await
            .unwrap();
        assert!(!folder.exists("tree"));
    }

    #[tokio::test]
    async fn a_folder_that_goes_meanwhile_is_gone_and_a_refused_file_stays() {
        let (folder, disk) = tree_with_a_held_file();
        let gone = folder.at("tree/deep");
        disk.on("scandir", "deep", move || {
            std::fs::remove_dir_all(gone).unwrap()
        });
        remove_once(Platform::current(), &folder, &disk)
            .await
            .unwrap();
        assert!(!folder.exists("tree"));
        // Elsewhere than on Windows the refusal may mean a folder, and here it does not.
        let (folder, disk) = tree_with_a_held_file();
        disk.fail_always("unlink", "held.txt", "EPERM");
        disk.fail_always("rmdir", "held.txt", "ENOTDIR");
        assert_eq!(
            code_of(remove_once(Platform::Linux, &folder, &disk).await),
            "EPERM"
        );
        assert!(folder.exists("tree/deep/held.txt") && disk.calls("chmod").is_empty());
    }
}
