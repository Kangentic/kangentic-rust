//! The annotation drafts on a real folder: the cases of `browser-annotation-drafts.test.ts`, and recordings.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use kangentic_browser_sessions::pane::annotation_drafts::{
    AnnotationDrafts, CAPTURE_PRUNE_GRACE, DraftDisk, LocalDisk, annotation_capture_path,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::runtime::Handle;

use crate::cases;

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

struct Rig {
    project: TempDir,
    drafts: AnnotationDrafts,
}

impl Rig {
    fn new() -> Self {
        Self::on(Arc::new(LocalDisk))
    }

    fn on(disk: Arc<dyn DraftDisk>) -> Self {
        Self {
            project: tempfile::tempdir().unwrap(),
            drafts: AnnotationDrafts::new(disk, Handle::current()),
        }
    }

    fn project(&self) -> &Path {
        self.project.path()
    }

    async fn save(&self, draft: &Value) {
        self.drafts
            .save(self.project(), "task-1", draft)
            .unwrap()
            .await
            .unwrap();
    }

    async fn load(&self, owner: &str) -> Option<Value> {
        self.drafts
            .load(self.project(), owner)
            .unwrap()
            .await
            .unwrap()
    }

    async fn capture(&self) -> String {
        self.drafts
            .save_capture(self.project(), "task-1", PNG)
            .unwrap()
            .await
            .unwrap()
    }

    fn has(&self, capture: &str) -> bool {
        annotation_capture_path(self.project(), "task-1", capture)
            .unwrap()
            .exists()
    }

    /// As if it were taken a while ago.
    fn age(&self, capture: &str) {
        let file = annotation_capture_path(self.project(), "task-1", capture).unwrap();
        let old = SystemTime::now() - CAPTURE_PRUNE_GRACE - Duration::from_secs(1);
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }

    fn has_folder(&self) -> bool {
        self.project()
            .join(".kangentic/browser-annotations/task-1")
            .exists()
    }
}

fn draft_with(captures: &[Option<&str>]) -> Value {
    let annotations: Vec<Value> = captures
        .iter()
        .enumerate()
        .map(|(index, capture)| {
            json!({
                "id": format!("a{index}"),
                "note": format!("note {index}"),
                "url": "http://localhost:5173/",
                "items": [{"id": format!("i{index}"), "kind": "drawing", "strokes": [[{"x": 1, "y": 2}]]}],
                "captureId": capture,
            })
        })
        .collect();
    json!({"version": 1, "annotations": annotations, "activeId": "a0"})
}

#[tokio::test]
async fn reads_back_what_was_saved() {
    let rig = Rig::new();
    let draft = draft_with(&[None]);
    rig.save(&draft).await;
    assert_eq!(rig.load("task-1").await, Some(draft));
    assert_eq!(rig.load("task-2").await, None);
}

#[tokio::test]
async fn writes_the_text_the_original_writes() {
    for case in cases("save-annotation-draft") {
        let rig = Rig::new();
        let saved = match rig.drafts.save(
            rig.project(),
            "command-terminal::p::slot-1",
            &case.argument(0),
        ) {
            Ok(saving) => saving.await,
            Err(error) => Err(error),
        };
        case.assert_result(&saved);
        let file = ".kangentic/browser-annotations/command-terminal--p--slot-1/draft.json";
        let written = fs::read_to_string(rig.project().join(file));
        case.assert_files(
            &written
                .into_iter()
                .map(|text| (format!("/repo/{file}"), text))
                .collect(),
        );
    }
}

#[tokio::test]
async fn deletes_only_old_captures_a_save_no_longer_names() {
    let rig = Rig::new();
    let (kept, replaced, fresh) = (
        rig.capture().await,
        rig.capture().await,
        rig.capture().await,
    );
    rig.age(&kept);
    rig.age(&replaced);
    rig.save(&draft_with(&[Some(&kept)])).await;
    assert!(rig.has(&kept));
    assert!(!rig.has(&replaced));
    assert!(rig.has(&fresh));
}

