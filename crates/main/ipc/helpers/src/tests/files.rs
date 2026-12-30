//! What the helpers do with files. The recorder has no shell, no clipboard and no temp folder, so those cases come
//! from `tests/unit/attachment-open-helper.test.ts` and `tests/unit/clipboard-image.test.ts`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_shared_types::Session;
use serde_json::{Value, json};
use std::io::ErrorKind;

use super::bench::Bench;
use super::cases;
use super::fake_disk::FakeDisk;
use super::world::{FakeApp, World};
use crate::app::{Failure, Sessions};
use crate::attachment_open::{AttachmentPlace, OpenableAttachment, open_attachment_file};
use crate::clipboard_image::{
    CLIPBOARD_TEMP_MAX_AGE_MS, CLIPBOARD_TEMP_MAX_FILES, Clipboard, ClipboardEntry, PastedImages,
    Picture, cap_clipboard_image, read_clipboard_image, write_clipboard_image,
};
use crate::open_path::{PathOpener, SystemShell};
use crate::project_setup::{ensure_local_ignores, remove_local_ignores};
use crate::session_folders::{FolderRemoval, remove_session_folders};
use kangentic_port_fixtures::Log;

#[test]
fn keeps_its_files_out_of_the_projects_git() {
    for case in cases("local-ignores") {
        let disk = FakeDisk::of(&case);
        for step in case.argument::<Vec<String>>(1) {
            if step == "ensure" {
                ensure_local_ignores(&disk, Platform::Linux, "/p");
            } else {
                remove_local_ignores(&disk, Platform::Linux, "/p").unwrap();
            }
        }
        case.assert_files(&disk.files());
    }
}

/// The recorder's disk makes a folder whose parent is missing, so this is from `tests/unit/project-setup.test.ts`.
#[test]
fn does_not_bring_back_a_project_that_is_gone() {
    let disk = FakeDisk::default();
    disk.put("/elsewhere/README.md", "");
    ensure_local_ignores(&disk, Platform::Linux, "/p");
    assert_eq!(
        Vec::from_iter(disk.files().into_keys()),
        ["/elsewhere/README.md"]
    );
}

impl FolderRemoval for FakeDisk {
    fn remove(&self, folder: String) -> LocalBoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move { Ok(self.remove_tree(&folder)?) })
    }
}

#[test]
fn removes_the_folders_of_sessions_that_are_over() {
    for case in cases("session-folders") {
        let disk = FakeDisk::of(&case);
        let world = json!({ "answers": { "sessions": case.argument::<Vec<Session>>(0) } });
        let sessions = FakeApp::new(&Bench::new(), serde_json::from_value(world).unwrap());
        let ids: Vec<String> = case.argument(1);
        let sessions: &dyn Sessions = &*sessions;
        remove_session_folders(Platform::Linux, &disk, sessions, "/p", &ids)
            .now_or_never()
            .unwrap();
        case.assert_files(&disk.files());
    }
}

/// Lets no folder of one session go, and writes down what it is asked to remove.
struct OneStays(RefCell<Vec<String>>);

impl FolderRemoval for OneStays {
    fn remove(&self, folder: String) -> LocalBoxFuture<'_, Result<(), Failure>> {
        let stays = folder.ends_with("/first");
        self.0.borrow_mut().push(folder);
        Box::pin(async move {
            if stays {
                Err("EBUSY: resource busy or locked".into())
            } else {
                Ok(())
            }
        })
    }
}

