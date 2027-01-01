//! `claude-json-lock.ts`: the lock on `~/.claude.json`, and where that file is.
//!
//! The app's own writes go one after the other. Claude writes the file too, from every session, under a lock that is a
//! folder, `<file>.lock`, and old after ten seconds. A write between Claude's read and its write would bring back what
//! Claude just took out, so the app takes the same lock.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir};
use kangentic_agent_launch::accounts::FileLock;
use kangentic_agent_launch::folders::SerialLock;
use kangentic_shared_domain::js;
use tokio::time::{Instant, sleep};

use crate::Machine;

/// When a lock is one its holder left behind.
pub const CLAUDE_JSON_LOCK_STALE_MS: i64 = 10_000;
/// How long a writer waits. A lock that was left behind is old before that.
pub const CLAUDE_JSON_LOCK_BUDGET: Duration = Duration::from_secs(12);
const RETRY_LADDER_MS: [u64; 5] = [50, 100, 200, 400, 800];
const RETRY_CAP_MS: u64 = 1000;

/// Why the lock was not taken. The write is then left out, as Claude leaves out its own.
#[derive(Debug, thiserror::Error)]
pub enum ClaudeJsonLockError {
    /// Somebody else held it all the time.
    #[error("Lock file is already being held: {lock_path}")]
    Held { lock_path: String },
    /// Windows refused to make it all the time. It does that for a folder that was just removed.
    #[error("Lock file could not be taken (mkdir refused: EPERM): {lock_path}")]
    Refused {
        lock_path: String,
        #[source]
        refusal: io::Error,
    },
    /// It cannot be made at all.
    #[error(transparent)]
    Disk(#[from] io::Error),
}

impl ClaudeJsonLockError {
    /// `isClaudeJsonLockError(error)`: the wait for the lock ran out, so the write is only left out.
    #[must_use]
    pub const fn is_timeout(&self) -> bool {
        matches!(self, Self::Held { .. } | Self::Refused { .. })
    }
}

/// `~/.claude`: Claude's home without `CLAUDE_CONFIG_DIR`.
#[must_use]
pub fn builtin_claude_home_dir(machine: &Machine) -> String {
    machine.join(&[&machine.home, ".claude"])
}

/// Claude's own home on this computer: the folder `CLAUDE_CONFIG_DIR` names, or `~/.claude`.
#[must_use]
pub fn claude_home_dir(machine: &Machine) -> String {
    let inherited = machine.variable("CLAUDE_CONFIG_DIR").unwrap_or_default();
    match js::trim(&inherited) {
        "" => builtin_claude_home_dir(machine),
        inherited => machine.platform.resolve(&[inherited]),
    }
}

/// Whether this is `~/.claude` itself. Windows does not tell capital letters apart.
#[must_use]
pub fn is_default_claude_home(machine: &Machine, home: &str) -> bool {
    let (home, builtin) = (
        machine.platform.resolve(&[home]),
        builtin_claude_home_dir(machine),
    );
    if machine.platform.is_windows() {
        home.to_lowercase() == builtin.to_lowercase()
    } else {
        home == builtin
    }
}

/// `.claude.json` is beside `~/.claude`, and inside any other home.
#[must_use]
pub fn claude_state_path_for_home(machine: &Machine, home: &str) -> String {
    let folder = if is_default_claude_home(machine, home) {
        &machine.home
    } else {
        home
    };
    machine.join(&[folder, ".claude.json"])
}

/// The `.claude.json` a Claude reads: this computer's, or the one of the distro it is installed in. For a remote host it
/// is this computer's copy, never the host's own file.
#[must_use]
pub fn claude_json_path(machine: &Machine, place: Option<&CliPlace>) -> String {
    match place {
        Some(place) => machine.join(&[cli_home_dir(Some(place), &machine.home), ".claude.json"]),
        None => claude_state_path_for_home(machine, &claude_home_dir(machine)),
    }
}

fn lock_path_of(json_path: &str) -> String {
    format!("{json_path}.lock")
}

#[must_use]
pub fn claude_json_lock_path(machine: &Machine, place: Option<&CliPlace>) -> String {
    lock_path_of(&claude_json_path(machine, place))
}

/// `rmSync(path, { recursive: true, force: true })`, which takes a plain file as well.
fn remove_lock(machine: &Machine, lock_path: &str) -> io::Result<()> {
    let disk = &machine.disk;
    disk.remove_tree(lock_path)
        .or_else(|error| disk.remove_file(lock_path).map_err(|_| error))
}

fn release(machine: &Machine, lock_path: &str) {
    if let Err(error) = remove_lock(machine, lock_path) {
        tracing::warn!("[CLAUDE_JSON_LOCK] Could not release {lock_path}: {error}");
    }
}

/// The lock on one file. It goes when this does.
struct HeldLock {
    machine: Machine,
    lock_path: String,
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        release(&self.machine, &self.lock_path);
    }
}

