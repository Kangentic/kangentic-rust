//! What an account folder needs of the disk beside [`Files`]: links, and files only this user can read.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};

use kangentic_agent_common::files::{Files, SystemFiles};
use serde_json::Value;

/// The disk an account folder is on. An error is the one the system gives.
pub trait FolderDisk: Files {
    /// The folder with those above it. Each one it makes only this user can open.
    fn create_private_directories(&self, path: &str) -> io::Result<()>;
    /// Makes one folder, which is an error when it is there already.
    fn create_new_directory(&self, path: &str) -> io::Result<()>;
    /// Replaces the file. A new one only this user can read.
    fn write_private(&self, path: &str, contents: &[u8]) -> io::Result<()>;
    /// Writes at the end of the file. A new one only this user can read.
    fn append_private(&self, path: &str, contents: &[u8]) -> io::Result<()>;
    /// Makes `link` lead to the folder `target`. On Windows it is a junction, which needs no right of its own.
    fn link_directory(&self, target: &str, link: &str) -> io::Result<()>;
    /// Gives the file a second name.
    fn hard_link(&self, file: &str, link: &str) -> io::Result<()>;
    /// The path a link names, as it was written.
    fn read_link(&self, link: &str) -> io::Result<String>;
}

/// `safeWriteJson` with the mode 0600: replaces the file in one step, and reports a failure itself under `source`.
pub trait WritePrivateJson: Send + Sync {
    /// False when the file was not written.
    fn write_private_json(&self, path: &str, value: &Value, source: &str) -> bool;
}

fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

impl FolderDisk for SystemFiles {
    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(true).create(path)
    }

    fn create_new_directory(&self, path: &str) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn write_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        private_file()
            .write(true)
            .truncate(true)
            .open(path)?
            .write_all(contents)
    }

    fn append_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        private_file().append(true).open(path)?.write_all(contents)
    }

    #[cfg(windows)]
    fn link_directory(&self, target: &str, link: &str) -> io::Result<()> {
        let was_there = fs::symlink_metadata(link).is_ok();
        junction::create(target, link).inspect_err(|_| {
            // It makes a folder first, and leaves it when that cannot become a link.
            if !was_there {
                let _none = fs::remove_dir(link);
            }
        })
    }

    #[cfg(unix)]
    fn link_directory(&self, target: &str, link: &str) -> io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }

    fn hard_link(&self, file: &str, link: &str) -> io::Result<()> {
        fs::hard_link(file, link)
    }

    fn read_link(&self, link: &str) -> io::Result<String> {
        fs::read_link(link).map(|target| target.to_string_lossy().into_owned())
    }
}
