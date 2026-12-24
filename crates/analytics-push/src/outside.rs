//! What this crate reaches outside the process for. The logic takes the traits, and the tests pass fakes.

use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// A failure from something another crate owns.
pub type BoxError = Box<dyn Error + Send + Sync>;

/// The system the app runs on. The app ships for these three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    /// The one this program was built for.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// Its name in Node's `process.platform`.
    #[must_use]
    pub const fn node_name(self) -> &'static str {
        match self {
            Self::Windows => "win32",
            Self::MacOs => "darwin",
            Self::Linux => "linux",
        }
    }
}

/// The time, in milliseconds since 1970.
pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

/// This computer's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
            .unwrap_or(0)
    }
}

/// Small files, read and written whole.
pub trait Files: Send + Sync {
    /// # Errors
    /// When the file cannot be read.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// # Errors
    /// When the file cannot be written, its folder being missing included.
    fn write(&self, path: &Path, text: &str) -> io::Result<()>;

    /// Makes the folder and the ones above it.
    ///
    /// # Errors
    /// When one of them cannot be made.
    fn create_folder(&self, path: &Path) -> io::Result<()>;

    /// Moves a file, over one that is there.
    ///
    /// # Errors
    /// When it cannot be moved.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
}

/// This computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFiles;

impl Files for SystemFiles {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        fs::write(path, text)
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

/// `fs.readFileSync(path, 'utf-8')` and `JSON.parse`. `None` for a file that is missing or is not JSON.
pub(crate) fn read_json(files: &dyn Files, path: &Path) -> Option<Value> {
    json_from(&files.read(path).ok()?)
}

/// Bytes as the original reads a JSON file. A byte order mark makes it unreadable, as it does there.
pub(crate) fn json_from(bytes: &[u8]) -> Option<Value> {
    kangentic_mobile_protocol::wire::json_value::parse_json(&String::from_utf8_lossy(bytes)).ok()
}
