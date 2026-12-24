//! The pages agents make: their versions on disk, the local server that shows them, and their pictures.
//!
//! [`store::LocalArtifactStore`] keeps the versions, through [`files::ArtifactFs`], which is this computer's disk
//! or a host's.
//!
//! Work that has begun is not meant to be dropped halfway, because a save would leave its copy behind. Run it
//! in a task of its own where the caller can go away.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod blank_canvas;
pub mod canvas_manifest_file;
pub mod error;
pub mod files;
mod js;
pub mod kit_folders;
pub mod listeners;
pub mod markup_lines;
pub mod originals;
pub mod outside;
pub mod picture_size;
pub mod service;
pub mod store;

/// Lock a mutex. A panic under it is the panic's own problem: nothing here leaves half a change behind.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
