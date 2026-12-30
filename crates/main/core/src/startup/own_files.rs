//! The disk, for a part that looks in folders nobody checked before: the core's own data folder and the test projects
//! in it, and nothing else of this computer.

use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};

use kangentic_agent_common::files::{FileIdentity, FileStat, Files, SystemFiles};
use kangentic_boards_obsidian::{SystemVaultFiles, VaultEntry, VaultFileStats, VaultFiles};
use kangentic_db_repositories::{AttachmentFiles, LocalAttachmentFiles};
use kangentic_remote_hosts::disk::{Disk, DiskFile, WritableFile};
use kangentic_run_guard::RunGuard;

/// See the module. A link in there that leads out of it leads nowhere.
pub struct OwnFiles(pub RunGuard);

fn refused(why: impl Display) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, why.to_string())
}

impl OwnFiles {
    /// The disk, when `path` is one of the core's own.
    fn at(&self, path: &str) -> io::Result<SystemFiles> {
        self.check(Path::new(path)).map(|()| SystemFiles)
    }

    fn check(&self, path: &Path) -> io::Result<()> {
        // What is not there leads nowhere either.
        let real = std::fs::canonicalize(path)?;
        if real.starts_with(self.0.data_dir()) {
            Ok(())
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

/// The file or folder that an agent wants to save as an artifact.
impl Disk for OwnFiles {
    fn write_with_mode(&self, _path: &str, _contents: &[u8], _mode: u32) -> io::Result<()> {
        Self::only_reads()
    }

    fn append_with_mode(&self, _path: &str, _contents: &[u8], _mode: u32) -> io::Result<()> {
        Self::only_reads()
    }

    fn create_private_directories(&self, _path: &str) -> io::Result<()> {
        Self::only_reads()
    }

    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>> {
        self.at(path)?.open_to_read(path)
    }

    fn open_to_write(&self, _path: &str, _create: bool) -> io::Result<Box<dyn WritableFile>> {
        Self::only_reads()
    }
}

/// The folder of notes that a person imports from.
impl VaultFiles for OwnFiles {
    fn is_folder(&self, path: &Path) -> bool {
        self.check(path).is_ok() && SystemVaultFiles.is_folder(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.check(path).is_ok() && SystemVaultFiles.is_file(path)
    }

    fn entries(&self, folder: &Path) -> io::Result<Vec<VaultEntry>> {
        self.check(folder)?;
        SystemVaultFiles.entries(folder)
    }

    fn stats(&self, file: &Path) -> io::Result<VaultFileStats> {
        self.check(file)?;
        SystemVaultFiles.stats(file)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.check(file)?;
        VaultFiles::read(&SystemVaultFiles, file)
    }

    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        self.check(path)?;
        VaultFiles::real_path(&SystemVaultFiles, path)
    }
}

/// The disk of attachments. An agent names a file to attach by its path, so what is read has to be one of the core's own.
/// What is written goes where the core puts it.
pub struct OwnAttachments(pub OwnFiles);

impl AttachmentFiles for OwnAttachments {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        LocalAttachmentFiles.create_folder(path)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        LocalAttachmentFiles.write(path, bytes)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.0.check(Path::new(path))?;
        LocalAttachmentFiles.read(path)
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        self.0.check(Path::new(path))?;
        LocalAttachmentFiles.size(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        LocalAttachmentFiles.remove_file(path)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        LocalAttachmentFiles.remove_folder(path)
    }

    fn windows_paths(&self) -> bool {
        LocalAttachmentFiles.windows_paths()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_artifacts_come_only_from_the_cores_own_folder() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let (ours, theirs) = (
            guard.test_projects_dir().join("vault"),
            folder.path().join("vault"),
        );
        for vault in [&ours, &theirs] {
            std::fs::create_dir_all(vault).unwrap();
            std::fs::write(vault.join("note.md"), "a note").unwrap();
        }
        let files = OwnFiles(guard);
        for (vault, is_ours) in [(&ours, true), (&theirs, false)] {
            let note = vault.join("note.md");
            assert_eq!(files.is_folder(vault), is_ours);
            assert_eq!(files.is_file(&note), is_ours);
            assert_eq!(files.entries(vault).is_ok(), is_ours);
            assert_eq!(files.stats(&note).is_ok(), is_ours);
            assert_eq!(VaultFiles::read(&files, &note).is_ok(), is_ours);
            assert_eq!(
                files.open_to_read(&note.display().to_string()).is_ok(),
                is_ours
            );
        }
    }
}
