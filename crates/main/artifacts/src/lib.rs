//! The pages agents make: their versions on disk, the local server that shows them, and their pictures.
//!
//! [`store::LocalArtifactStore`] keeps the versions, through [`files::ArtifactFs`], which is this computer's disk
//! or a host's.
//!
//! [`artifacts`] keeps the links and pages of a task, and runs the Design agent that draws them. [`pictures::picture`] makes a
//! PNG of an HEIC file or a bitmap.
//!
//! Work that has begun is not meant to be dropped halfway, because a save would leave its copy behind. Run it
//! in a task of its own where the caller can go away.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::error::{Result, failed};

pub mod actions;
pub mod artifacts;
pub mod board_script;
pub mod canvas;
pub mod delivery;
pub mod design_kit;
pub mod error;
pub mod files;
mod js;
pub mod listeners;
pub mod originals;
pub mod outside;
pub mod page;
pub mod pictures;
pub mod publish;
pub mod server;
pub mod service;
pub mod store;

/// Lock a mutex. A panic under it is the panic's own problem, because nothing here leaves half a change behind.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs work that blocks on tokio's threads for it.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(error) => Err(failed(&error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use crate::error::Result;

    #[tokio::test]
    #[should_panic(expected = "the disk is broken")]
    async fn a_panic_in_work_that_blocks_reaches_whoever_asked() {
        // It never answers, so there is nothing to look at.
        let _ = super::blocking(|| -> Result<()> { panic!("the disk is broken") }).await;
    }
}
