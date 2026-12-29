//! The disk the model files are on.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use crate::node_error::NodeError;
use kangentic_shared_domain::missing_file::is_not_found;

/// What the downloads need from a disk. Every call may block.
pub trait ModelDisk: Send + Sync {
    fn exists(&self, path: &Path) -> bool;
    /// Creates a folder and those above it. One that is there already is fine.
    fn create_folders(&self, path: &Path) -> io::Result<()>;
    /// Creates a file, or empties it. Dropping the writer closes it.
    fn create_file(&self, path: &Path) -> io::Result<Box<dyn Write + Send>>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// Removes a folder with all that is in it. One that is not there is fine.
    fn remove_tree(&self, path: &Path) -> io::Result<()>;
}

/// The real disk.
pub struct SystemDisk;

impl ModelDisk for SystemDisk {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn create_folders(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn create_file(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        Ok(Box::new(fs::File::create(path)?))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        match fs::remove_dir_all(path) {
            Err(error) if is_not_found(&error) => Ok(()),
            outcome => outcome,
        }
    }
}

/// Runs disk work on a thread that may block.
pub(crate) async fn blocking<Output: Send + 'static>(
    work: impl FnOnce() -> Output + Send + 'static,
) -> Result<Output, NodeError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| NodeError::plain(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_removed_whole_and_one_that_is_gone_is_fine() {
        let folder = tempfile::tempdir().unwrap();
        let (model, other) = (folder.path().join("model"), folder.path().join("other"));
        for file in [model.join("deep/weights.onnx"), other.join("tokens.txt")] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "text").unwrap();
        }
        SystemDisk.remove_tree(&model).unwrap();
        SystemDisk.remove_tree(&model).unwrap();
        assert!(!model.exists() && other.join("tokens.txt").exists());
    }
}
