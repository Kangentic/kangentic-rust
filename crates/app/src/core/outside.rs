//! Small stand-ins for what `app-config` and `db-repositories` ask of parts of the app that have not landed:
//! the reports, the guarded write, the file watcher and the files on hosts. `Cargo.toml` lists them as open.

use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use kangentic_app_config::config::{
    FileWatching, HostTeamFile, HostTeamFiles, HostTeamRead, HostTeamWrite, WriteFailureNotices,
    atomic_write_json, is_rename_onto_held_file,
};
use kangentic_app_config::disk::{Disk, DiskError, LocalDisk, Syscall};
use kangentic_app_config::outside::{
    ErrorReports, HandledReport, Later, OpenReads, ReportLevel, ReportTags, SafeWrite, ShutdownState,
};
use kangentic_db_repositories::{FailureLog, ProjectRoots, SoftAccess};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::time::Instant;

/// How long to wait before each new try of a rename that Windows refused, because another program holds the
/// file.
const RENAME_RETRY_DELAYS: [Duration; 2] = [Duration::from_millis(25), Duration::from_millis(75)];

/// How often a watched file is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// Failures go to the log. The port sends no reports.
pub struct Log;

impl FailureLog for Log {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        eprintln!("[db] {stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess) {
        eprintln!("{} {}: {error}. {}", access.tag, access.operation, access.note);
    }
}

impl ErrorReports for Log {
    fn report(&self, source: &'static str, error: &CaughtError, _tags: ReportTags, _level: ReportLevel) {
        eprintln!("[{source}] {}", error.message);
    }

    fn send(&self, report: HandledReport) {
        eprintln!("[report] {} {:?}", report.message, report.tags);
    }
}

/// The desk answers nothing any more once it closes its databases, so no read ever fails because of that.
pub struct NotQuitting;

impl ShutdownState for NotQuitting {
    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// There are no error reports to leave a project's folder out of.
pub struct NoReports;

impl ProjectRoots for NoReports {
    fn remember(&self, _paths: &[&str]) {}
}

/// `safeWriteJson` of `src/main/safe-write.ts`.
pub struct GuardedWrite {
    pub notices: Arc<WriteFailureNotices>,
}

impl SafeWrite for GuardedWrite {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool {
        match write_with_retries(path, value) {
            Ok(()) => {
                self.notices.worked(source);
                true
            }
            Err(error) => {
                // The second file is left when the rename failed. When it cannot go either, it is no loss.
                let _ = fs::remove_file(beside(path));
                self.notices.failed(&error, source, ReportTags::new());
                false
            }
        }
    }
}

/// The file `atomic_write_json` writes first.
fn beside(path: &Path) -> PathBuf {
    let mut beside = path.as_os_str().to_owned();
    beside.push(format!(".tmp.{}", std::process::id()));
    PathBuf::from(beside)
}

fn write_with_retries(path: &Path, value: &Value) -> Result<(), DiskError> {
    let folder = path.parent().unwrap_or(path);
    LocalDisk.create_folder(folder).map_err(|source| DiskError {
        syscall: Syscall::Mkdir,
        path: folder.to_path_buf(),
        target: None,
        source,
    })?;
    for delay in RENAME_RETRY_DELAYS {
        match atomic_write_json(&LocalDisk, path, value) {
            Err(error) if is_rename_onto_held_file(&error) => thread::sleep(delay),
            settled => return settled,
        }
    }
    atomic_write_json(&LocalDisk, path, value)
}

/// `src/main/open-reads.ts`, without counting the reads. A check of the settings in the background can read a
/// file while it is written. Windows then refuses the rename, and the write tries again (`RENAME_RETRY_DELAYS`).
pub struct NoOpenReads;

impl OpenReads for NoOpenReads {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let path = path.to_path_buf();
        Box::pin(async move { tokio::fs::read(path).await })
    }

    fn is_rename_blocked(&self, _path: &Path) -> bool {
        false
    }

    fn blocking_rename(&self, _path: &Path) -> Option<Later<()>> {
        None
    }
}

/// Watches a file by looking at its size and time. `FileWatcher` of `src/main/pty/readers/file-watcher.ts`
/// asks the system too, and takes this one's place.
pub struct LookingWatcher {
    pub runtime: Handle,
}

struct Watching(tokio::task::AbortHandle);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl FileWatching for LookingWatcher {
    fn watch(
        &self,
        file: &Path,
        debounce: Duration,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        let file = file.to_path_buf();
        // Taken now and not in the task, or a change right after the call would go unseen.
        let mut seen = LocalDisk.stamp(&file).ok();
        let looking = self.runtime.spawn(async move {
            let mut changed_at: Option<Instant> = None;
            loop {
                let wait = changed_at.map_or(LOOK_EVERY, |_| debounce.min(LOOK_EVERY));
                tokio::time::sleep(wait).await;
                let looked = file.clone();
                let look = tokio::task::spawn_blocking(move || LocalDisk.stamp(&looked).ok());
                let now = look.await.ok().flatten();
                if now != seen {
                    seen = now;
                    changed_at = Some(Instant::now());
                } else if changed_at.is_some_and(|changed_at| changed_at.elapsed() >= debounce) {
                    changed_at = None;
                    on_change();
                }
            }
        });
        Box::new(Watching(looking.abort_handle()))
    }
}

/// Every project is on this computer.
pub struct NoHosts;

impl HostTeamFiles for NoHosts {
    fn place_of(&self, _project: &Path) -> Option<HostTeamFile> {
        None
    }

    fn read(&self, _place: &HostTeamFile) -> Later<HostTeamRead> {
        Box::pin(async { HostTeamRead::Unreachable(None) })
    }

    fn write(
        &self,
        _place: &HostTeamFile,
        _content: String,
        _expected: Option<String>,
    ) -> Later<HostTeamWrite> {
        Box::pin(async { HostTeamWrite::Failed(None) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_guarded_write_makes_the_folder_and_says_when_it_fails() {
        let folder = tempfile::tempdir().unwrap();
        let writer = GuardedWrite {
            notices: Arc::new(WriteFailureNotices::new(Arc::new(Log))),
        };
        let file = folder.path().join("a").join("config.json");
        assert!(writer.write_json(&file, &json!({ "one": 1 }), "config"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\n  \"one\": 1\n}\n");

        let below_a_file = file.join("config.json");
        assert!(!writer.write_json(&below_a_file, &json!({}), "config"));
        let left: Vec<_> = fs::read_dir(folder.path().join("a")).unwrap().collect();
        assert_eq!(left.len(), 1, "no second file is left");
    }

    #[tokio::test]
    async fn a_watcher_calls_once_a_change_is_old_enough_and_stops_when_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("kangentic.json");
        let calls = Arc::new(AtomicUsize::new(0));
        let watcher = LookingWatcher {
            runtime: Handle::current(),
        };
        let heard = Arc::clone(&calls);
        let count = move || {
            heard.fetch_add(1, Ordering::SeqCst);
        };
        let watching = watcher.watch(&file, Duration::from_millis(50), Box::new(count));
        fs::write(&file, "{}").unwrap();
        let heard = async {
            while calls.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), heard)
            .await
            .unwrap();
        drop(watching);
        fs::write(&file, "{ }").unwrap();
        tokio::time::sleep(LOOK_EVERY + Duration::from_millis(300)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
