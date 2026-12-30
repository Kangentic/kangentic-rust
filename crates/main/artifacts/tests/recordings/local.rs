//! A project's folder on this computer, in a temp folder, with the cases of the original's test.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files, SystemFiles};
use kangentic_artifacts::files::local::{LocalArtifactFs, LocalDisk, PatientDisk};
use kangentic_artifacts::files::{ArtifactCopySource, ArtifactDirEntry, ArtifactFs, CopyStop};
use kangentic_remote_hosts::disk::{Disk, DiskFile, WritableFile};
use kangentic_shared_types::ValueLocation;
use tempfile::TempDir;

use super::support::{machine, plain_error};

/// Moves and deletes at once. The real one waits and tries again.
pub struct PlainDisk;

#[async_trait]
impl PatientDisk for PlainDisk {
    async fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(from, to)
    }

    async fn delete_tree(&self, path: &str) -> io::Result<()> {
        match fs::remove_dir_all(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            answer => answer,
        }
    }
}

pub fn local_disk() -> LocalDisk {
    LocalDisk {
        disk: Arc::new(SystemFiles),
        patient: Arc::new(PlainDisk),
        platform: Platform::current(),
        machine: machine(),
    }
}

fn project() -> (TempDir, LocalArtifactFs) {
    let folder = tempfile::tempdir().unwrap();
    let files = LocalArtifactFs::new(local_disk(), &folder.path().to_string_lossy(), None);
    (folder, files)
}

/// A folder link that a plain user may make.
#[cfg(windows)]
pub fn link_folder(target: &Path, link: &Path) {
    junction::create(target, link).unwrap();
}

#[cfg(unix)]
pub fn link_folder(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[tokio::test]
async fn writes_reads_lists_measures_moves_and_removes() {
    let (_folder, files) = project();
    let version = files.join(&[files.root(), "task", "v1"]);
    let page = files.join(&[&version, "deep", "index.html"]);
    assert_eq!(files.read_file(&page, 10).await.unwrap(), None);
    assert_eq!(files.list_dir(&version).await.unwrap(), None);
    assert_eq!(files.tree_bytes(&version).await.unwrap(), 0);
    files.write_file(&page, b"hello").await.unwrap();
    files.write_file(&page, b"hello!").await.unwrap();
    files
        .write_file(&files.join(&[&version, "a.txt"]), b"abc")
        .await
        .unwrap();
    assert_eq!(files.read_file(&page, 6).await.unwrap().unwrap(), b"hello!");
    assert_eq!(files.tree_bytes(&version).await.unwrap(), 9);
    let entry = |name: &str, is_directory| ArtifactDirEntry {
        name: name.to_owned(),
        is_directory,
    };
    let listed = files.list_dir(&version).await.unwrap().unwrap();
    assert_eq!(listed, [entry("a.txt", false), entry("deep", true)]);
    let moved = files.join(&[files.root(), "other", "v2"]);
    files.rename_folder(&version, &moved).await.unwrap();
    assert_eq!(files.list_dir(&version).await.unwrap(), None);
    files.remove_tree(&moved).await.unwrap();
    files.remove_tree(&moved).await.unwrap();
    assert_eq!(files.list_dir(&moved).await.unwrap(), None);
    assert!(!files.hashes_trees());
}

#[tokio::test]
async fn refuses_a_file_over_the_limit() {
    let (_folder, files) = project();
    let page = files.join(&[files.root(), "task", "index.html"]);
    files.write_file(&page, b"hello").await.unwrap();
    let error = files.read_file(&page, 4).await.unwrap_err().to_string();
    assert_eq!(error, "index.html is 5 bytes, over the 4-byte limit.");
}

#[tokio::test]
async fn opens_a_file_for_reads_of_any_span() {
    let (_folder, files) = project();
    let page = files.join(&[files.root(), "task", "index.html"]);
    files.write_file(&page, b"0123456789").await.unwrap();
    let handle = files.open_read(&page).await.unwrap().unwrap();
    assert_eq!(handle.size(), 10);
    assert!(handle.modified_ms().unwrap() > 0.0);
    assert_eq!(handle.read(2, 3).await.unwrap(), b"234");
    assert_eq!(handle.read(8, 50).await.unwrap(), b"89");
    assert_eq!(handle.read(50, 5).await.unwrap(), b"");
    let missing = files.join(&[files.root(), "task", "none"]);
    assert!(files.open_read(&missing).await.unwrap().is_none());
    let folder = files.join(&[files.root(), "task"]);
    assert!(files.open_read(&folder).await.unwrap().is_none());
}

#[tokio::test]
async fn copies_a_local_file_in_and_refuses_one_on_a_host_or_a_stopped_copy() {
    let (folder, files) = project();
    let from = folder.path().join("movie.mp4");
    fs::write(&from, "movie").unwrap();
    let mut source = ArtifactCopySource::new(
        ValueLocation::Local,
        from.to_string_lossy().into_owned(),
        99,
    );
    let target = files.join(&[files.root(), "task", "movie.mp4"]);
    assert_eq!(files.copy_in(&target, &source).await.unwrap(), 5);
    assert_eq!(
        files.read_file(&target, 9).await.unwrap().unwrap(),
        b"movie"
    );
    let stop = CopyStop::default();
    stop.stop(plain_error("Stopped."));
    source.stop = Some(stop);
    let stopped = files.join(&[files.root(), "task", "stopped.mp4"]);
    let error = files.copy_in(&stopped, &source).await.unwrap_err();
    assert_eq!(error.to_string(), "Stopped.");
    source.place = ValueLocation::Host;
    let error = files.copy_in(&stopped, &source).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "A file on a host cannot be copied into a project on this computer."
    );
    source = ArtifactCopySource::new(ValueLocation::Local, "/none/at/all".to_owned(), 1);
    let error = files
        .copy_in(&stopped, &source)
        .await
        .unwrap_err()
        .to_string();
    let both = format!("ENOENT: no such file or directory, copyfile '/none/at/all' -> '{stopped}.");
    assert!(error.starts_with(&both), "{error}");
    let left = files.list_dir(&files.join(&[files.root(), "task"])).await;
    assert_eq!(left.unwrap().unwrap().len(), 1);
}