/// One try to make the folder.
enum Attempt {
    Taken,
    Held,
    Refused(io::Error),
}

/// A lock that was left behind is removed, and then the next try follows at once.
fn attempt(machine: &Machine, lock_path: &str) -> io::Result<Attempt> {
    loop {
        match machine.disk.create_private_directory(lock_path) {
            Ok(()) => return Ok(Attempt::Taken),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            // Whether it is old says nothing here: it may be on its way out.
            Err(error)
                if machine.platform.is_windows()
                    && error.kind() == io::ErrorKind::PermissionDenied =>
            {
                return Ok(Attempt::Refused(error));
            }
            Err(error) => return Err(error),
        }
        let oldest_ns = i128::from(machine.clock.now_ms() - CLAUDE_JSON_LOCK_STALE_MS) * 1_000_000;
        let is_stale = machine
            .disk
            .stat(lock_path)
            .is_ok_and(|stat| stat.modified_ns < oldest_ns);
        if !is_stale || remove_lock(machine, lock_path).is_err() {
            return Ok(Attempt::Held);
        }
    }
}

/// The lock on every `.claude.json`. The app has one, and a clone of it is the same one.
#[derive(Clone)]
pub struct ClaudeJsonLock {
    machine: Machine,
    in_process: Arc<SerialLock>,
}

impl fmt::Debug for ClaudeJsonLock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeJsonLock")
            .finish_non_exhaustive()
    }
}

impl ClaudeJsonLock {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            in_process: Arc::default(),
        }
    }

    /// Reads, changes and writes the `.claude.json` of [`claude_json_path`]. The work has to read inside, never before.
    ///
    /// # Errors
    /// When the lock is not taken. The work was not done then.
    pub async fn with_lock<Work: Future>(
        &self,
        place: Option<&CliPlace>,
        work: Work,
    ) -> Result<Work::Output, ClaudeJsonLockError> {
        self.with_file_lock(&claude_json_path(&self.machine, place), work)
            .await
    }

    /// [`Self::with_lock`] for the file of an account. All files share one line of the app's own writers.
    ///
    /// # Errors
    /// When the lock is not taken. The work was not done then.
    pub async fn with_file_lock<Work: Future>(
        &self,
        json_path: &str,
        work: Work,
    ) -> Result<Work::Output, ClaudeJsonLockError> {
        let guarded = async {
            let held = self.acquire(lock_path_of(json_path)).await?;
            let answer = work.await;
            self.machine.blocking(move |_| drop(held)).await;
            Ok(answer)
        };
        self.in_process.run(guarded).await
    }

    /// [`Self::with_file_lock`] as an account's entry takes it.
    #[must_use]
    pub fn file_lock(&self) -> FileLock {
        let lock = self.clone();
        Arc::new(move |json_path, work| {
            let (lock, json_path) = (lock.clone(), json_path.to_owned());
            Box::pin(async move { lock.with_file_lock(&json_path, work).await? })
        })
    }

    async fn acquire(&self, lock_path: String) -> Result<HeldLock, ClaudeJsonLockError> {
        let started_at = Instant::now();
        let mut waits = RETRY_LADDER_MS.into_iter();
        loop {
            let path = lock_path.clone();
            // The lock is made and given away on the same thread, so nobody who stops waiting leaves it behind.
            let tried = self.machine.blocking(move |machine| {
                attempt(machine, &path).map(|attempt| match attempt {
                    Attempt::Taken => Ok(HeldLock {
                        machine: machine.clone(),
                        lock_path: path,
                    }),
                    other => Err(other),
                })
            });
            let failed = match tried.await? {
                Ok(held) => return Ok(held),
                Err(failed) => failed,
            };
            if started_at.elapsed() >= CLAUDE_JSON_LOCK_BUDGET {
                return Err(match failed {
                    Attempt::Refused(refusal) => {
                        ClaudeJsonLockError::Refused { lock_path, refusal }
                    }
                    Attempt::Taken | Attempt::Held => ClaudeJsonLockError::Held { lock_path },
                });
            }
            sleep(Duration::from_millis(waits.next().unwrap_or(RETRY_CAP_MS))).await;
        }
    }
}
