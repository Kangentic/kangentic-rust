//! The pages agents make: their versions on disk, the local server that shows them, and their pictures.
//!
//! [`store::LocalArtifactStore`] keeps the versions, through [`files::ArtifactFs`], which is this computer's disk
//! or a host's.
//!
//! [`artifacts`] keeps the links and pages of a task, and runs the Design agent that draws them. [`picture`] makes a
//! PNG of an HEIC file or a bitmap.
//!
//! Work that has begun is not meant to be dropped halfway, because a save would leave its copy behind. Run it
//! in a task of its own where the caller can go away.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::error::{Result, failed};

pub mod actions;
pub mod answer_turns;
pub mod artifacts;
pub mod blank_canvas;
pub mod board_pick;
pub mod board_script;
pub mod browser;
pub mod builds;
pub mod canvas_manifest_file;
pub mod canvas_sheet;
pub mod delivery;
pub mod delivery_order;
pub mod design_kit;
pub mod drawn_boards;
pub mod error;
pub mod files;
pub mod flat_board;
mod js;
pub mod kit_folders;
pub mod listeners;
pub mod live_link_guests;
pub mod live_page;
pub mod markup_lines;
pub mod messages;
pub mod motion_steps;
pub mod note_input;
pub mod notes_relay;
pub mod originals;
pub mod outside;
pub mod page_copy;
pub mod picture;
pub mod picture_size;
pub mod pictures;
pub mod publish;
pub mod server;
pub mod service;
pub mod source_files;
pub mod stacked_page;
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
