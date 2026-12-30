//! Attachments, whose files are in memory. The disk behaves as the recorder's does.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kangentic_database::DatabaseKind::Project;
use kangentic_db_repositories::{
    AttachmentFiles, AttachmentRepository, BacklogAttachmentRepository, LocalAttachmentFiles,
    NewAttachment, RepositoryError, read_file_as_attachment,
};
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

use crate::harness::{Answer, CRATE, Values, World, answer, replay, sure};

/// The files with their bytes, and the folders that were made.
#[derive(Default)]
pub struct Disk {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    folders: RefCell<BTreeSet<String>>,
    /// A path that nobody may look at or remove.
    refused: RefCell<Option<String>>,
    /// Only half of the next file finds room.
    is_full: Cell<bool>,
    /// How many files were read.
    reads: Cell<usize>,
}

impl Disk {
    fn contents(&self) -> Value {
        let files: Vec<(String, String)> = self
            .files
            .borrow()
            .iter()
            .map(|(path, bytes)| (path.clone(), STANDARD.encode(bytes)))
            .collect();
        json!([files, *self.folders.borrow()])
    }

    /// Whether anything is in the folder.
    fn has_entries(&self, folder: &str) -> bool {
        let start = format!("{folder}/");
        let (files, folders) = (self.files.borrow(), self.folders.borrow());
        files
            .keys()
            .chain(folders.iter())
            .any(|path| path.starts_with(&start))
    }

    fn is_folder(&self, path: &str) -> bool {
        self.folders.borrow().contains(path) || self.has_entries(path)
    }
}

fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

fn failed(kind: io::ErrorKind, text: &str, call: &str, path: &str) -> io::Error {
    io::Error::new(kind, format!("{text}, {call} '{path}'"))
}

fn missing(call: &str, path: &str) -> io::Error {
    failed(
        io::ErrorKind::NotFound,
        "ENOENT: no such file or directory",
        call,
        path,
    )
}

/// The disk of a computer with this system.
struct Computer<'a> {
    disk: &'a Disk,
    windows: bool,
}

impl AttachmentFiles for Computer<'_> {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        if self.disk.files.borrow().contains_key(&slashes(path)) {
            let kind = io::ErrorKind::AlreadyExists;
            return Err(failed(kind, "EEXIST: file already exists", "mkdir", path));
        }
        self.disk.folders.borrow_mut().insert(slashes(path));
        Ok(())
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let key = slashes(path);
        if !self.disk.is_folder(key.rsplit_once('/').unwrap().0) {
            return Err(missing("open", path));
        }
        if self.disk.is_full.get() {
            let part = bytes[..bytes.len() / 2].to_vec();
            self.disk.files.borrow_mut().insert(key, part);
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.disk.files.borrow_mut().insert(key, bytes.to_vec());
        Ok(())
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.disk.reads.set(self.disk.reads.get() + 1);
        let key = slashes(path);
        if let Some(bytes) = self.disk.files.borrow().get(&key) {
            return Ok(bytes.clone());
        }
        if self.disk.is_folder(&key) {
            let text = "EISDIR: illegal operation on a directory, read";
            return Err(io::Error::new(io::ErrorKind::IsADirectory, text));
        }
        Err(missing("open", path))
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        let key = slashes(path);
        if self.disk.refused.borrow().as_ref() == Some(&key) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        match self.disk.files.borrow().get(&key) {
            Some(bytes) => Ok(bytes.len() as u64),
            None if self.disk.is_folder(&key) => Ok(0),
            None => Err(missing("stat", path)),
        }
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let key = slashes(path);
        if self.disk.refused.borrow().as_ref() == Some(&key) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let removed = self.disk.files.borrow_mut().remove(&key);
        removed.map(|_| ()).ok_or_else(|| missing("unlink", path))
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        let key = slashes(path);
        if self.disk.has_entries(&key) {
            let kind = io::ErrorKind::DirectoryNotEmpty;
            return Err(failed(
                kind,
                "ENOTEMPTY: directory not empty",
                "rmdir",
                path,
            ));
        }
        if self.disk.folders.borrow_mut().remove(&key) {
            Ok(())
        } else {
            Err(missing("rmdir", path))
        }
    }

    fn windows_paths(&self) -> bool {
        self.windows
    }
}

/// `replacePathPrefix` for the paths of these recordings, which have no `..` and one letter case.
fn replace_path_prefix(windows: bool) -> impl Fn(&str, &str, &str) -> Option<String> {
    let separator = if windows { '\\' } else { '/' };
    move |target, old_prefix, new_prefix| {
        let rest = target.strip_prefix(old_prefix)?;
        (rest.is_empty() || rest.starts_with(separator)).then(|| format!("{new_prefix}{rest}"))
    }
}

fn add_a_task(world: &World) {
    world
        .connection
        .execute_batch(
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at)
             SELECT 'a', 'a', id, 0, 't', 't' FROM swimlanes LIMIT 1",
        )
        .unwrap();
}

