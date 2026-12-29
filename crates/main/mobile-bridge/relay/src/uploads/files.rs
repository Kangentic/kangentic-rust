//! What uploads need of the disk past [`Files`].

use std::fs;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

use kangentic_analytics::outside::{Files, SystemFiles};
use kangentic_shared_domain::missing_file::is_not_found;

pub trait UploadFiles: Files {
    /// The names in a folder.
    ///
    /// # Errors
    /// When the folder cannot be read, one that is missing included.
    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>>;

    /// Writes into a file that is there, over what it holds from `offset` on.
    ///
    /// # Errors
    /// When the file is missing or cannot be written.
    fn write_at(&self, path: &Path, offset: u64, bytes: &[u8]) -> io::Result<()>;

    /// Deletes a folder and what is in it, and no folder a link in it points at. A folder that is missing is
    /// no error.
    ///
    /// # Errors
    /// When part of it cannot be deleted.
    fn remove_folder(&self, folder: &Path) -> io::Result<()>;
}

impl UploadFiles for SystemFiles {
    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    fn write_at(&self, path: &Path, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let mut file = fs::OpenOptions::new().write(true).open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(bytes)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        match fs::remove_dir_all(folder) {
            Err(error) if is_not_found(&error) => Ok(()),
            removed => removed,
        }
    }
}

/// Does `work` on a thread that may wait for the disk.
pub(super) async fn on_disk<Answer: Send + 'static>(
    files: &Arc<dyn UploadFiles>,
    work: impl FnOnce(&dyn UploadFiles) -> io::Result<Answer> + Send + 'static,
) -> io::Result<Answer> {
    let files = Arc::clone(files);
    tokio::task::spawn_blocking(move || work(&*files))
        .await
        .unwrap_or_else(|stopped| Err(io::Error::other(stopped)))
}
