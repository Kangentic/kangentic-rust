//! The files a recording started from, to read. A backslash in a path counts as a slash, as in the recorder.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};

#[derive(Default)]
pub struct RecordedFiles {
    files: BTreeMap<String, String>,
    /// What a look at a path fails with.
    refused: BTreeMap<String, ErrorKind>,
}

impl RecordedFiles {
    pub fn of(files: &BTreeMap<String, String>) -> Self {
        Self {
            files: files.clone(),
            refused: BTreeMap::new(),
        }
    }

    pub fn refuse(mut self, path: &str, kind: ErrorKind) -> Self {
        self.refused.insert(path.to_owned(), kind);
        self
    }

    fn find(&self, path: &str) -> io::Result<&String> {
        let path = path.replace('\\', "/");
        if let Some(kind) = self.refused.get(&path) {
            return Err((*kind).into());
        }
        self.files
            .get(&path)
            .ok_or_else(|| ErrorKind::NotFound.into())
    }
}

impl Files for RecordedFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        Ok(FileStat {
            kind: EntryKind::File,
            size: self.find(path)?.len() as u64,
            modified_ns: 0,
            inode: 1,
            owner: None,
            mode: None,
        })
    }
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        Ok(self.find(path)?.clone().into_bytes())
    }
    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.stat(path)
    }
    fn real_path(&self, _: &str) -> io::Result<String> {
        unreachable!()
    }
    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        unreachable!()
    }
    fn is_executable(&self, _: &str) -> bool {
        unreachable!()
    }
    fn read_start(&self, _: &str, _: usize) -> io::Result<Vec<u8>> {
        unreachable!()
    }
    fn names_in(&self, _: &str) -> io::Result<Vec<String>> {
        unreachable!()
    }
    fn write(&self, _: &str, _: &[u8]) -> io::Result<()> {
        unreachable!()
    }
    fn copy(&self, _: &str, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn remove_file(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn remove_directory(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn remove_tree(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    /// Nobody looks for a folder that was made.
    fn create_directories(&self, path: &str) -> io::Result<()> {
        match self.files.get(&path.replace('\\', "/")) {
            Some(_) => Err(ErrorKind::AlreadyExists.into()),
            None => Ok(()),
        }
    }
    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn make_private(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn create_temp_directory(&self, _: &str) -> io::Result<String> {
        unreachable!()
    }
}