#[tokio::test]
async fn refuses_every_call_outside_its_folder_and_names_the_folder() {
    let (folder, files) = project();
    let project_path = folder.path().to_string_lossy().into_owned();
    let drawings = LocalArtifactFs::new(local_disk(), &project_path, Some("drawings"));
    let outside = files.join(&[&project_path, "secret.txt"]);
    fs::write(&outside, "secret").unwrap();
    let refusal = "Refused a path outside the artifacts folder: secret.txt";
    let inside = files.join(&[files.root(), "task"]);
    let errors = [
        files.read_file(&outside, 9).await.unwrap_err(),
        files.write_file(&outside, b"").await.unwrap_err(),
        files.list_dir(&outside).await.unwrap_err(),
        files.tree_bytes(&outside).await.unwrap_err(),
        files.rename_folder(&outside, &inside).await.unwrap_err(),
        files.rename_folder(&inside, &outside).await.unwrap_err(),
        files.remove_tree(&outside).await.unwrap_err(),
    ];
    assert!(errors.iter().all(|error| error.to_string() == refusal));
    let error = drawings.read_file(&outside, 9).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Refused a path outside the drawings folder: secret.txt"
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
}

#[tokio::test]
async fn a_folder_link_never_leads_a_call_out_of_the_folder() {
    let (folder, files) = project();
    let elsewhere = folder.path().join("elsewhere");
    fs::create_dir_all(elsewhere.join("v1")).unwrap();
    fs::write(elsewhere.join("secret.txt"), "secret").unwrap();
    fs::create_dir_all(files.root()).unwrap();
    link_folder(&elsewhere, &Path::new(files.root()).join("linked"));
    let secret = files.join(&[files.root(), "linked", "secret.txt"]);
    assert_eq!(files.read_file(&secret, 99).await.unwrap(), None);
    assert!(files.open_read(&secret).await.unwrap().is_none());
    // Read together too, also after a file that is inside.
    let page = files.join(&[files.root(), "task", "index.html"]);
    files.write_file(&page, b"page").await.unwrap();
    let missing = files.join(&[files.root(), "task", "none"]);
    let together = files
        .read_files(&[page, secret.clone(), missing], 99, 1)
        .await;
    assert_eq!(together.unwrap(), [Some(b"page".to_vec()), None, None]);
    let refusal =
        |name: &str| format!("Refused a path that leads out of the artifacts folder: {name}");
    let error = files.write_file(&secret, b"changed").await.unwrap_err();
    assert_eq!(error.to_string(), refusal("secret.txt"));
    let version = files.join(&[files.root(), "linked", "v1"]);
    let error = files.remove_tree(&version).await.unwrap_err();
    assert_eq!(error.to_string(), refusal("v1"));
    let target = files.join(&[files.root(), "v2"]);
    let error = files.rename_folder(&version, &target).await.unwrap_err();
    assert_eq!(error.to_string(), refusal("v1"));
    let real = files.join(&[files.root(), "v3"]);
    fs::create_dir(&real).unwrap();
    let through = files.join(&[files.root(), "linked", "v3"]);
    let error = files.rename_folder(&real, &through).await.unwrap_err();
    assert_eq!(error.to_string(), refusal("v3"));

    let project_path = folder.path().to_string_lossy();
    let drawings = LocalArtifactFs::new(local_disk(), &project_path, Some("drawings"));
    fs::create_dir_all(drawings.root()).unwrap();
    link_folder(&elsewhere, &Path::new(drawings.root()).join("linked"));
    let drawing = drawings.join(&[drawings.root(), "linked", "secret.txt"]);
    let error = drawings.write_file(&drawing, b"changed").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Refused a path that leads out of the drawings folder: secret.txt"
    );
    assert_eq!(
        fs::read_to_string(elsewhere.join("secret.txt")).unwrap(),
        "secret"
    );
    assert!(elsewhere.join("v1").is_dir());
}

