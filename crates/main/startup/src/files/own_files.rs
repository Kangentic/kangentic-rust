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

/// The core's own files: they are read, and never changed. A link in there that leads out of it leads nowhere.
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
    use tempfile::TempDir;

    use super::*;

    /// A link to a folder, which needs no rights on Windows.
    fn link(to: &Path, at: &Path) {
        #[cfg(windows)]
        junction::create(to, at).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    /// Two folders with the same note: one of the core's own, and one outside of them.
    struct Vaults {
        files: OwnFiles,
        ours: PathBuf,
        theirs: PathBuf,
        _folder: TempDir,
    }

    fn vaults() -> Vaults {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let ours = guard.test_projects_dir().join("vault");
        let theirs = folder.path().join("vault");
        for vault in [&ours, &theirs] {
            std::fs::create_dir_all(vault).unwrap();
            std::fs::write(vault.join("note.md"), "a note").unwrap();
        }
        Vaults {
            files: OwnFiles(guard),
            ours,
            theirs,
            _folder: folder,
        }
    }

    fn text(path: &Path) -> String {
        path.display().to_string()
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names = SystemFiles.names_in(&text(folder)).unwrap();
        names.sort();
        names
    }

    // runs-here: it only reads files in a temporary folder.
    #[test]
    fn a_file_is_read_in_the_cores_own_folder_and_nowhere_else() {
        let Vaults {
            files,
            ours,
            theirs,
            _folder,
        } = vaults();
        for vault in [&ours, &theirs] {
            // Else the system itself would say that nobody can start it.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let may_start = std::fs::Permissions::from_mode(0o700);
                std::fs::set_permissions(vault.join("note.md"), may_start).unwrap();
            }
            assert!(SystemFiles.is_executable(&text(&vault.join("note.md"))));
        }

        let own = text(&ours.join("note.md"));
        assert_eq!(files.stat(&own).unwrap(), SystemFiles.stat(&own).unwrap());
        let (about, expected) = (files.link_stat(&own), SystemFiles.link_stat(&own));
        assert_eq!(about.unwrap(), expected.unwrap());
        let (about, expected) = (files.identity(&own), SystemFiles.identity(&own));
        assert_eq!(about.unwrap(), expected.unwrap());
        let (real, expected) = (Files::real_path(&files, &own), SystemFiles.real_path(&own));
        assert_eq!(real.unwrap(), expected.unwrap());
        assert_eq!(Files::read(&files, &own).unwrap(), b"a note");
        assert_eq!(files.read_start(&own, 3).unwrap(), b"a n");
        assert_eq!(files.names_in(&text(&ours)).unwrap(), ["note.md"]);
        assert!(files.is_executable(&own));
        let real = VaultFiles::real_path(&files, &ours.join("note.md"));
        let expected = SystemVaultFiles.real_path(&ours.join("note.md"));
        assert_eq!(real.unwrap(), expected.unwrap());

        // The way there makes no difference: its own path, a link in the core's folder, or a climb out of it.
        link(&theirs, &ours.join("away"));
        let climbs = ours.join("..").join("..").join("..").join("vault");
        for vault in [&theirs, &ours.join("away"), &climbs] {
            let (folder, note) = (text(vault), vault.join("note.md"));
            let path = text(&note);
            assert_eq!(SystemFiles.read(&path).unwrap(), b"a note", "it is there");
            let refused = [
                ("stat", files.stat(&path).map(drop)),
                ("link_stat", files.link_stat(&path).map(drop)),
                (
                    "link_stat of the folder",
                    files.link_stat(&folder).map(drop),
                ),
                ("identity", files.identity(&path).map(drop)),
                ("real_path", Files::real_path(&files, &path).map(drop)),
                ("read", Files::read(&files, &path).map(drop)),
                ("read_start", files.read_start(&path, 3).map(drop)),
                ("names_in", files.names_in(&folder).map(drop)),
                ("open_to_read", files.open_to_read(&path).map(drop)),
                ("a note", VaultFiles::read(&files, &note).map(drop)),
                (
                    "where it is",
                    VaultFiles::real_path(&files, &note).map(drop),
                ),
            ];
            for (what, answer) in refused {
                let kind = answer.unwrap_err().kind();
                assert_eq!(kind, io::ErrorKind::NotFound, "{what} of {path}");
            }
            assert!(!files.is_executable(&path), "{path}");
        }
    }

    // runs-here: each change is refused, and the files are in a temporary folder.
    #[test]
    fn nothing_is_changed_even_in_the_cores_own_folder() {
        let Vaults {
            files,
            ours,
            _folder,
            ..
        } = vaults();
        std::fs::create_dir(ours.join("empty")).unwrap();
        let (vault, note) = (text(&ours), text(&ours.join("note.md")));
        let (empty, new) = (text(&ours.join("empty")), text(&ours.join("new")));
        let refused = [
            ("write", files.write(&note, b"x")),
            ("write a new one", files.write(&new, b"x")),
            ("copy", files.copy(&note, &new)),
            ("rename", files.rename(&note, &new)),
            ("remove_file", files.remove_file(&note)),
            ("remove_directory", files.remove_directory(&empty)),
            ("remove_tree", files.remove_tree(&vault)),
            ("create_directories", files.create_directories(&new)),
            ("private directory", files.create_private_directory(&new)),
            ("make_private", files.make_private(&vault)),
            (
                "temp directory",
                files.create_temp_directory(&new).map(drop),
            ),
            ("write_with_mode", files.write_with_mode(&note, b"x", 0o600)),
            (
                "append_with_mode",
                files.append_with_mode(&note, b"x", 0o600),
            ),
            (
                "private directories",
                files.create_private_directories(&new),
            ),
            ("open_to_write", files.open_to_write(&note, false).map(drop)),
            ("open a new one", files.open_to_write(&new, true).map(drop)),
        ];
        for (what, answer) in refused {
            let error = answer.expect_err(what);
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{what}");
            assert_eq!(error.to_string(), "this part of the core only reads");
        }
        assert_eq!(names_in(&ours), ["empty", "note.md"]);
        assert_eq!(std::fs::read(&note).unwrap(), b"a note");
    }

    // runs-here: the files are in a temporary folder.
    #[test]
    fn an_attachment_is_kept_and_removed_and_none_is_made_of_a_file_elsewhere() {
        let Vaults {
            files,
            ours,
            theirs,
            _folder,
        } = vaults();
        let attachments = OwnAttachments(files);
        let (folder, file) = (ours.join("task"), ours.join("task").join("a.txt"));
        attachments.create_folder(&text(&folder)).unwrap();
        attachments.write(&text(&file), b"abc").unwrap();
        assert_eq!(attachments.size(&text(&file)).unwrap(), 3);
        assert_eq!(attachments.read(&text(&file)).unwrap(), b"abc");

        let foreign = text(&theirs.join("note.md"));
        for refused in [
            attachments.read(&foreign).map(drop),
            attachments.size(&foreign).map(drop),
        ] {
            let refused = refused.unwrap_err().to_string();
            assert_eq!(refused, "it is outside the core's own folder");
        }

        assert!(attachments.remove_folder(&text(&folder)).is_err());
        assert!(file.exists(), "a folder with a file in it stays");
        attachments.remove_file(&text(&file)).unwrap();
        attachments.remove_folder(&text(&folder)).unwrap();
        assert_eq!(names_in(&ours), ["note.md"]);
    }

    #[test]
    fn notes_and_artifacts_come_only_from_the_cores_own_folder() {
        let Vaults {
            files,
            ours,
            theirs,
            _folder,
        } = vaults();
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
