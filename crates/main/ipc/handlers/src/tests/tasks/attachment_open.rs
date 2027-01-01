//! A file of a card that is opened, with the cases of `tests/unit/attachment-open-helper.test.ts`.

use std::cell::RefCell;
use std::io::ErrorKind;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::files::open_path::{PathOpener, SystemShell};
use serde_json::{Value, json};

use crate::attachment_open::{AttachmentPlace, OpenableAttachment, open_attachment_file};
use crate::tests::bench::Bench;
use crate::tests::fake_disk::FakeDisk;
use crate::tests::world::{FakeApp, World};

impl SystemShell for FakeApp {
    fn open_path(&self, path: &str) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let opened = self.later("open", json!([path]));
        Box::pin(async move { Ok(serde_json::from_value(opened.await?)?) })
    }

    fn show_item_in_folder(&self, path: &str) {
        self.tell("show", json!([path]))
    }
}

const STORED: &str = "C:\\stored\\a1_report.pdf";
const COPY: &str = "C:\\temp\\kangentic-attachments\\a1_report.pdf";

struct Opening {
    bench: Rc<Bench>,
    disk: Rc<FakeDisk>,
    opener: PathOpener,
    ended: Rc<RefCell<Option<String>>>,
}

impl Opening {
    /// `answer` is what the system says of the file.
    fn new(answer: Value) -> Self {
        let bench = Bench::new();
        let world: World =
            serde_json::from_value(json!({ "answers": { "open": answer } })).unwrap();
        let fake = FakeApp::new(&bench, world);
        let disk = FakeDisk::default();
        disk.put(STORED, "contents");
        disk.put("C:\\temp\\other", "");
        Self {
            opener: PathOpener {
                shell: fake.clone(),
                timers: bench.timers.clone(),
                background: bench.clone(),
                reports: fake,
            },
            bench,
            disk: Rc::new(disk),
            ended: Rc::default(),
        }
    }

    fn open(&self, platform: Platform, file_name: &'static str) -> Vec<Value> {
        let (opener, disk, ended) = (self.opener.clone(), self.disk.clone(), self.ended.clone());
        kangentic_workflows::agent::agent_app::Background::spawn(
            &*self.bench,
            Box::pin(async move {
                let place = AttachmentPlace {
                    files: &*disk,
                    platform,
                    temp_folder: "C:\\temp",
                };
                let attachment = OpenableAttachment {
                    id: "a1",
                    filename: file_name,
                    file_path: STORED,
                };
                let answer = open_attachment_file(&opener, place, attachment, None).await;
                ended.replace(Some(answer.unwrap()));
            }),
        );
        self.bench.settle();
        self.bench.events()
    }

    fn after(&self, milliseconds: f64) -> Vec<Value> {
        self.bench.tick(milliseconds);
        self.bench.settle();
        self.bench.events()
    }

    fn answer(&self) -> Option<String> {
        self.ended.borrow().clone()
    }
}

#[test]
fn opens_the_stored_file_or_shows_it_in_its_folder() {
    let opening = Opening::new(json!(""));
    assert_eq!(
        opening.open(Platform::Linux, "report.pdf"),
        [json!(["open", STORED])]
    );
    assert_eq!(opening.answer().as_deref(), Some(""));

    let opening = Opening::new(json!("No application"));
    let shown = [json!(["open", STORED]), json!(["show", STORED])];
    assert_eq!(opening.open(Platform::MacOs, "report.pdf"), shown);
    assert_eq!(opening.answer().as_deref(), Some("No application"));
}

#[test]
fn stops_waiting_for_a_program_and_shows_a_file_that_fails_later() {
    let opening = Opening::new(json!({ "$after": 9000, "$value": "No application" }));
    opening.open(Platform::Linux, "report.pdf");
    opening.after(4999.0);
    assert_eq!(opening.answer(), None);
    assert!(opening.after(1.0).is_empty());
    assert_eq!(opening.answer().as_deref(), Some(""));
    assert_eq!(opening.after(4000.0), [json!(["show", STORED])]);

    let tags = json!({ "area": "system", "step": "open_path_rejected" });
    let refused = json!(["report", "handler_step", "It broke", tags, {}]);
    let cases = [
        (json!(""), Vec::new()),
        (json!({ "$throws": "It broke" }), vec![refused]),
    ];
    for (late, heard) in cases {
        let opening = Opening::new(json!({ "$after": 9000, "$value": late }));
        opening.open(Platform::Linux, "report.pdf");
        assert!(opening.after(5000.0).is_empty());
        assert_eq!(opening.answer().as_deref(), Some(""));
        assert_eq!(opening.after(5000.0), heard);
    }
}

#[test]
fn a_system_that_refuses_answers_at_once_and_never_with_nothing() {
    let cases = [
        ("It broke", "It broke"),
        ("", "The file could not be opened."),
    ];
    for (thrown, answer) in cases {
        let opening = Opening::new(json!({ "$throws": thrown }));
        let tags = json!({ "area": "system", "step": "open_path_rejected" });
        let asked = [
            json!(["open", STORED]),
            json!(["report", "handler_step", thrown, tags, {}]),
            json!(["show", STORED]),
        ];
        assert_eq!(opening.open(Platform::Linux, "report.pdf"), asked);
        assert_eq!(opening.answer().as_deref(), Some(answer));
        assert!(opening.after(10_000.0).is_empty());
    }
}

#[test]
fn windows_opens_a_copy() {
    let opening = Opening::new(json!(""));
    assert_eq!(
        opening.open(Platform::Windows, "report.pdf"),
        [json!(["open", COPY])]
    );
    assert_eq!(opening.disk.read(COPY).unwrap(), b"contents");

    // One of the same size is the same file.
    opening.disk.put(COPY, "CONTENTS");
    opening.open(Platform::Windows, "report.pdf");
    assert_eq!(opening.disk.read(COPY).unwrap(), b"CONTENTS");
    opening.disk.put(COPY, "old");
    opening.open(Platform::Windows, "report.pdf");
    assert_eq!(opening.disk.read(COPY).unwrap(), b"contents");

    // A program may hold the copy.
    opening.disk.put(COPY, "old");
    opening
        .disk
        .fail("write", COPY, ErrorKind::PermissionDenied);
    assert_eq!(
        opening.open(Platform::Windows, "report.pdf"),
        [json!(["open", STORED])]
    );

    let renamed = opening.open(Platform::Windows, "a:b?.pdf");
    let name = kangentic_db_repositories::attachment_disk_name("a1", "a:b?.pdf");
    assert_eq!(
        renamed,
        [json!([
            "open",
            format!("C:\\temp\\kangentic-attachments\\{name}")
        ])]
    );
}

/// The system never gets a blank or a letter of another alphabet in the name of the file.
#[test]
fn windows_opens_a_name_of_blanks_and_other_alphabets() {
    let opening = Opening::new(json!(""));
    assert_eq!(
        opening.open(Platform::Windows, "Über uns 報.pdf"),
        [json!([
            "open",
            "C:\\temp\\kangentic-attachments\\a1__ber_uns__.pdf"
        ])]
    );
}
