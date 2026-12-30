//! A picture or a file that the user pastes or drops into a task's terminal reaches the agent as its path. Without these the agent hears
//! nothing of it, gets a path that it cannot open, or takes the path for its answer to a question.
//!
//! A program can ask the terminal to put pasted text between two marks. An agent does, and attaches a picture only from between them. A
//! plain shell does not, and gets the path as if somebody had typed it.
use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::json;

use crate::app::{WINDOW, mark_first_output, open_app};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::enable_bracketed_paste;

pub const FILE: File = File::free(&[
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > Ctrl+V with a clipboard image pastes the bare path as ONE bracketed packet under mode 2004",
        paste_to_an_agent,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > Ctrl+V with a clipboard image at a prompt that never enabled mode 2004 writes the plain path",
        paste_to_a_shell,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping a .png file pastes the bare path as a bracketed packet",
        drop_a_png,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping a file with empty MIME type but an image extension is still delivered as an image",
        drop_without_a_type,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping a .bmp file pastes the PNG copy main saved, so the CLI attaches it natively",
        drop_a_bmp,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping a decodable .bmp whose saveImage write fails falls back to the template on the original path",
        copy_cannot_be_saved,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping an image outside the native set that does not decode falls back to the template",
        drop_a_broken_bmp,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping two .png files pastes one packet per path",
        drop_two_files,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > a second drop landing while the first is mid-normalize queues behind it, so both arrive in order",
        second_drop_waits,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > a drop while the agent has a permission prompt open writes nothing and says the file was not sent",
        drop_on_a_question,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > a permission prompt that opens while a drop waits on its PNG copy refuses the drop",
        question_while_a_drop_waits,
    ),
    (
        "Image paste/drop on a real task terminal - bracketed paste delivery > dropping a non-image .txt file at a prompt without mode 2004 writes the bare quoted path (unchanged)",
        drop_a_text_file,
    ),
]);

const TITLE: &str = "Image Paste Reference Task";
const IN_CLIPBOARD: &str = "/tmp/kangentic-clipboard/pasted-image-test.png";
/// Where the core says that it saved the PNG it was given.
const PNG_COPY: &str = "/tmp/kangentic-clipboard/pasted-image-normalized.png";
/// A picture is read only when there is no text in the clipboard.
const PICTURE_IN_CLIPBOARD: &str = "
  try { navigator.clipboard.readText = async () => ''; } catch {}
  window.electronAPI.clipboard.readImage = async () => '/tmp/kangentic-clipboard/pasted-image-test.png';
";

/// A whole BMP of one red pixel, which the browser can read: the head of the file, the head of the picture, and the pixel.
#[rustfmt::skip]
const ONE_PIXEL_BMP: &[u8] = &[
    0x42, 0x4d, 58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0,
    40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0, 0, 0, 0, 0, 4, 0, 0, 0,
    0x13, 0x0b, 0, 0, 0x13, 0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0x00, 0x00, 0xff, 0x00,
];

/// The name of a file, its type and its bytes. One without bytes gets some that are no picture.
type Dropped<'a> = (&'a str, &'a str, &'a [u8]);

const PNG: Dropped = ("screenshot.png", "image/png", &[]);
const BMP: Dropped = ("diagram.bmp", "image/bmp", ONE_PIXEL_BMP);
const BROKEN_BMP: Dropped = ("diagram.bmp", "image/bmp", &[]);

/// What the page typed into a terminal, in one go.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Write {
    session_id: String,
    payload: String,
}

/// A pasted text as an agent gets it.
fn between_marks(text: &str) -> String {
    format!("\u{1b}[200~{text}\u{1b}[201~")
}

/// The window of a task with a running agent, and its terminal with the keyboard.
struct Task {
    page: Page,
}

impl Task {
    /// The program in the terminal is a shell: it has asked for no marks.
    #[track_caller]
    fn open_shell(script: &str) -> Self {
        let agent = OneAgent {
            lane: Some("Code Review"),
            task: json!({ "title": TITLE }),
            ..OneAgent::default()
        };
        let how = Open {
            switches: TERMINAL_TEXT,
            size: Some(WINDOW),
            ..Open::default()
        };
        let page = open_app(&how, &[&agent.seed(), script]);
        page.wait_for_selector("text=Kangentic", 15_000);
        let column = page.locator(r#"[data-swimlane-name="Code Review"]"#);
        column.wait_visible(15_000);
        column.locator(&format!("text={TITLE}")).first().click();
        let dialog = page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(5_000);
        mark_first_output(&page, SESSION);
        let input = dialog.locator(".xterm-helper-textarea").first();
        input.wait_attached(8_000);
        input.focus();
        let task = Self { page };
        task.forget_calls();
        task
    }

    /// The program in the terminal is an agent: it asks for the marks.
    #[track_caller]
    fn open_agent(script: &str) -> Self {
        let task = Self::open_shell(script);
        let dialog = task.page.get_by_test_id("task-detail-dialog");
        enable_bracketed_paste(&task.page, &dialog, SESSION);
        task.forget_calls();
        task
    }

    /// Forgets what was typed into terminals and which pictures were saved.
    #[track_caller]
    fn forget_calls(&self) {
        self.page.evaluate(
            "() => {
              window.electronAPI.sessions.__writeCalls.length = 0;
              window.electronAPI.clipboard.__saveImageCalls.length = 0;
            }",
        );
    }