#[test]
fn a_session_folder_that_will_not_go_keeps_no_other() {
    let log = Log::listen();
    let sessions = FakeApp::new(&Bench::new(), serde_json::from_value(json!({})).unwrap());
    let sessions: &dyn Sessions = &*sessions;
    let removal = OneStays(RefCell::default());
    let ids = ["first".to_owned(), "second".to_owned()];
    remove_session_folders(Platform::Linux, &removal, sessions, "/p", &ids)
        .now_or_never()
        .unwrap();
    assert_eq!(
        *removal.0.borrow(),
        [
            "/p/.kangentic/sessions/first",
            "/p/.kangentic/sessions/second"
        ]
    );
    log.assert_says(
        &[
            "WARN",
            "Failed to remove session dir /p/.kangentic/sessions/first",
        ],
        &[],
    );
}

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
        kangentic_workflows::agent_app::Background::spawn(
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

#[derive(Default)]
struct FakePicture {
    width: f64,
    height: f64,
    is_empty: bool,
    resizes_to_nothing: bool,
    resized: Rc<RefCell<Vec<(f64, f64)>>>,
}

fn picture(width: f64, height: f64) -> FakePicture {
    FakePicture {
        width,
        height,
        ..FakePicture::default()
    }
}

impl Picture for FakePicture {
    fn is_empty(&self) -> bool {
        self.is_empty
    }

    fn size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    fn resized(&self, width: f64, height: f64) -> Rc<dyn Picture> {
        self.resized.borrow_mut().push((width, height));
        Rc::new(FakePicture {
            is_empty: self.resizes_to_nothing,
            ..picture(width, height)
        })
    }

    fn to_png(&self) -> Vec<u8> {
        format!("{}x{}", self.width, self.height).into_bytes()
    }
}

#[test]
fn caps_a_picture_by_its_long_edge() {
    let cases = [
        (
            3840.0,
            2160.0,
            false,
            Some((2000.0, 1125.0)),
            (2000.0, 1125.0),
        ),
        (
            1500.0,
            4000.0,
            false,
            Some((750.0, 2000.0)),
            (750.0, 2000.0),
        ),
        (1200.0, 800.0, false, None, (1200.0, 800.0)),
        (
            3840.0,
            2160.0,
            true,
            Some((2000.0, 1125.0)),
            (3840.0, 2160.0),
        ),
    ];
    for (width, height, resizes_to_nothing, asked, size) in cases {
        let grabbed = FakePicture {
            resizes_to_nothing,
            ..picture(width, height)
        };
        let resized = grabbed.resized.clone();
        assert_eq!(cap_clipboard_image(Rc::new(grabbed)).size(), size);
        assert_eq!(resized.take(), Vec::from_iter(asked));
    }
}

const NOW: f64 = 1_800_000_000_000.0;
const HOURS: i64 = 60 * 60 * 1000;

/// The folder of pasted pictures, with files of these ages in hours.
fn pasted(files: &[(&str, i64)]) -> (Arc<FakeDisk>, PastedImages) {
    let disk = Arc::new(FakeDisk::default());
    for (name, age) in files {
        let path = format!("/tmp/kangentic-clipboard/{name}");
        disk.put_at(&path, "png-bytes", 1_800_000_000_000 - age * HOURS, 1);
    }
    let pictures = PastedImages::new(disk.clone(), Platform::Linux, "/tmp");
    (disk, pictures)
}

fn left(disk: &FakeDisk) -> Vec<String> {
    let files = disk.files().into_keys();
    files
        .map(|path| path.replace("/tmp/kangentic-clipboard/", ""))
        .collect()
}

#[test]
fn removes_pasted_pictures_that_are_old_or_too_many() {
    let day = CLIPBOARD_TEMP_MAX_AGE_MS;
    let all = CLIPBOARD_TEMP_MAX_FILES;
    type Files = &'static [(&'static str, i64)];
    let cases: [(Files, usize, &[&str]); 5] = [
        (
            &[("pasted-image-1.png", 1), ("pasted-image-2.png", 5)],
            all,
            &["pasted-image-1.png", "pasted-image-2.png"],
        ),
        (
            &[
                ("pasted-image-1.png", 1),
                ("pasted-image-2.png", 24),
                ("pasted-image-3.png", 30),
            ],
            all,
            &["pasted-image-1.png", "pasted-image-2.png"],
        ),
        (
            &[
                ("pasted-image-0.png", 0),
                ("pasted-image-1.png", 3),
                ("pasted-image-2.png", 2),
                ("pasted-image-3.png", 1),
            ],
            2,
            &["pasted-image-0.png", "pasted-image-3.png"],
        ),
        (
            &[("important.png", 100), ("pasted-image-1.png", 100)],
            all,
            &["important.png"],
        ),
        (
            &[
                ("pasted-image-1.png", 1),
                ("pasted-image-2.png", 2),
                ("pasted-image-3.png", 90),
            ],
            1,
            &["pasted-image-1.png"],
        ),
    ];
    for (files, max_files, expected) in cases {
        let (disk, pictures) = pasted(files);
        pictures.prune(day, max_files, NOW);
        assert_eq!(left(&disk), expected);
    }
    let (_, pictures) = pasted(&[]);
    pictures.prune(day, all, NOW);

    let (disk, pictures) = pasted(&[
        ("pasted-image-1.png", 90),
        ("pasted-image-2.png", 91),
        ("pasted-image-3.png", 92),
    ]);
    disk.put_folder("/tmp/kangentic-clipboard/pasted-image-folder");
    disk.fail(
        "stat",
        "/tmp/kangentic-clipboard/pasted-image-1.png",
        ErrorKind::PermissionDenied,
    );
    disk.fail(
        "remove",
        "/tmp/kangentic-clipboard/pasted-image-2.png",
        ErrorKind::PermissionDenied,
    );
    pictures.prune(day, all, NOW);
    assert_eq!(left(&disk), ["pasted-image-1.png", "pasted-image-2.png"]);
    assert!(disk.exists("/tmp/kangentic-clipboard/pasted-image-folder"));
}

