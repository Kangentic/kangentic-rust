//! Writes a small JSON file whole, and reports instead of failing (`safe-write.ts`).
//!
//! The content goes to a second file first, which then takes the place of the old one. So a crash in the middle leaves
//! the old file. Those who call this have nobody to hand an error to: a timer, or a message that wants no answer.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kangentic_config::config::{WriteFailureNotices, is_rename_onto_held_file};
use kangentic_config::disk::{Disk as _, DiskError, LocalDisk, Syscall};
use kangentic_config::outside::{ReportTags, SafeWrite};
use kangentic_shared_domain::js::stringify_pretty;
use serde_json::Value;

/// How long to wait before each new try, while another program holds the file on Windows. The wait blocks the caller.
const RENAME_RETRY_DELAYS: [Duration; 2] = [Duration::from_millis(25), Duration::from_millis(75)];

/// The disk calls of a write.
pub trait JsonDisk: Send + Sync {
    /// Makes a folder and those above it.
    ///
    /// # Errors
    /// When the disk refuses.
    fn create_folder(&self, path: &Path) -> io::Result<()>;

    /// `mode` is the rights of a new file on macOS and Linux.
    ///
    /// # Errors
    /// When the disk refuses.
    fn write(&self, path: &Path, content: &[u8], mode: Option<u32>) -> Result<(), DiskError>;

    /// # Errors
    /// When the disk refuses.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// # Errors
    /// When the disk refuses.
    fn remove(&self, path: &Path) -> io::Result<()>;

    /// Blocks the thread this long.
    fn wait(&self, time: Duration);
}

/// This computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalJsonDisk;

impl JsonDisk for LocalJsonDisk {
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        LocalDisk.create_folder(path)
    }

    #[cfg(unix)]
    fn write(&self, path: &Path, content: &[u8], mode: Option<u32>) -> Result<(), DiskError> {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;

        let Some(mode) = mode else {
            return LocalDisk.write(path, content);
        };
        let failed = |syscall| {
            move |source| DiskError {
                syscall,
                path: path.to_path_buf(),
                target: None,
                source,
            }
        };
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(path)
            .map_err(failed(Syscall::Open))?;
        file.write_all(content).map_err(failed(Syscall::Write))
    }

    #[cfg(not(unix))]
    fn write(&self, path: &Path, content: &[u8], _mode: Option<u32>) -> Result<(), DiskError> {
        LocalDisk.write(path, content)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        LocalDisk.rename(from, to)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// How one file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    pub mode: Option<u32>,
    /// False for a caller that does not own the folder. A missing one is then a failure.
    pub create_folder: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            mode: None,
            create_folder: true,
        }
    }
}

/// Writes JSON files, and tells the notices how it went.
pub struct JsonFiles {
    disk: Arc<dyn JsonDisk>,
    notices: Arc<WriteFailureNotices>,
    process_id: u32,
}

impl JsonFiles {
    #[must_use]
    pub fn new(disk: Arc<dyn JsonDisk>, notices: Arc<WriteFailureNotices>) -> Self {
        Self {
            disk,
            notices,
            process_id: std::process::id(),
        }
    }

    /// `safeWriteJson(filePath, value, source, options)`. False when the file was not written, which is reported by
    /// then.
    pub fn write(&self, path: &Path, value: &Value, source: &str, options: WriteOptions) -> bool {
        let temporary = self.temporary_path(path);
        match self.replace(path, &temporary, value, options) {
            Ok(()) => {
                self.notices.worked(source);
                true
            }
            Err(error) => {
                // There may be nothing to remove, and the first error is the one that counts.
                let _ = self.disk.remove(&temporary);
                self.notices.failed(&error, source, ReportTags::new());
                false
            }
        }
    }

    fn temporary_path(&self, path: &Path) -> PathBuf {
        let mut name = OsString::from(path);
        name.push(format!(".tmp.{}", self.process_id));
        name.into()
    }

    fn replace(
        &self,
        path: &Path,
        temporary: &Path,
        value: &Value,
        options: WriteOptions,
    ) -> Result<(), DiskError> {
        if options.create_folder {
            let folder = path.parent().unwrap_or(path);
            self.disk
                .create_folder(folder)
                .map_err(|source| DiskError {
                    syscall: Syscall::Mkdir,
                    path: folder.to_path_buf(),
                    target: None,
                    source,
                })?;
        }
        let content = format!("{}\n", stringify_pretty(value));
        self.disk
            .write(temporary, content.as_bytes(), options.mode)?;
        let mut delays = RENAME_RETRY_DELAYS.into_iter();
        loop {
            let Err(source) = self.disk.rename(temporary, path) else {
                return Ok(());
            };
            let error = DiskError {
                syscall: Syscall::Rename,
                path: temporary.to_path_buf(),
                target: Some(path.to_path_buf()),
                source,
            };
            match delays.next() {
                Some(delay) if is_rename_onto_held_file(&error) => self.disk.wait(delay),
                _ => return Err(error),
            }
        }
    }
}

