//! The cases of the original's `activity-snapshot-writer.test.ts`, on a folder of the test's own.

use std::sync::Mutex;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::ActivityStatsSnapshot;
use serde_json::Value;
use tempfile::TempDir;
use tokio::task::LocalSet;

use super::*;

struct OnThisThread;

impl Background for OnThisThread {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(work);
    }
}

/// The disk, and which files were written to it.
#[derive(Default)]
struct Watched {
    written: Mutex<Vec<PathBuf>>,
    folders: Mutex<usize>,
}

impl SnapshotFiles for Watched {
    fn make_folder(&self, folder: &Path) -> io::Result<()> {
        *self.folders.lock().unwrap() += 1;
        DiskSnapshotFiles.make_folder(folder)
    }

    fn replace(&self, file: &Path, text: &str) -> io::Result<()> {
        self.written.lock().unwrap().push(file.to_owned());
        DiskSnapshotFiles.replace(file, text)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        DiskSnapshotFiles.remove(file)
    }
}

fn snapshot(pending_tools: u32) -> ActivityStatsSnapshot {
    let text = format!(
        r#"{{"sessionId":"one","activity":"idle","reason":{{"kind":"idle","since":1700000000000}},
        "pendingToolCount":{pending_tools},"subagentDepth":0,"backgroundShellIds":[],"anonymousBackgroundShellCount":0,
        "exemptBackgroundShellIds":[],"turnActive":false,"permissionPending":false,"permissionAwaitedToolId":null,
        "permissionWaitKind":null,"msSinceLastSignal":null,"lastSignalAt":null,"lastPtyOutputAt":null,
        "msSincePtyOutput":null,"pendingIdleArmed":false,"needsUserSince":1700000000000,"idleHintPending":false,
        "retryFailurePending":false,"recentTransitions":[],"compensationCounters":{{"staleThinking":0,"bgShellHatch":0,
        "stuckPendingTools":0,"forceThinking":0,"forceIdle":0,"unmatchedBgShellEnd":0,"ignoredInnerSubagentStop":0,
        "duplicateSubagentStop":0,"duplicateSubagentStart":0,"internalAgentToolEvent":0,"stuckSubagent":0}},
        "recentPtyChunks":[]}}"#
    );
    serde_json::from_str(&text).unwrap()
}

fn in_a_folder<Work: Future<Output = ()>>(work: impl FnOnce(TempDir, Arc<Watched>) -> Work) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let work = work(tempfile::tempdir().unwrap(), Arc::default());
    runtime.block_on(LocalSet::new().run_until(work));
}

fn writer(folder: &Path, files: &Arc<Watched>) -> Rc<ActivitySnapshotWriter> {
    ActivitySnapshotWriter::new(folder.to_owned(), files.clone(), Rc::new(OnThisThread))
}

fn pending_tools_in(file: &Path) -> Value {
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.starts_with("{\n  \"sessionId\": \"one\",\n"), "{text}");
    serde_json::from_str::<Value>(&text).unwrap()["pendingToolCount"].clone()
}

#[test]
fn writes_the_newest_snapshot_and_makes_the_folder() {
    in_a_folder(|root, files| async move {
        let folder = root.path().join("dumps").join("nested");
        let writer = writer(&folder, &files);
        for pending in 0..5 {
            writer.write("one", snapshot(pending));
        }
        writer.flush().await;
        assert_eq!(pending_tools_in(&folder.join("one.json")), 4);
        assert_eq!(
            files.written.lock().unwrap().len(),
            1,
            "one file for one moment"
        );
        writer.write("one", snapshot(9));
        writer.flush().await;
        assert_eq!(pending_tools_in(&folder.join("one.json")), 9);
        assert!(!folder.join("one.json.tmp").exists());
        assert_eq!(*files.folders.lock().unwrap(), 1);
    });
}

#[test]
fn removes_a_file_that_is_being_written() {
    in_a_folder(|root, files| async move {
        let writer = writer(root.path(), &files);
        writer.remove("one").await;
        writer.write("one", snapshot(0));
        writer.remove("one").await;
        assert!(!root.path().join("one.json").exists());
        writer.write("one", snapshot(0));
        writer.flush().await;
        assert!(root.path().join("one.json").exists());
        writer.remove("one").await;
        writer.remove("one").await;
        assert!(!root.path().join("one.json").exists());
    });
}

#[test]
fn says_nothing_when_the_disk_refuses() {
    in_a_folder(|root, files| async move {
        std::fs::write(root.path().join("a-file"), "data").unwrap();
        let no_folder = writer(&root.path().join("a-file").join("dumps"), &files);
        for _ in 0..2 {
            no_folder.write("one", snapshot(0));
            no_folder.flush().await;
        }
        assert_eq!(*files.folders.lock().unwrap(), 2, "it tries again");
        assert!(files.written.lock().unwrap().is_empty());

        std::fs::create_dir(root.path().join("one.json")).unwrap();
        std::fs::create_dir(root.path().join("two.json.tmp")).unwrap();
        let writer = writer(root.path(), &files);
        writer.write("one", snapshot(0));
        writer.write("two", snapshot(0));
        writer.flush().await;
        assert!(root.path().join("one.json").is_dir());
        assert!(!root.path().join("two.json").exists());
    });
}

/// `writeDebugSnapshot` of the telemetry: another folder gets a writer of its own, and so does one that comes back.
#[test]
fn follows_the_setting_to_another_folder() {
    in_a_folder(|root, files| async move {
        let folder = Rc::new(RefCell::new(Some(root.path().join("a"))));
        let setting = folder.clone();
        let dumps = SnapshotDumps::new(
            Box::new(move || setting.borrow().clone()),
            files.clone(),
            Rc::new(OnThisThread),
        );
        let dump = async |to: Option<&str>| {
            *folder.borrow_mut() = to.map(|name| root.path().join(name));
            if let Some(folder) = dumps.folder() {
                dumps.write(&folder, "one", snapshot(0));
                let writer = dumps.writer.borrow().clone();
                writer.unwrap().flush().await;
            }
            *files.folders.lock().unwrap()
        };
        assert_eq!(dump(Some("a")).await, 1);
        assert_eq!(dump(Some("a")).await, 1);
        assert_eq!(dump(Some("b")).await, 2);
        assert_eq!(dump(None).await, 2);
        assert_eq!(dump(Some("b")).await, 3);
        assert!(root.path().join("a").join("one.json").exists());
        assert!(root.path().join("b").join("one.json").exists());
    });
}
