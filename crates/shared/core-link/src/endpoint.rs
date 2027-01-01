//! Where a long-lived process listens, and how only one of each runs for a data folder.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use kangentic_run_guard::RunGuard;

use crate::error::LinkError;
use crate::message::Role;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as platform;
#[cfg(windows)]
use self::windows as platform;

pub(crate) use platform::{ClientStream, Listener, ServerStream};

/// The process that holds this is the only one in its role for the data folder. The system lets go of
/// it when the process ends, however it ends, so a crash leaves nothing to clean up.
#[derive(Debug)]
pub(crate) struct Lock {
    file: File,
}

impl Drop for Lock {
    /// Closing the file is not enough on Linux and macOS. A process that this one starts just now has a copy of it until it
    /// runs its program, and the next in this role would find the lock still held. When this fails, closing lets go of it.
    fn drop(&mut self) {
        // Closing the file lets go of it too.
        let _ = self.file.unlock();
    }
}

/// Become the one process in this role, and start listening.
pub(crate) fn claim(guard: &RunGuard, role: Role) -> Result<(Lock, Listener), LinkError> {
    fs::create_dir_all(guard.data_dir())?;
    let data_dir = resolved(guard)?;
    let lock = lock(&data_dir.join(format!("{role}.lock")), role)?;
    let listener = Listener::bind(&data_dir, role)?;
    Ok((lock, listener))
}

/// Reach the process in this role, if it runs.
pub(crate) async fn connect(guard: &RunGuard, role: Role) -> Result<ClientStream, LinkError> {
    platform::connect(&resolved(guard)?, role).await
}

/// The program of the process in this role, if one runs. Linux adds ` (deleted)` to the path of one whose file is gone.
#[cfg(target_os = "linux")]
pub async fn program_of(guard: &RunGuard, role: Role) -> Option<PathBuf> {
    let process = platform::process(&resolved(guard).ok()?, role).await?;
    // It has just ended.
    fs::read_link(format!("/proc/{process}/exe")).ok()
}

/// The data folder, spelled as the disk spells it, so both ends work out the same name. The folder may
/// have been made after `guard` was, so it is checked again.
fn resolved(guard: &RunGuard) -> Result<PathBuf, LinkError> {
    Ok(RunGuard::new(guard.data_dir())?.data_dir().to_path_buf())
}

fn lock(path: &Path, role: Role) -> Result<Lock, LinkError> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Lock { file }),
        Err(TryLockError::WouldBlock) => Err(LinkError::AlreadyRunning { role }),
        Err(TryLockError::Error(source)) => Err(source.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_of_the_file_in_another_process_does_not_keep_the_role() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("core.lock");
        let first = lock(&path, Role::Core).unwrap();
        let _copy = first.file.try_clone().unwrap();
        assert!(lock(&path, Role::Core).is_err());
        drop(first);
        lock(&path, Role::Core).unwrap();
    }
}