#[tokio::test]
async fn discards_the_draft_and_its_captures_together() {
    let rig = Rig::new();
    let capture = rig.capture().await;
    rig.save(&draft_with(&[Some(&capture)])).await;
    rig.drafts
        .discard(rig.project(), "task-1", false)
        .unwrap()
        .await
        .unwrap();
    assert_eq!(rig.load("task-1").await, None);
    assert!(!rig.has_folder());
}

#[tokio::test]
async fn drops_what_a_closing_pane_sends_after_its_session_ended() {
    let rig = Rig::new();
    rig.save(&draft_with(&[None])).await;
    rig.drafts
        .discard(rig.project(), "task-1", true)
        .unwrap()
        .await
        .unwrap();
    // A plain discard leaves the retirement in place.
    rig.drafts
        .discard(rig.project(), "task-1", false)
        .unwrap()
        .await
        .unwrap();
    rig.save(&draft_with(&[None])).await;
    let late = rig
        .drafts
        .save_capture(rig.project(), "task-1", PNG)
        .unwrap()
        .await;
    assert_eq!(
        late.unwrap_err().to_string(),
        "Annotation draft was discarded"
    );
    assert!(!rig.has_folder());
}

#[tokio::test]
async fn a_draft_that_cannot_be_deleted_is_an_error() {
    let rig = Rig::on(Arc::new(HeldDisk {
        keeps_folders: true,
        ..HeldDisk::default()
    }));
    rig.save(&draft_with(&[None])).await;
    let discarding = rig.drafts.discard(rig.project(), "task-1", false).unwrap();
    let error = discarding.await.unwrap_err();
    assert_eq!(error.to_string(), "the disk is broken");
    assert!(rig.has_folder());
}

#[tokio::test]
async fn runs_in_the_order_it_was_asked_not_the_order_it_was_awaited() {
    let rig = Rig::new();
    let saving = rig
        .drafts
        .save(rig.project(), "task-1", &draft_with(&[None]))
        .unwrap();
    let discarding = rig.drafts.discard(rig.project(), "task-1", false).unwrap();
    discarding.await.unwrap();
    saving.await.unwrap();
    assert!(!rig.has_folder());
}

#[tokio::test]
async fn refuses_what_is_no_picture() {
    let rig = Rig::new();
    for case in cases("refuse-annotation-capture") {
        let refused = rig.drafts.save_capture(
            rig.project(),
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        );
        case.assert_result(&refused.map(|_| "saved"));
    }
    assert!(!rig.has_folder());
}

/// A disk whose file another program holds for the first renames.
#[derive(Default)]
struct HeldDisk {
    refusals: AtomicU32,
    renames: Mutex<u32>,
    keeps_folders: bool,
}

impl DraftDisk for HeldDisk {
    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        LocalDisk.read(file)
    }
    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        LocalDisk.write(file, bytes)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        *self.renames.lock().unwrap() += 1;
        let left = self.refusals.load(Ordering::SeqCst);
        if left > 0 {
            self.refusals.store(left - 1, Ordering::SeqCst);
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        LocalDisk.rename(from, to)
    }
    fn remove_file(&self, file: &Path) -> io::Result<()> {
        LocalDisk.remove_file(file)
    }
    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        if self.keeps_folders {
            return Err(io::Error::other("the disk is broken"));
        }
        LocalDisk.remove_folder(folder)
    }
    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>> {
        LocalDisk.names_in(folder)
    }
    fn modified(&self, file: &Path) -> io::Result<SystemTime> {
        LocalDisk.modified(file)
    }
}

#[tokio::test]
async fn waits_for_a_file_another_program_holds_five_times_at_most() {
    for (refusals, works) in [(2, true), (5, false)] {
        let disk = Arc::new(HeldDisk {
            refusals: AtomicU32::new(refusals),
            ..HeldDisk::default()
        });
        let rig = Rig::on(disk.clone());
        let saved = rig
            .drafts
            .save(rig.project(), "task-1", &draft_with(&[None]))
            .unwrap()
            .await;
        assert_eq!(saved.is_ok(), works);
        assert_eq!(*disk.renames.lock().unwrap(), if works { 3 } else { 5 });
        let folder = rig.project().join(".kangentic/browser-annotations/task-1");
        // No temporary file stays behind.
        assert_eq!(fs::read_dir(folder).unwrap().count(), usize::from(works));
    }
}
