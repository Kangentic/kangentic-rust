//! A file that one process holds as long as it needs it. The system lets go of it however that process ends.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::Path;

#[derive(Debug)]
pub struct HeldFile {
    file: File,
}

impl HeldFile {
    /// `None` while somebody else holds it.
    pub fn if_free(path: &Path) -> io::Result<Option<Self>> {
        let file = file_at(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Waits until nobody else holds it.
    pub fn when_free(path: &Path) -> io::Result<Self> {
        let file = file_at(path)?;
        file.lock()?;
        Ok(Self { file })
    }

    /// Puts this text in it. Others can read it only once it is let go.
    pub fn write(&self, text: &str) -> io::Result<()> {
        self.file.set_len(0)?;
        (&self.file).write_all(text.as_bytes())
    }
}

impl Drop for HeldFile {
    /// Closing the file is not enough on Linux and macOS. A process that this one starts just now has a copy of it until it
    /// runs its program, and the next who asks would find it still held. When this fails, closing lets go of it.
    fn drop(&mut self) {
        // Closing the file lets go of it too, a moment later.
        let _ = self.file.unlock();
    }
}

fn file_at(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holds_it_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("held");
        let first = HeldFile::when_free(&path).unwrap();
        assert!(HeldFile::if_free(&path).unwrap().is_none());
        assert!(
            HeldFile::if_free(&folder.path().join("another"))
                .unwrap()
                .is_some()
        );
        drop(first);
        assert!(HeldFile::if_free(&path).unwrap().is_some());
    }

    #[test]
    fn a_copy_of_the_file_in_another_process_does_not_keep_it_held() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("held");
        let first = HeldFile::when_free(&path).unwrap();
        let _copy = first.file.try_clone().unwrap();
        assert!(HeldFile::if_free(&path).unwrap().is_none());
        drop(first);
        assert!(HeldFile::if_free(&path).unwrap().is_some());
    }
}
