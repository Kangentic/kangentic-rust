//! The real disk.

use std::fs::{self, File, FileType, Metadata, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::{EntryKind, FileIdentity, FileStat, Files};
use crate::process::{call_text, code_of, named_call};
use kangentic_shared_domain::file_call::with_text;
use kangentic_shared_domain::missing_file::remove_tree;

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

/// Whether the refused path is a folder. Windows says of one only that it refuses, and Node says what it is.
fn is_refused_folder(error: &io::Error, path: &str) -> bool {
    cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied && Path::new(path).is_dir()
}

/// Opens a file as asked and writes to it. A failure has Node's words, which name no path for a file that is open already.
///
/// # Errors
/// When the file cannot be opened or written.
pub fn write_with(options: &OpenOptions, path: &str, contents: &[u8]) -> io::Result<()> {
    let mut file = options.open(path).map_err(|error| {
        let call = format!("open '{path}'");
        if is_refused_folder(&error, path) {
            return with_text(error, call_text("EISDIR", &call));
        }
        named_call(error, &call)
    })?;
    file.write_all(contents)
        .map_err(|error| named_call(error, "write"))
}

/// Opens a file to read. A folder fails in Node only when it is read, so its error names no path.
fn open(path: &str) -> io::Result<File> {
    File::open(path).map_err(|error| {
        if is_refused_folder(&error, path) {
            return with_text(error, call_text("EISDIR", "read"));
        }
        named_call(error, &format!("open '{path}'"))
    })
}

fn rest_of(mut file: impl Read) -> io::Result<Vec<u8>> {
    let mut contents = Vec::new();
    match file.read_to_end(&mut contents) {
        Ok(_) => Ok(contents),
        Err(error) => Err(named_call(error, "read")),
    }
}

/// The error of a folder that could not be made. Windows has no word of its own for one below a file.
fn not_made(error: io::Error, path: &str) -> io::Error {
    let call = format!("mkdir '{path}'");
    let mut above = Path::new(path).ancestors().skip(1);
    if cfg!(windows) && above.any(Path::is_file) {
        return with_text(error, call_text("ENOTDIR", &call));
    }
    named_call(error, &call)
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
        rest_of(open(path)?)
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        rest_of(open(path)?.take(u64::try_from(length).unwrap_or(u64::MAX)))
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
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        write_with(&options, path, contents)
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        let copied = fs::copy(from, to).map(|_| ());
        copied.map_err(|error| named_call(error, &format!("copyfile '{from}' -> '{to}'")))
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(from, to)
            .map_err(|error| named_call(error, &format!("rename '{from}' -> '{to}'")))
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        remove_tree(Path::new(path))
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        fs::create_dir_all(path).map_err(|error| not_made(error, path))
    }

    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        let made = builder.recursive(false).create(path);
        made.map_err(|error| named_call(error, &format!("mkdir '{path}'")))
    }

    fn make_private(&self, directory: &str) -> io::Result<()> {
        set_private(directory).map_err(|error| named_call(error, &format!("chmod '{directory}'")))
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
                Err(error) => {
                    // Node names the pattern, and not the name it tried.
                    let text = call_text(code_of(&error), &format!("mkdtemp '{prefix}XXXXXX'"));
                    return Err(with_text(error, text));
                }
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

    /// The words of Node 24, on each system. Without the path nobody knows which folder to look at.
    #[test]
    fn a_refused_write_names_its_call_and_its_path() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
        let (file, inside, below) = (at("file"), at("none/a"), at("file/a/b"));
        SystemFiles.write(&file, b"x").unwrap();
        let (kept, none, other) = (at("kept"), at("none"), at("other"));
        SystemFiles.create_private_directory(&kept).unwrap();
        let missing = "ENOENT: no such file or directory";
        let cases = [
            (
                SystemFiles.write(&inside, b""),
                format!("{missing}, open '{inside}'"),
            ),
            (
                SystemFiles.write(&kept, b""),
                format!("EISDIR: illegal operation on a directory, open '{kept}'"),
            ),
            (
                SystemFiles.create_directories(&below),
                format!("ENOTDIR: not a directory, mkdir '{below}'"),
            ),
            (
                SystemFiles.create_directories(&file),
                format!("EEXIST: file already exists, mkdir '{file}'"),
            ),
            (
                SystemFiles.rename(&none, &other),
                format!("{missing}, rename '{none}' -> '{other}'"),
            ),
            (
                SystemFiles.copy(&none, &other),
                format!("{missing}, copyfile '{none}' -> '{other}'"),
            ),
            (
                SystemFiles.create_private_directory(&inside),
                format!("{missing}, mkdir '{inside}'"),
            ),
            (
                SystemFiles.create_temp_directory(&inside).map(|_| ()),
                format!("{missing}, mkdtemp '{inside}XXXXXX'"),
            ),
            (
                SystemFiles.read(&none).map(|_| ()),
                format!("{missing}, open '{none}'"),
            ),
            (
                SystemFiles.read_start(&none, 3).map(|_| ()),
                format!("{missing}, open '{none}'"),
            ),
            (
                SystemFiles.read(&kept).map(|_| ()),
                "EISDIR: illegal operation on a directory, read".to_owned(),
            ),
            (
                SystemFiles.read_start(&kept, 3).map(|_| ()),
                "EISDIR: illegal operation on a directory, read".to_owned(),
            ),
        ];
        for (answer, text) in cases {
            assert_eq!(answer.unwrap_err().to_string(), text);
        }
        let error = SystemFiles.write(&inside, b"").unwrap_err();
        assert!(crate::files::is_not_found(&error));
        // A file that is open already is named by nobody.
        let written = write_with(OpenOptions::new().read(true), &file, b"x");
        assert!(written.unwrap_err().to_string().ends_with(", write"));
        let read = rest_of(OpenOptions::new().write(true).open(&file).unwrap());
        assert!(read.unwrap_err().to_string().ends_with(", read"));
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

    #[test]
    fn tells_of_a_file_that_was_changed_before_1970() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("old");
        let file = File::create(&path).unwrap();
        file.set_modified(UNIX_EPOCH - std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        let stat = SystemFiles.stat(path.to_str().unwrap()).unwrap();
        assert_eq!(stat.modified_ns, -1_000_000_000);
    }

    /// An answer runs in such a folder, and what it is asked stands in it.
    #[test]
    fn makes_a_folder_the_users_own() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("private");
        let path = path.to_str().unwrap();
        SystemFiles.create_directories(path).unwrap();
        SystemFiles.make_private(path).unwrap();
        #[cfg(unix)]
        assert_eq!(SystemFiles.stat(path).unwrap().mode.unwrap() & 0o777, 0o700);
        #[cfg(unix)]
        assert!(
            SystemFiles
                .make_private(&format!("{path}/missing"))
                .is_err()
        );
    }

    /// Windows has no mode, so as with `isexe` there the name decides, and any file may run.
    #[cfg(not(unix))]
    #[test]
    fn counts_any_file_and_no_folder_as_a_program_on_windows() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["program.exe", "program"] {
            let path = folder.path().join(name);
            fs::write(&path, "").unwrap();
            assert!(SystemFiles.is_executable(path.to_str().unwrap()), "{name}");
        }
        assert!(!SystemFiles.is_executable(folder.path().to_str().unwrap()));
    }

    /// `checkMode` of `isexe`: who may run a file says whether it counts as a program.
    #[cfg(unix)]
    #[test]
    fn counts_a_file_as_a_program_for_whoever_may_run_it() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("program");
        fs::write(&path, "").unwrap();
        // The file is this user's, in this user's group. The last digit is for all others.
        for (mode, expected) in [(0o600, false), (0o601, true), (0o610, true), (0o700, true)] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            let runs = SystemFiles.is_executable(path.to_str().unwrap());
            assert_eq!(runs, expected, "{mode:o}");
        }
    }

    /// Links that lead to each other are a CLI that was changed, and not one that nothing is known of.
    #[test]
    fn knows_the_error_of_links_that_lead_to_each_other() {
        // ERROR_CANT_RESOLVE_FILENAME on Windows.
        #[cfg(windows)]
        let (looped, other) = (1921, 2);
        #[cfg(unix)]
        let (looped, other) = (libc::ELOOP, libc::ENOENT);
        let is_loop = |code| crate::files::is_link_loop(&std::io::Error::from_raw_os_error(code));
        assert!(is_loop(looped));
        assert!(!is_loop(other));
    }
}
