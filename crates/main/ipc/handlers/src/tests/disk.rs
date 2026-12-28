//! Files of attachments, in memory. The recorder has the same for the original.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;

use kangentic_db_repositories::AttachmentFiles;
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Disk(pub(super) RefCell<BTreeMap<String, Vec<u8>>>);

impl Disk {
    /// The files with how large each is.
    pub(super) fn contents(&self) -> Value {
        let files = self.0.borrow();
        files
            .iter()
            .map(|(path, bytes)| json!([path, bytes.len()]))
            .collect()
    }
}

pub(super) fn missing(call: &str, path: &str) -> io::Error {
    let text = format!("ENOENT: no such file or directory, {call} '{path}'");
    io::Error::new(io::ErrorKind::NotFound, text)
}

impl AttachmentFiles for Disk {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        if self.0.borrow().contains_key(path) {
            let text = format!("EEXIST: file already exists, mkdir '{path}'");
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, text));
        }
        Ok(())
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.borrow_mut().insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let files = self.0.borrow();
        files
            .get(path)
            .cloned()
            .ok_or_else(|| missing("open", path))
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        let files = self.0.borrow();
        let size = files.get(path).map(|bytes| bytes.len() as u64);
        size.ok_or_else(|| missing("stat", path))
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let removed = self.0.borrow_mut().remove(path);
        removed.map(drop).ok_or_else(|| missing("unlink", path))
    }

    /// Folders are not kept.
    fn remove_folder(&self, path: &str) -> io::Result<()> {
        Err(missing("rmdir", path))
    }

    fn windows_paths(&self) -> bool {
        false
    }
}
