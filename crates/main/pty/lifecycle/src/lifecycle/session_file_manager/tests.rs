use std::collections::BTreeMap;
use std::io::ErrorKind;

use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::testing::disk::MemoryDisk;
use crate::testing::log::StoryLog;
use crate::testing::steps;

struct Noted(StoryLog);

impl SessionReaders for Noted {
    fn detach_history(&self, session_id: &str) {
        self.0.push(format!("history.detach {session_id}"));
    }

    fn detach_status(&self, session_id: &str) {
        self.0.push(format!("status.detach {session_id}"));
    }

    fn detach_status_without_cleanup(&self, session_id: &str) {
        self.0
            .push(format!("status.detachWithoutCleanup {session_id}"));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Register(String, Option<String>),
    DetachPreservingFiles(String),
    DetachOnPtyExit(String),
    DetachAndDelete(String),
    RemoveSession(String),
}

#[test]
fn files_go_or_stay_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "session-files") {
        let (log, disk) = (StoryLog::default(), Arc::new(MemoryDisk::new(case.files())));
        let manager = SessionFileManager::new(Rc::new(Noted(log.clone())), disk.clone());
        let told: Vec<_> = steps::<Step>(&case)
            .into_iter()
            .map(|step| {
                match step {
                    Step::Register(id, path) => manager.register(&id, path.as_deref()),
                    Step::DetachPreservingFiles(id) => manager.detach_preserving_files(&id),
                    Step::DetachOnPtyExit(id) => manager.detach_on_pty_exit(&id),
                    Step::DetachAndDelete(id) => manager.detach_and_delete(&id),
                    Step::RemoveSession(id) => manager.remove_session(&id),
                }
                let files: Vec<_> = disk.texts().into_keys().collect();
                json!({ "calls": log.take(), "files": files })
            })
            .collect();
        case.assert_returns(&told);
    }
}

#[test]
fn a_file_that_cannot_be_deleted_does_not_stop_the_rest() {
    let files = [("/s/one/settings.json", "{}"), ("/s/one/events.jsonl", "")];
    let files: BTreeMap<_, _> = files
        .into_iter()
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .collect();
    let disk = Arc::new(MemoryDisk::new(&files));
    disk.set_broken("/s/one/settings.json", Some(ErrorKind::PermissionDenied));
    let manager = SessionFileManager::new(Rc::new(Noted(StoryLog::default())), disk.clone());
    manager.register("one", Some("/s/one/status.json"));
    manager.detach_and_delete("one");
    assert!(disk.texts().is_empty());
}
