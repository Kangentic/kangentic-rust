//! The real disk.

use std::fs::{self, File, FileType, Metadata};
use std::io::{self, Read};
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_shared_domain::missing_file::is_not_found;

/// The disk of this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFiles;

fn kind_of(file_type: FileType) -> EntryKind {
    if file_type.is_symlink() {
        EntryKind::Link
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else if file_type.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

fn stat_of(metadata: &Metadata) -> FileStat {
    let modified_ns = metadata
        .modified()
        .map_or(0, |time| match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
            Err(before) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
        });
    #[cfg(unix)]
    let (inode, owner, mode) = {
        use std::os::unix::fs::MetadataExt;
        (metadata.ino(), Some(metadata.uid()), Some(metadata.mode()))
    };
    #[cfg(not(unix))]
    let (inode, owner, mode) = (0, None, None);
    FileStat {
        kind: kind_of(metadata.file_type()),
        size: metadata.len(),
        modified_ns,
        inode,
        owner,
        mode,
    }
}

#[cfg(windows)]
fn identity_of(real_path: String) -> io::Result<FileIdentity> {
    let file = super::windows::open_to_ask(&real_path)?;
    let (device, inode) = super::windows::device_and_inode(&file)?;
    let stat = stat_of(&file.metadata()?);
    Ok(FileIdentity {
        real_path,
        device,
        inode,
        size: stat.size,
        modified_ns: stat.modified_ns,
    })
}

#[cfg(unix)]
fn identity_of(real_path: String) -> io::Result<FileIdentity> {
    let metadata = fs::metadata(&real_path)?;
    let stat = stat_of(&metadata);
    Ok(FileIdentity {
        real_path,
        device: std::os::unix::fs::MetadataExt::dev(&metadata),
        inode: stat.inode,
        size: stat.size,
        modified_ns: stat.modified_ns,
    })
}

/// `checkMode(stat)` of the npm package `isexe`.
#[cfg(unix)]
fn may_execute(metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (mode, user) = (metadata.mode(), super::unix::user());
    mode & 0o001 != 0
        || mode & 0o010 != 0 && super::unix::groups().contains(&metadata.gid())
        || mode & 0o100 != 0 && metadata.uid() == user
        || mode & 0o110 != 0 && user == 0
}

#[cfg(not(unix))]
const fn may_execute(_metadata: &Metadata) -> bool {
    true
}

/// `C:\work` for `\\?\C:\work`, which is how Windows writes a resolved path and Node does not.
fn without_verbatim_prefix(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    }
}

#[cfg(unix)]
fn set_private(directory: &str) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "the same signature as on Unix")]
const fn set_private(_directory: &str) -> io::Result<()> {
    Ok(())
}

impl Files for SystemFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        fs::metadata(path).map(|metadata| stat_of(&metadata))
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        fs::symlink_metadata(path).map(|metadata| stat_of(&metadata))
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        let resolved = fs::canonicalize(path)?;
        Ok(without_verbatim_prefix(&resolved.to_string_lossy()))
    }

    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        identity_of(self.real_path(path)?)
    }

    fn is_executable(&self, path: &str) -> bool {
        fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && may_execute(&metadata))
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut start = Vec::new();
        File::open(path)?
            .take(u64::try_from(length).unwrap_or(u64::MAX))
            .read_to_end(&mut start)?;
        Ok(start)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        fs::read_dir(directory)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    /// The system names the kind while it lists, so nothing is asked for each name.
    fn kinds_in(&self, directory: &str) -> io::Result<Vec<(String, EntryKind)>> {
        fs::read_dir(directory)?
            .map(|entry| {
                let entry = entry?;
                let kind = entry.file_type().map_or(EntryKind::Other, kind_of);
                Ok((entry.file_name().to_string_lossy().into_owned(), kind))
            })
            .collect()
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        fs::write(path, contents)
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        fs::copy(from, to).map(|_| ())
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        match fs::remove_dir_all(path) {
            Err(error) if is_not_found(&error) => Ok(()),
            result => result,
        }
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(false).create(path)
    }

    fn make_private(&self, directory: &str) -> io::Result<()> {
        set_private(directory)
    }

    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        // Six letters, as `mkdtemp` adds. A name that is taken gets another try.
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        loop {
            let random = uuid::Uuid::new_v4();
            let ending = random
                .as_bytes()
                .iter()
                .take(6)
                .map(|byte| char::from(LETTERS[usize::from(*byte) % LETTERS.len()]));
            let path: String = prefix.chars().chain(ending).collect();
            match self.create_private_directory(&path) {
                Ok(()) => return Ok(path),
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists
                        && !Path::new(prefix).is_dir() => {}
                Err(error) => return Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_resolved_path_as_node_does() {
        assert_eq!(without_verbatim_prefix(r"\\?\C:\work"), r"C:\work");
        assert_eq!(
            without_verbatim_prefix(r"\\?\UNC\server\share"),
            r"\\server\share"
        );
        assert_eq!(without_verbatim_prefix("/home/dev"), "/home/dev");
    }

    #[test]
    fn makes_a_new_folder_each_time_and_removes_one_that_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let prefix = folder.path().join("made-");
        let prefix = prefix.to_str().unwrap();
        let first = SystemFiles.create_temp_directory(prefix).unwrap();
        let second = SystemFiles.create_temp_directory(prefix).unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), prefix.len() + 6);
        SystemFiles.write(&format!("{first}/a"), b"12345").unwrap();
        assert_eq!(
            SystemFiles.read_start(&format!("{first}/a"), 3).unwrap(),
            b"123"
        );
        assert_eq!(SystemFiles.names_in(&first).unwrap(), ["a"]);
        let file = ("a".to_owned(), EntryKind::File);
        assert_eq!(SystemFiles.kinds_in(&first).unwrap(), [file]);
        let above = SystemFiles
            .kinds_in(folder.path().to_str().unwrap())
            .unwrap();
        assert!(above.len() == 2 && above.iter().all(|(_, kind)| *kind == EntryKind::Directory));
        assert_eq!(SystemFiles.stat(&first).unwrap().kind, EntryKind::Directory);
        SystemFiles.remove_tree(&first).unwrap();
        SystemFiles.remove_tree(&first).unwrap();
        assert!(!SystemFiles.exists(&first));
    }

    #[test]
    fn does_not_make_a_folder_inside_one_that_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let prefix = folder.path().join("missing").join("made-");
        assert!(
            SystemFiles
                .create_temp_directory(prefix.to_str().unwrap())
                .is_err()
        );
    }
}
