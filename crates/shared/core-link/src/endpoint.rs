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
    _file: File,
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
        Ok(()) => Ok(Lock { _file: file }),
        Err(TryLockError::WouldBlock) => Err(LinkError::AlreadyRunning { role }),
        Err(TryLockError::Error(source)) => Err(source.into()),
    }
}