    /// Drops files on the terminal, as if they were in `/mock/dropped`.
    #[track_caller]
    fn drop_files(&self, files: &[Dropped]) {
        self.page.evaluate_with(
            r#"(files) => {
              window.electronAPI.webUtils.getPathForFile = (file) => '/mock/dropped/' + file.name;
              const terminal = document.querySelector('.xterm-helper-textarea')?.closest('[data-testid="terminal-tab-container"]');
              const target = terminal?.querySelector('.z-20');
              if (!target) throw new Error('there is nothing to drop on');
              const dataTransfer = new DataTransfer();
              for (const [name, type, bytes] of files) {
                const content = bytes.length > 0 ? new Uint8Array(bytes) : 'fake-bytes';
                dataTransfer.items.add(new File([content], name, { type }));
              }
              target.dispatchEvent(new DragEvent('drop', { dataTransfer, bubbles: true, cancelable: true }));
            }"#,
            files,
        );
    }

    /// What the agent does now, such as `permission` when it asks whether it may do something.
    #[track_caller]
    fn set_activity(&self, activity: &str) {
        self.page.evaluate_with(
            "([session, activity]) => {
              window.__zustandStores.session.setState((current) => ({
                sessionActivity: { ...current.sessionActivity, [session]: activity },
              }));
            }",
            [SESSION, activity],
        );
    }

    /// The core cannot save the picture.
    #[track_caller]
    fn refuse_copies(&self) {
        self.page.evaluate(
            "() => {
              const { clipboard } = window.electronAPI;
              clipboard.saveImage = async (png) => {
                clipboard.__saveImageCalls.push(png ? png.byteLength : 0);
                return null;
              };
            }",
        );
    }

    /// The core takes its time to save the picture, until `release_copy`.
    #[track_caller]
    fn hold_copies(&self) {
        self.page.evaluate(
            "() => {
              const { clipboard } = window.electronAPI;
              clipboard.saveImage = (png) => {
                clipboard.__saveImageCalls.push(png ? png.byteLength : 0);
                return new Promise((resolve) => { window.__releaseCopy = resolve; });
              };
            }",
        );
    }

    #[track_caller]
    fn expect_copy_asked(&self) {
        poll(|| self.copies().len()).timeout(3_000).to_be(1);
    }

    #[track_caller]
    fn release_copy(&self) {
        self.page
            .evaluate_with("(path) => { window.__releaseCopy(path); }", PNG_COPY);
    }

    /// The sizes of the pictures that the core was asked to save.
    #[track_caller]
    fn copies(&self) -> Vec<usize> {
        self.page
            .read("() => window.electronAPI.clipboard.__saveImageCalls", ())
    }

    #[track_caller]
    fn writes(&self) -> Vec<Write> {
        self.page
            .read("() => window.electronAPI.sessions.__writeCalls", ())
    }

    /// All that was typed into terminals.
    #[track_caller]
    fn written(&self) -> String {
        self.writes()
            .into_iter()
            .map(|write| write.payload)
            .collect()
    }

    #[track_caller]
    fn wait_for_writes(&self, count: usize) {
        poll(|| self.writes().len()).timeout(3_000).to_be(count);
    }

    #[track_caller]
    fn only_write(&self) -> Write {
        self.wait_for_writes(1);
        self.writes().remove(0)
    }

    /// One text came, and it came to this agent.
    #[track_caller]
    fn expect_only(&self, text: &str) {
        let write = self.only_write();
        assert_eq!(write.session_id, SESSION);
        assert_eq!(write.payload, text);
    }

    #[track_caller]
    fn expect_not_sent(&self) {
        let notice = self
            .page
            .get_by_test_id("toast-title")
            .having_text("File not sent");
        expect(&notice).timeout(3_000).to_be_visible();
        assert_eq!(self.writes().len(), 0);
    }
}