/// Makes the calls that change the disk itself, and says what each call left there.
fn on_disk(
    world: &World,
    method: &str,
    values: &Values<'_>,
    call: impl FnOnce() -> Answer,
) -> Answer {
    let disk = &world.disk;
    let before = disk.contents();
    let result = match method {
        "makeFolder" => sure(disk.folders.borrow_mut().insert(values.text(0))).map(|_| Value::Null),
        "putFile" => {
            let bytes = values.text(1).into_bytes();
            disk.files.borrow_mut().insert(values.text(0), bytes);
            Ok(Value::Null)
        }
        "dropFile" => {
            disk.files.borrow_mut().remove(&values.text(0));
            Ok(Value::Null)
        }
        _ => call(),
    };
    let after = disk.contents();
    if after != before {
        world.asked.push(after);
    }
    result
}

/// Replays the recordings of one of the two repositories, which have the same methods.
macro_rules! replay_attachments {
    ($repository:ident, $windows:literal, $linux:literal) => {
        for (fixture, windows) in [($windows, true), ($linux, false)] {
            let replace = replace_path_prefix(windows);
            replay(fixture, Project, |world, method, values| {
                let computer = Computer {
                    disk: &world.disk,
                    windows,
                };
                let attachments = $repository::new(&world.connection, &world.stamps, &computer);
                on_disk(world, method, values, || match method {
                    "list" => answer(attachments.list(&values.text(0))),
                    "getById" => answer(attachments.get_by_id(&values.text(0))),
                    "getPathsForTask" => answer(attachments.get_paths_for_task(&values.text(0))),
                    "add" => {
                        let file = NewAttachment {
                            filename: &values.text(2),
                            base64_data: &values.text(3),
                            media_type: &values.text(4),
                        };
                        answer(attachments.add(&values.text(0), &values.text(1), file))
                    }
                    "remove" => answer(attachments.remove(&values.text(0))),
                    "deleteByTaskId" => answer(attachments.delete_by_task_id(&values.text(0))),
                    "getDataUrl" => answer(attachments.get_data_url(&values.text(0))),
                    "rewritePathPrefix" => answer(attachments.rewrite_path_prefix(
                        &values.text(0),
                        &values.text(1),
                        &replace,
                    )),
                    "healMovedFiles" => {
                        answer(attachments.heal_moved_files(&values.text(0), &replace))
                    }
                    other => panic!("{other}"),
                })
            });
        }
    };
}

#[test]
fn attachments() {
    replay_attachments!(
        AttachmentRepository,
        "attachments-windows",
        "attachments-linux"
    );
}

#[test]
fn backlog_attachments() {
    replay_attachments!(
        BacklogAttachmentRepository,
        "backlog-attachments-windows",
        "backlog-attachments-linux"
    );
}

#[test]
fn files_to_attach() {
    for (fixture, windows) in [
        ("read-file-as-attachment-windows", true),
        ("read-file-as-attachment-linux", false),
    ] {
        for case in load(CRATE, fixture) {
            let disk = Disk::default();
            for (path, text) in case.files() {
                let bytes = text.clone().into_bytes();
                disk.files.borrow_mut().insert(slashes(path), bytes);
            }
            let computer = Computer {
                disk: &disk,
                windows,
            };
            let (path, name): (String, Option<String>) = (case.argument(0), case.argument(1));
            case.assert_result(&read_file_as_attachment(&computer, &path, name.as_deref()));
        }
    }
}

/// A stored file that cannot be looked at may still be there, so its row stays. The recorder's disk refuses
/// nothing, so this is not recorded.
#[test]
fn a_file_that_cannot_be_looked_at_has_not_moved() {
    let world = World::new(Project);
    add_a_task(&world);
    let computer = Computer {
        disk: &world.disk,
        windows: false,
    };
    let attachments = AttachmentRepository::new(&world.connection, &world.stamps, &computer);
    world.disk.folders.borrow_mut().insert("/old".to_owned());
    let file = NewAttachment {
        filename: "one.png",
        base64_data: "",
        media_type: "image/png",
    };
    let stored = attachments.add("/old", "a", file).unwrap().file_path;
    let moved = stored.replacen("/old", "/new", 1);
    world.disk.files.borrow_mut().insert(moved, Vec::new());
    let replace = replace_path_prefix(false);

    world.disk.refused.replace(Some(stored.clone()));
    assert_eq!(attachments.heal_moved_files("/new", &replace).unwrap(), 0);
    world.disk.refused.replace(None);
    world.disk.files.borrow_mut().remove(&stored);
    assert_eq!(attachments.heal_moved_files("/new", &replace).unwrap(), 1);
}