#[tokio::test]
async fn a_folder_link_that_stays_inside_is_followed() {
    let (_folder, files) = project();
    let real = Path::new(files.root()).join("real");
    fs::create_dir_all(&real).unwrap();
    link_folder(&real, &Path::new(files.root()).join("linked"));
    // In a list a link is no folder, as Node's `isDirectory` says.
    let task = files.join(&[files.root(), "task"]);
    fs::create_dir_all(Path::new(&task).join("folder")).unwrap();
    link_folder(&real, &Path::new(&task).join("linked"));
    let mut listed = files.list_dir(&task).await.unwrap().unwrap();
    listed.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    let kinds: Vec<_> = listed
        .iter()
        .map(|entry| (entry.name.as_str(), entry.is_directory))
        .collect();
    assert_eq!(kinds, [("folder", true), ("linked", false)]);
    let page = files.join(&[files.root(), "linked", "index.html"]);
    files.write_file(&page, b"page").await.unwrap();
    assert_eq!(fs::read_to_string(real.join("index.html")).unwrap(), "page");
}

/// Another program holds the file, so it cannot be moved.
struct HeldDisk;

#[async_trait]
impl PatientDisk for HeldDisk {
    async fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    async fn delete_tree(&self, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[tokio::test]
async fn a_move_the_disk_refuses_is_told_and_leaves_what_was_there() {
    let (folder, files) = project();
    let task = files.join(&[files.root(), "task"]);
    let page = files.join(&[&task, "index.html"]);
    files.write_file(&page, b"old").await.unwrap();
    let held = LocalDisk {
        patient: Arc::new(HeldDisk),
        ..local_disk()
    };
    let held = LocalArtifactFs::new(held, &folder.path().to_string_lossy(), None);

    let error = held.write_file(&page, b"new").await.unwrap_err();
    let error = error.to_string();
    assert!(error.contains(&format!("-> '{page}'")), "{error}");
    assert_eq!(fs::read_to_string(&page).unwrap(), "old");
    // The part that was written beside it is gone again.
    assert_eq!(fs::read_dir(&task).unwrap().count(), 1);

    let moved = files.join(&[files.root(), "moved"]);
    let error = held.rename_folder(&task, &moved).await.unwrap_err();
    let both = format!("rename '{task}' -> '{moved}'");
    assert!(error.to_string().contains(&both), "{error}");
    let error = held.remove_tree(&task).await.unwrap_err().to_string();
    assert!(error.contains(&format!("rm '{task}'")), "{error}");
    assert_eq!(fs::read_to_string(&page).unwrap(), "old");
}

/// Another program takes a file or folder away between two looks: the calls it names find nothing.
struct Vanishing(fn(call: &str, path: &str) -> bool);

impl Vanishing {
    fn look(&self, call: &str, path: &str) -> io::Result<()> {
        if (self.0)(call, path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(())
    }
}

impl Files for Vanishing {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        SystemFiles.stat(path)
    }
    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        SystemFiles.link_stat(path)
    }
    fn real_path(&self, path: &str) -> io::Result<String> {
        self.look("realpath", path)?;
        SystemFiles.real_path(path)
    }
    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        SystemFiles.identity(path)
    }
    fn is_executable(&self, path: &str) -> bool {
        SystemFiles.is_executable(path)
    }
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        SystemFiles.read(path)
    }
    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        SystemFiles.read_start(path, length)
    }
    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        SystemFiles.names_in(directory)
    }
    fn kinds_in(&self, directory: &str) -> io::Result<Vec<(String, EntryKind)>> {
        SystemFiles.kinds_in(directory)
    }
    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        SystemFiles.write(path, contents)
    }
    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        SystemFiles.copy(from, to)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        SystemFiles.rename(from, to)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        SystemFiles.remove_file(path)
    }
    fn remove_directory(&self, path: &str) -> io::Result<()> {
        SystemFiles.remove_directory(path)
    }
    fn remove_tree(&self, path: &str) -> io::Result<()> {
        SystemFiles.remove_tree(path)
    }
    fn create_directories(&self, path: &str) -> io::Result<()> {
        SystemFiles.create_directories(path)
    }
    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        SystemFiles.create_private_directory(path)
    }
    fn make_private(&self, directory: &str) -> io::Result<()> {
        SystemFiles.make_private(directory)
    }
    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        SystemFiles.create_temp_directory(prefix)
    }
}