#[test]
fn writes_a_pasted_picture_and_reads_only_those() {
    // When the disk of the test says that a new file was written.
    let now = 1_767_225_600_000.0;
    let (disk, pictures) = pasted(&[("pasted-image-old.png", 9999)]);
    let paths = [(); 2].map(|()| {
        pictures
            .write(Rc::new(picture(4000.0, 2000.0)), now)
            .unwrap()
    });
    let names = [
        "pasted-image-1767225600000-0.png",
        "pasted-image-1767225600000-1.png",
    ];
    assert_eq!(left(&disk), names);
    assert_eq!(paths[1], format!("/tmp/kangentic-clipboard/{}", names[1]));
    assert_eq!(pictures.read(&paths[0]).unwrap(), b"2000x1000");
    assert!(
        pictures
            .read("/tmp/kangentic-clipboard/pasted-image-gone.png")
            .is_none()
    );
    let others = [
        "/tmp/pasted-image-1.png",
        "/tmp/kangentic-clipboard/other.png",
        "/tmp/kangentic-clipboard/pasted-image-.png",
        "/tmp/kangentic-clipboard/pasted-image-a.b.png",
        "/tmp/kangentic-clipboard/pasted-image-\u{e9}.png",
    ];
    for path in others {
        assert!(!pictures.is_pasted_image(path), "{path}");
    }
    assert!(
        pictures.is_pasted_image(
            "/tmp/kangentic-clipboard/../kangentic-clipboard/pasted-image-a_B-1.png"
        )
    );
    let next = format!("{}/pasted-image-1767225600000-2.png", pictures.folder());
    disk.fail("write", &next, ErrorKind::StorageFull);
    assert_eq!(pictures.write(Rc::new(picture(1.0, 1.0)), now), None);
}

/// The formats of an item. One with no bytes is no file, and one that is empty does not decode.
struct FakeEntry(
    Vec<(&'static str, Option<&'static str>)>,
    Rc<RefCell<Vec<&'static str>>>,
);

impl ClipboardEntry for FakeEntry {
    fn types(&self) -> Vec<String> {
        self.0.iter().map(|(name, _)| (*name).to_owned()).collect()
    }

    fn bytes<'a>(
        &'a self,
        content_type: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Vec<u8>>, Failure>> {
        let (name, bytes) = self
            .0
            .iter()
            .find(|(name, _)| *name == content_type)
            .unwrap();
        self.1.borrow_mut().push(name);
        let answer = match *bytes {
            Some("broken") => Err("The clipboard changed".into()),
            bytes => Ok(bytes.map(|text| text.as_bytes().to_vec())),
        };
        Box::pin(async { answer })
    }
}

struct FakeClipboard {
    entries: Vec<Rc<dyn ClipboardEntry>>,
    written: RefCell<Vec<Vec<u8>>>,
}

impl Clipboard for FakeClipboard {
    fn read(&self) -> LocalBoxFuture<'_, Result<Vec<Rc<dyn ClipboardEntry>>, Failure>> {
        Box::pin(async { Ok(self.entries.clone()) })
    }

    fn write_png(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<(), Failure>> {
        self.written.borrow_mut().push(png);
        Box::pin(async { Err("It is held".into()) })
    }

    #[expect(clippy::cast_precision_loss, reason = "a short text")]
    fn decode(&self, bytes: &[u8]) -> Rc<dyn Picture> {
        Rc::new(FakePicture {
            is_empty: bytes.is_empty(),
            ..picture(bytes.len() as f64, 1.0)
        })
    }
}

#[test]
fn reads_the_first_picture_that_decodes() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let entry = |formats: &[(&'static str, Option<&'static str>)]| -> Rc<dyn ClipboardEntry> {
        Rc::new(FakeEntry(formats.to_vec(), asked.clone()))
    };
    let clipboard = |entries| FakeClipboard {
        entries,
        written: RefCell::default(),
    };
    let read = |clipboard: &FakeClipboard| {
        let found = read_clipboard_image(clipboard).now_or_never().unwrap();
        (found.map(|picture| picture.size().0), asked.take())
    };
    let several = clipboard(vec![
        entry(&[("text/plain", Some("text"))]),
        entry(&[
            ("image/webp", Some("w")),
            ("image/jpeg", Some("")),
            ("image/png", None),
        ]),
        entry(&[("image/png", Some("four")), ("image/jpeg", Some("j"))]),
    ]);
    let order = vec!["image/png", "image/jpeg", "image/webp"];
    assert_eq!(read(&several), (Some(1.0), order));
    let best = clipboard(vec![entry(&[
        ("image/jpeg", Some("j")),
        ("image/png", Some("four")),
    ])]);
    assert_eq!(read(&best), (Some(4.0), vec!["image/png"]));
    let broken = clipboard(vec![entry(&[
        ("image/png", Some("broken")),
        ("image/gif", Some("g")),
    ])]);
    assert_eq!(read(&broken), (None, vec!["image/png"]));
    assert_eq!(read(&clipboard(Vec::new())), (None, Vec::new()));

    let target = clipboard(Vec::new());
    let nothing = FakePicture {
        is_empty: true,
        ..FakePicture::default()
    };
    for picture in [&nothing, &picture(2.0, 1.0)] {
        write_clipboard_image(&target, picture)
            .now_or_never()
            .unwrap();
    }
    assert_eq!(target.written.take(), [b"2x1"]);
}