/// Another program on Windows can hold a file open. The file stays then, as in 0.74.0, and nothing else does.
#[test]
fn a_file_that_cannot_be_removed_holds_up_no_other() {
    let world = World::new(Project);
    let sql = "INSERT INTO backlog_tasks (id, title, description, priority, labels, position, created_at, updated_at)
               VALUES ('b', 'b', '', 0, '[]', 0, 't', 't')";
    world.connection.execute_batch(sql).unwrap();
    let computer = Computer {
        disk: &world.disk,
        windows: true,
    };
    let attachments = BacklogAttachmentRepository::new(&world.connection, &world.stamps, &computer);
    let add = |filename: &str| {
        let file = NewAttachment {
            filename,
            base64_data: "b25l",
            media_type: "text/plain",
        };
        attachments.add("/repo", "b", file).unwrap()
    };
    let (alone, first, last) = (add("alone.txt"), add("first.txt"), add("last.txt"));
    let hold = |path: &str| world.disk.refused.replace(Some(slashes(path)));

    hold(&alone.file_path);
    attachments.remove(&alone.id).unwrap();
    let left = attachments.list("b").unwrap();
    assert!(left.iter().all(|file| file.id != alone.id));
    assert_eq!(left.len(), 2);

    hold(&first.file_path);
    attachments.delete_by_task_id("b").unwrap();
    assert_eq!(attachments.list("b").unwrap().len(), 0);
    let files = world.disk.files.borrow();
    assert!(files.contains_key(&slashes(&first.file_path)));
    assert!(!files.contains_key(&slashes(&last.file_path)));
}

/// The recorder's disk is never full. What was written stays there, as in 0.74.0, and no row names it.
#[test]
fn a_disk_that_fills_up_within_a_file_leaves_no_row() {
    let world = World::new(Project);
    add_a_task(&world);
    let computer = Computer {
        disk: &world.disk,
        windows: false,
    };
    let attachments = AttachmentRepository::new(&world.connection, &world.stamps, &computer);
    let add = || {
        let file = NewAttachment {
            filename: "one.txt",
            base64_data: "b25lb25l",
            media_type: "text/plain",
        };
        attachments.add("/repo", "a", file)
    };
    world.disk.is_full.set(true);
    assert!(add().is_err());
    assert_eq!(attachments.list("a").unwrap().len(), 0);
    let parts: Vec<Vec<u8>> = world.disk.files.borrow().values().cloned().collect();
    assert_eq!(parts, [b"one"]);

    world.disk.is_full.set(false);
    add().unwrap();
    assert_eq!(attachments.list("a").unwrap().len(), 1);
}

/// A file over the limit is refused before it is read.
#[test]
fn a_file_that_is_too_large() {
    let disk = Disk::default();
    let bytes = vec![0; 50 * 1024 * 1024 + 1];
    disk.files.borrow_mut().insert("/big.bin".to_owned(), bytes);
    let computer = Computer {
        disk: &disk,
        windows: false,
    };
    let refused = read_file_as_attachment(&computer, "/big.bin", None);
    let text = "File too large (50MB). Maximum attachment size is 50MB.";
    assert!(matches!(refused, Err(RepositoryError::Refused(reason)) if reason == text));
    assert_eq!(disk.reads.get(), 0, "its size is asked for first");
}

/// The real disk, in a folder of its own: the file is there after `add`, and all of it is gone after a delete.
#[test]
fn attachments_on_this_computer() {
    let root = std::env::temp_dir().join(format!("kangentic-attachments-{}", std::process::id()));
    let project = root.to_str().unwrap().to_owned();
    let world = World::new(Project);
    add_a_task(&world);
    let files = LocalAttachmentFiles;
    let attachments = AttachmentRepository::new(&world.connection, &world.stamps, &files);
    let file = NewAttachment {
        filename: "a.txt",
        base64_data: "b25l",
        media_type: "text/plain",
    };
    let added = attachments.add(&project, "a", file).unwrap();
    assert_eq!(std::fs::read(&added.file_path).unwrap(), b"one");
    assert_eq!(
        attachments.get_data_url(&added.id).unwrap(),
        "data:text/plain;base64,b25l"
    );
    std::fs::remove_file(&added.file_path).unwrap();
    let gone = attachments.get_data_url(&added.id).unwrap_err();
    assert_eq!(gone.to_string(), "Attachment file not found: a.txt");
    attachments.delete_by_task_id("a").unwrap();
    assert!(!root.join(".kangentic/tasks/a").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

/// The count on a backlog card is written after the file and its row, in no transaction, as in 0.74.0. A count
/// that cannot be written is an error, and the file and its row stay.
#[test]
fn a_count_of_attachments_that_cannot_be_written_is_an_error() {
    let world = World::new(Project);
    let sql = "INSERT INTO backlog_tasks (id, title, description, priority, labels, position, created_at, updated_at)
               VALUES ('b', 'b', '', 0, '[]', 0, 't', 't');
               CREATE TRIGGER fails BEFORE UPDATE ON backlog_tasks
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END";
    world.connection.execute_batch(sql).unwrap();
    let computer = Computer {
        disk: &world.disk,
        windows: false,
    };
    let attachments = BacklogAttachmentRepository::new(&world.connection, &world.stamps, &computer);
    let file = NewAttachment {
        filename: "one.txt",
        base64_data: "b25l",
        media_type: "text/plain",
    };
    assert!(attachments.add("/repo", "b", file).is_err());
    assert_eq!(attachments.list("b").unwrap().len(), 1);
    assert_eq!(world.disk.files.borrow().len(), 1);
}