impl Disk for Vanishing {
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        SystemFiles.write_with_mode(path, contents, mode)
    }
    fn append_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        SystemFiles.append_with_mode(path, contents, mode)
    }
    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        SystemFiles.create_private_directories(path)
    }
    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>> {
        self.look("open", path)?;
        SystemFiles.open_to_read(path)
    }
    fn open_to_write(&self, path: &str, create: bool) -> io::Result<Box<dyn WritableFile>> {
        SystemFiles.open_to_write(path, create)
    }
}

/// A file that goes away while it is looked at is a missing file, and no write follows a folder that has gone.
#[tokio::test]
async fn what_goes_away_between_two_looks_is_missing() {
    let (folder, files) = project();
    let page = files.join(&[files.root(), "task", "index.html"]);
    files.write_file(&page, b"page").await.unwrap();
    let seen_by = |vanishing: Vanishing| {
        let local = LocalDisk {
            disk: Arc::new(vanishing),
            ..local_disk()
        };
        LocalArtifactFs::new(local, &folder.path().to_string_lossy(), None)
    };
    let nothing_goes = seen_by(Vanishing(|_, _| false));
    let read = nothing_goes.read_file(&page, 9).await.unwrap();
    assert_eq!(read.as_deref(), Some(b"page".as_slice()));

    let its_folder_goes = seen_by(Vanishing(|call, path| {
        call == "realpath" && path.ends_with("artifacts")
    }));
    assert_eq!(its_folder_goes.read_file(&page, 9).await.unwrap(), None);
    let file_goes = seen_by(Vanishing(|call, path| {
        call == "realpath" && path.ends_with("index.html")
    }));
    assert_eq!(file_goes.read_file(&page, 9).await.unwrap(), None);
    let goes_before_the_open = seen_by(Vanishing(|call, _| call == "open"));
    let opened = goes_before_the_open.open_read(&page).await.unwrap();
    assert!(opened.is_none());

    let all_above_goes = seen_by(Vanishing(|call, path| {
        call == "realpath" && !path.ends_with("artifacts")
    }));
    let deep = files.join(&[files.root(), "task", "deep", "index.html"]);
    all_above_goes.write_file(&deep, b"new").await.unwrap();
    let root_only_once = seen_by(Vanishing(|call, path| {
        static LOOKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        call == "realpath"
            && !(path.ends_with("artifacts")
                && LOOKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0)
    }));
    let refused = root_only_once.write_file(&page, b"new").await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Refused a path that leads out of the artifacts folder: index.html"
    );
    assert_eq!(fs::read_to_string(&page).unwrap(), "page");
}

#[tokio::test]
async fn a_write_that_cannot_open_its_file_is_told_and_makes_no_file() {
    let (_folder, files) = project();
    let page = files.join(&[files.root(), "task", "index.html"]);
    // The part is written beside the file first. A folder of its name is in the way.
    fs::create_dir_all(format!("{page}.00000001.tmp")).unwrap();
    let error = files
        .write_file(&page, b"new")
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("index.html.00000001.tmp"), "{error}");
    assert!(!Path::new(&page).exists());
}

#[tokio::test]
async fn a_look_that_fails_is_told_and_not_taken_for_a_missing_file() {
    let (_folder, files) = project();
    let page = files.join(&[files.root(), "task", "a\0b"]);
    assert!(files.read_file(&page, 9).await.is_err());
}

#[tokio::test]
async fn the_size_of_a_folder_leaves_out_what_a_link_in_it_leads_to() {
    let (folder, files) = project();
    let elsewhere = folder.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("big"), "0123456789").unwrap();
    let task = files.join(&[files.root(), "task"]);
    let page = files.join(&[&task, "index.html"]);
    files.write_file(&page, b"page").await.unwrap();
    link_folder(&elsewhere, &Path::new(&task).join("linked"));
    assert_eq!(files.tree_bytes(&task).await.unwrap(), 4);
}