impl SafeWrite for JsonFiles {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool {
        self.write(path, value, source, WriteOptions::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_config::outside::{ErrorReports, HandledReport, ReportLevel};
    use kangentic_port_fixtures::load;
    use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Sent(Mutex<Vec<HandledReport>>);

    impl ErrorReports for Sent {
        fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}

        fn send(&self, report: HandledReport) {
            self.0.lock().unwrap().push(report);
        }
    }

    #[derive(Default)]
    struct State {
        files: BTreeMap<String, String>,
        /// The answers of the next renames. None is one that works.
        renames: Vec<Option<io::ErrorKind>>,
        refuses_write: bool,
        refuses_folder: bool,
        /// A write ends after half of the text.
        breaks_off: bool,
        refuses_remove: bool,
        waited: Vec<u64>,
        removed: usize,
        folders: Vec<String>,
        modes: Vec<Option<u32>>,
    }

    #[derive(Default)]
    struct MemoryDisk(Mutex<State>);

    fn text(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    impl JsonDisk for MemoryDisk {
        fn create_folder(&self, path: &Path) -> io::Result<()> {
            let mut state = self.0.lock().unwrap();
            if state.refuses_folder {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            state.folders.push(text(path));
            Ok(())
        }

        fn write(&self, path: &Path, content: &[u8], mode: Option<u32>) -> Result<(), DiskError> {
            let mut state = self.0.lock().unwrap();
            if state.refuses_write {
                return Err(DiskError {
                    syscall: Syscall::Open,
                    path: path.to_path_buf(),
                    target: None,
                    source: io::ErrorKind::StorageFull.into(),
                });
            }
            if state.breaks_off {
                let half = String::from_utf8(content[..content.len() / 2].to_vec()).unwrap();
                state.files.insert(text(path), half);
                return Err(DiskError {
                    syscall: Syscall::Write,
                    path: path.to_path_buf(),
                    target: None,
                    source: io::ErrorKind::StorageFull.into(),
                });
            }
            state.modes.push(mode);
            state
                .files
                .insert(text(path), String::from_utf8(content.to_vec()).unwrap());
            Ok(())
        }

        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            let mut state = self.0.lock().unwrap();
            if !state.renames.is_empty()
                && let Some(kind) = state.renames.remove(0)
            {
                return Err(kind.into());
            }
            let content = state.files.remove(&text(from)).unwrap();
            state.files.insert(text(to), content);
            Ok(())
        }

        fn remove(&self, path: &Path) -> io::Result<()> {
            let mut state = self.0.lock().unwrap();
            state.removed += 1;
            if state.refuses_remove {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            state.files.remove(&text(path));
            Ok(())
        }

        fn wait(&self, time: Duration) {
            let time = u64::try_from(time.as_millis()).unwrap();
            self.0.lock().unwrap().waited.push(time);
        }
    }

    struct Rig {
        disk: Arc<MemoryDisk>,
        sent: Arc<Sent>,
        files: JsonFiles,
    }

    fn rig(state: State) -> Rig {
        let disk = Arc::new(MemoryDisk(Mutex::new(state)));
        let sent = Arc::new(Sent::default());
        let notices = Arc::new(WriteFailureNotices::new(sent.clone()));
        Rig {
            files: JsonFiles::new(disk.clone(), notices),
            disk,
            sent,
        }
    }

    impl Rig {
        fn write(&self) -> bool {
            self.files.write_json(
                Path::new("/data/state.json"),
                &json!({ "a": 1 }),
                "test-state",
            )
        }

        fn reported(&self) -> Vec<String> {
            let sent = self.sent.0.lock().unwrap();
            sent.iter().map(|report| report.message.clone()).collect()
        }
    }

    #[test]
    fn writes_what_the_original_writes() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "safe-write-json") {
            let rig = rig(State {
                files: case.files().clone(),
                ..State::default()
            });
            let path: String = case.argument(0);
            let written = rig.files.write(
                Path::new(&path),
                &case.argument(1),
                "test-state",
                WriteOptions::default(),
            );
            case.assert_returns(&written);
            case.assert_files(&rig.disk.0.lock().unwrap().files);
        }
    }