fn paste_to_an_agent() {
    let task = Task::open_agent(PICTURE_IN_CLIPBOARD);
    task.page.press("Control+v");
    // The agent opens a PNG by itself, so there are no words around the path.
    task.expect_only(&between_marks(IN_CLIPBOARD));
}

fn paste_to_a_shell() {
    let task = Task::open_shell(PICTURE_IN_CLIPBOARD);
    task.page.press("Control+v");
    task.expect_only(IN_CLIPBOARD);
}

fn drop_a_png() {
    let task = Task::open_agent("");
    task.drop_files(&[PNG]);
    task.expect_only(&between_marks("/mock/dropped/screenshot.png"));
}

/// Some programs, such as the file explorer of Windows, do not say of what type a file is. Then its name counts.
fn drop_without_a_type() {
    let task = Task::open_agent("");
    task.drop_files(&[("screenshot.png", "", &[])]);
    task.expect_only(&between_marks("/mock/dropped/screenshot.png"));
}

/// The agent cannot open a BMP, so it gets a copy as PNG.
fn drop_a_bmp() {
    let task = Task::open_agent("");
    task.drop_files(&[BMP]);
    task.expect_only(&between_marks(PNG_COPY));
    let copies = task.copies();
    assert_eq!(copies.len(), 1);
    assert!(copies[0] > 0);
    // The same size would be the BMP itself, passed on as it was.
    assert_ne!(copies[0], ONE_PIXEL_BMP.len());
}

fn copy_cannot_be_saved() {
    let task = Task::open_agent("");
    task.refuse_copies();
    task.drop_files(&[BMP]);
    task.expect_only(&between_marks(
        "Read this image: /mock/dropped/diagram.bmp ",
    ));
    // The core was asked, so the picture itself was fine.
    assert_eq!(task.copies().len(), 1);
}

fn drop_a_broken_bmp() {
    let task = Task::open_agent("");
    task.drop_files(&[BROKEN_BMP]);
    task.expect_only(&between_marks(
        "Read this image: /mock/dropped/diagram.bmp ",
    ));
    let copies = task.copies();
    assert!(copies.is_empty(), "{copies:?}");
}

/// Two paths between one pair of marks would be one path to the agent, and it would attach neither. The space between them is inside of
/// the first, for a shell. In how many goes all this is typed does not matter.
fn drop_two_files() {
    let task = Task::open_agent("");
    task.drop_files(&[
        ("first.png", "image/png", &[]),
        ("second.png", "image/png", &[]),
    ]);
    let first = between_marks("/mock/dropped/first.png ");
    let second = between_marks("/mock/dropped/second.png");
    poll(|| task.written())
        .timeout(3_000)
        .to_be(first + &second);
    let sessions: BTreeSet<String> = task
        .writes()
        .into_iter()
        .map(|write| write.session_id)
        .collect();
    assert_eq!(sessions, BTreeSet::from([SESSION.to_owned()]));
}

fn second_drop_waits() {
    let task = Task::open_agent("");
    task.hold_copies();
    task.drop_files(&[BMP]);
    task.drop_files(&[("after.png", "image/png", &[])]);
    // The first one waits for the core, and the second behind it.
    task.expect_copy_asked();
    assert_eq!(task.writes().len(), 0);

    task.release_copy();
    task.wait_for_writes(2);
    let after = between_marks("/mock/dropped/after.png");
    assert_eq!(task.written(), between_marks(PNG_COPY) + &after);
}

/// A question of the agent would take the path for its answer, and the file would be lost.
fn drop_on_a_question() {
    let task = Task::open_agent("");
    task.set_activity("permission");
    task.drop_files(&[PNG]);
    task.expect_not_sent();

    // Once it has its answer, the same file goes through. An agent that waits for the next message is not one that asks.
    for activity in ["thinking", "idle"] {
        task.forget_calls();
        task.set_activity(activity);
        task.drop_files(&[PNG]);
        assert_eq!(
            task.only_write().payload,
            between_marks("/mock/dropped/screenshot.png"),
            "a drop while the agent is {activity}"
        );
    }
}

fn question_while_a_drop_waits() {
    let task = Task::open_agent("");
    task.set_activity("thinking");
    task.hold_copies();
    task.drop_files(&[BMP]);
    task.expect_copy_asked();
    task.set_activity("permission");
    task.release_copy();
    task.expect_not_sent();
}

fn drop_a_text_file() {
    let task = Task::open_shell("");
    task.drop_files(&[("notes.txt", "text/plain", &[])]);
    task.expect_only("/mock/dropped/notes.txt");
}
