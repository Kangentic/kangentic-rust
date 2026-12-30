//! What the app changes in the home folder of a host, where the disk says no.

use crate::support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_remote_link::helper::home_files::Home;
use kangentic_remote_link::helper::host_files::HostFiles;
use kangentic_remote_link::helper::json_patch::JsonFilePatcher;
use kangentic_remote_link::protocol::messages::{
    JsonPatchRefusal, JsonPatchRequest, RemoveFilesParams, WriteFilesParams,
};
use serde_json::{Value, json};
use support::{DiskStep, MemoryFiles, START_MS};

const HOME: &str = "/home/dev";
const FILE: &str = "/home/dev/a.json";

fn fail(disk: &MemoryFiles, call: &str, path: &str, code: &str) {
    disk.apply(&DiskStep::Fail {
        call: call.to_owned(),
        path: path.to_owned(),
        code: code.to_owned(),
    });
}

fn only_if_new() -> WriteFilesParams {
    let files: Value = json!({ "files": [{ "path": FILE, "content": "new", "expect": null }] });
    serde_json::from_value(files).unwrap()
}

/// Some mounted homes have no hard links, so the file gets its name by a rename, which would replace one.
#[test]
fn a_file_that_must_be_new_replaces_nothing_where_the_disk_has_no_hard_links() {
    let home = Home::new(HOME, 7);
    for code in ["EPERM", "ENOTSUP", "EOPNOTSUPP", "ENOSYS"] {
        let disk = MemoryFiles::new();
        fail(&disk, "link", FILE, code);
        let written = home.write_files(&disk, &only_if_new()).unwrap();
        assert_eq!(
            (written.written, disk.text(FILE).as_deref()),
            (1, Some("new"))
        );

        disk.write_text(FILE, "mine");
        let written = home.write_files(&disk, &only_if_new()).unwrap();
        assert_eq!(written.written, 0, "{code}");
        assert_eq!(written.conflicts, Some(vec![FILE.to_owned()]));
        assert_eq!(disk.text(FILE).as_deref(), Some("mine"));
        assert_eq!(
            disk.entries()
                .keys()
                .filter(|path| path.ends_with(".tmp"))
                .count(),
            0
        );
    }
}

#[test]
fn a_disk_that_cannot_say_whether_the_file_is_there_gets_no_file() {
    let disk = MemoryFiles::new();
    fail(&disk, "link", FILE, "EPERM");
    fail(&disk, "lstat", FILE, "EACCES");
    let error = Home::new(HOME, 7)
        .write_files(&disk, &only_if_new())
        .unwrap_err();
    assert!(error.has_code("EACCES"));
    assert_eq!(disk.text(FILE), None);
}

/// A file is removed only while it holds what the app put there, and one that cannot be read may hold anything.
#[test]
fn a_file_that_cannot_be_read_is_not_removed() {
    let disk = MemoryFiles::new();
    disk.write_text(FILE, "ours");
    fail(&disk, "readFile", FILE, "EACCES");
    let request: RemoveFilesParams =
        serde_json::from_value(json!({ "paths": [FILE], "expect": { FILE: "ours" } })).unwrap();
    let error = Home::new(HOME, 7)
        .remove_files(&disk, &request)
        .unwrap_err();
    assert!(error.has_code("EACCES"));
    assert_eq!(disk.text(FILE).as_deref(), Some("ours"));
}

#[test]
fn a_folder_that_the_disk_will_not_remove_is_reported() {
    let disk = MemoryFiles::new();
    let folder = "/home/dev/empty";
    disk.apply(&DiskStep::Folder {
        path: folder.to_owned(),
        age_ms: None,
    });
    fail(&disk, "rmdir", folder, "EACCES");
    let error = Home::new(HOME, 7)
        .remove_empty_folders(&disk, &[folder.to_owned()])
        .unwrap_err();
    assert!(error.has_code("EACCES"));
}

/// Two programs can find the same lock stale. The one that comes second must not take the other's new lock, or
/// both write the file.
#[tokio::test(start_paused = true)]
async fn a_lock_that_another_has_just_taken_over_is_left_to_it() {
    let disk = MemoryFiles::new();
    let lock = "/home/dev/.claude.json.lock";
    disk.apply(&DiskStep::Folder {
        path: lock.to_owned(),
        age_ms: Some(3_600_000.0),
    });
    let (looks, watched) = (Arc::new(AtomicUsize::new(0)), disk.clone());
    disk.on_call(move |call| {
        let is_look = call == format!("stat {lock}");
        // Between the first look and the second, the other program takes the lock and keeps it.
        if is_look && looks.fetch_add(1, Ordering::SeqCst) == 1 {
            watched.set_modified(lock, START_MS + 3_600_000.0);
        }
    });
    let files: Arc<dyn HostFiles> = Arc::new(disk.clone());
    let request: JsonPatchRequest = serde_json::from_value(json!({
        "path": FILE, "ops": [], "lockDirectory": lock,
    }))
    .unwrap();
    let answer = JsonFilePatcher::new(files, 7).patch(request).await.unwrap();
    assert_eq!(answer.reason, Some(JsonPatchRefusal::Locked));
    assert!(disk.entries().contains_key(lock));
}