    #[test]
    fn passes_the_mode_on_and_makes_a_folder_only_when_asked() {
        let rig = rig(State::default());
        let path = Path::new("/data/deep/state.json");
        let options = WriteOptions {
            mode: Some(0o600),
            create_folder: false,
        };
        assert!(rig.files.write(path, &json!(1), "test-state", options));
        assert!(rig.write());
        let state = rig.disk.0.lock().unwrap();
        assert_eq!(state.modes, [Some(0o600), None]);
        assert_eq!(state.folders, ["/data"]);
    }

    #[test]
    fn waits_for_a_held_file_on_windows_only() {
        let held = Some(io::ErrorKind::PermissionDenied);
        let rig = rig(State {
            renames: vec![held, held, None],
            ..State::default()
        });
        assert_eq!(rig.write(), cfg!(windows));
        let waited: &[u64] = if cfg!(windows) { &[25, 75] } else { &[] };
        assert_eq!(rig.disk.0.lock().unwrap().waited, waited);
        assert_eq!(rig.reported().len(), usize::from(!cfg!(windows)));
    }

    #[test]
    fn gives_up_on_a_file_that_stays_held_and_reports_it_once() {
        let rig = rig(State {
            files: BTreeMap::from([("/data/state.json".to_owned(), "old".to_owned())]),
            renames: vec![Some(io::ErrorKind::PermissionDenied); 6],
            ..State::default()
        });
        assert!(!rig.write());
        assert!(!rig.write());
        let state = rig.disk.0.lock().unwrap();
        assert_eq!(state.files.get("/data/state.json").unwrap(), "old");
        assert_eq!(state.files.len(), 1);
        assert_eq!(state.removed, 2);
        drop(state);
        assert_eq!(rig.reported(), ["EACCES: rename failed"]);
    }

    #[test]
    fn a_write_that_breaks_off_leaves_the_earlier_file_whole() {
        let earlier = BTreeMap::from([("/data/state.json".to_owned(), "old".to_owned())]);
        let rig = rig(State {
            files: earlier.clone(),
            breaks_off: true,
            ..State::default()
        });
        assert!(!rig.write());
        assert_eq!(rig.disk.0.lock().unwrap().files, earlier);
        assert_eq!(rig.reported(), ["ENOSPC: write failed"]);
    }

    #[test]
    fn tries_no_other_failure_again() {
        let rig = rig(State {
            renames: vec![Some(io::ErrorKind::NotFound)],
            ..State::default()
        });
        assert!(!rig.write());
        assert!(rig.disk.0.lock().unwrap().waited.is_empty());
        assert_eq!(rig.reported(), ["ENOENT: rename failed"]);
        // It works again, so the next failure is told again.
        assert!(rig.write());
        rig.disk.0.lock().unwrap().renames = vec![Some(io::ErrorKind::NotFound)];
        assert!(!rig.write());
        assert_eq!(rig.reported().len(), 2);
    }

    #[test]
    fn reports_the_first_error_when_the_clean_up_fails_too() {
        for refuses_remove in [true, false] {
            let rig = rig(State {
                refuses_write: true,
                refuses_remove,
                ..State::default()
            });
            assert!(!rig.write());
            assert_eq!(rig.reported(), ["ENOSPC: open failed"]);
            assert_eq!(rig.disk.0.lock().unwrap().removed, 1);
        }
    }

    #[test]
    fn a_folder_that_cannot_be_made_stops_the_write_and_is_reported() {
        let rig = rig(State {
            refuses_folder: true,
            ..State::default()
        });
        assert!(!rig.write());
        assert!(rig.disk.0.lock().unwrap().files.is_empty());
        assert_eq!(rig.reported(), ["EACCES: mkdir failed"]);
    }

    /// Another program needs real time to let go of a file, so a new try right away would fail again.
    #[test]
    fn the_real_disk_waits_as_long_as_it_is_told() {
        let before = std::time::Instant::now();
        LocalJsonDisk.wait(Duration::from_millis(25));
        assert!(before.elapsed() >= Duration::from_millis(25));
    }

    #[test]
    fn writes_on_the_real_disk() {
        let folder = tempfile::tempdir().unwrap();
        let sent = Arc::new(Sent::default());
        let notices = Arc::new(WriteFailureNotices::new(sent.clone()));
        let files = JsonFiles::new(Arc::new(LocalJsonDisk), notices);
        let path = folder.path().join("deep/state.json");
        let private = WriteOptions {
            mode: Some(0o600),
            create_folder: false,
        };
        assert!(!files.write(&path, &json!({}), "test-state", private));
        assert!(!folder.path().join("deep").exists());
        assert_eq!(sent.0.lock().unwrap()[0].message, "ENOENT: open failed");

        assert!(files.write_json(&path, &json!({ "a": [] }), "test-state"));
        assert!(files.write(&path, &json!({ "a": 2 }), "test-state", private));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{\n  \"a\": 2\n}\n"
        );
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
