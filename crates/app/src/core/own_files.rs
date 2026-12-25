//! The disk, for a part that looks in folders nobody checked before: the core's own data folder and the test projects
//! in it, and nothing else of this computer.

use std::fmt::Display;
use std::io;
use std::path::Path;

use kangentic_agent_common::files::{FileIdentity, FileStat, Files, SystemFiles};
use kangentic_run_guard::RunGuard;

/// See the module. A link in there that leads out of it leads nowhere.
pub struct OwnFiles(pub RunGuard);

fn refused(why: impl Display) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, why.to_string())
}

impl OwnFiles {
    /// The disk, when `path` is one of the core's own.
    fn at(&self, path: &str) -> io::Result<SystemFiles> {
        // What is not there leads nowhere either.
        let real = std::fs::canonicalize(Path::new(path))?;
        if real.starts_with(self.0.data_dir()) {
            Ok(SystemFiles)
        } else {
            Err(refused("it is outside the core's own folder"))
        }
    }

    fn only_reads<T>() -> io::Result<T> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "this part of the core only reads",
        ))
    }
}

impl Files for OwnFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        self.at(path)?.stat(path)
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.at(path)?.link_stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.at(path)?.real_path(path)
    }

    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        self.at(path)?.identity(path)
    }

    fn is_executable(&self, path: &str) -> bool {
        self.at(path).is_ok_and(|files| files.is_executable(path))
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.at(path)?.read(path)
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        self.at(path)?.read_start(path, length)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        self.at(directory)?.names_in(directory)
    }

    fn write(&self, _path: &str, _contents: &[u8]) -> io::Result<()> {
        Self::only_reads()
    }

    fn copy(&self, _from: &str, _to: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn rename(&self, _from: &str, _to: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn remove_file(&self, _path: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn remove_directory(&self, _path: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn remove_tree(&self, _path: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn create_directories(&self, _path: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn create_private_directory(&self, _path: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn make_private(&self, _directory: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn create_temp_directory(&self, _prefix: &str) -> io::Result<String> {
        Self::only_reads()
    }
}
