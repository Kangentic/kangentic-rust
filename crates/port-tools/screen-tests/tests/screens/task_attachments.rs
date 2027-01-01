//! The form for a new task: the files that a user pastes or drops into it, and how it closes. It asks before it throws away what somebody wrote.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "New Task Dialog Layout > the empty form is 840px wide, keeps a floor under its editor, and hints at files until text is typed",
        empty_form,
    ),
    (
        "Image Attachments > a pasted picture shows as a chip with its name and a thumbnail, and removing it takes the chip away",
        pasted_picture,
    ),
    (
        "Image Attachments > two attachments each get their own chip, open independently, and remove independently",
        two_pictures,
    ),
    (
        "Image Attachments > create task with attachments passes pendingAttachments",
        create_with_picture,
    ),
    (
        "Image Attachments > a rejected create keeps the pasted file and the description, and the next Create sends them",
        refused_create,
    ),
    (
        "Image Attachments > drop zone highlights on drag over",
        drop_zone,
    ),
    (
        "Escape Key Protection > escape on a dirty form prompts to discard; Keep editing stays, Discard closes",
        escape_when_dirty,
    ),
    (
        "Escape Key Protection > escape closes dialog when form is clean",
        escape_when_clean,
    ),
    (
        "Escape Key Protection > backdrop click on dirty form shows the discard confirm, and a drag from the form onto the backdrop does not",
        backdrop_when_dirty,
    ),
    (
        "Escape Key Protection > backdrop click on a clean form closes it (no confirm shown)",
        backdrop_when_clean,
    ),
    (
        "Focus Trap - Shift+Tab Wrap > Shift+Tab from the first focusable in the confirm wraps to the last; never reaches the background form",
        focus_trap,
    ),
]);

/// The form, open on a board of its own.
struct Form {
    page: Page,
    title: Locator,
    description: Locator,
    chips: Locator,
    create: Locator,
    /// The question whether to throw away what is in the form.
    question: Locator,
}

impl Form {
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        create_project(&page, &format!("Attachment Test {}", run_id()));
        expect(&page.locator(".fixed.inset-0"))
            .timeout(2_000)
            .to_have_count(0);
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .locator("text=Add task")
            .click();
        let title = page.locator(r#"input[placeholder="Task title"]"#);
        title.wait_visible(15_000);
        Self {
            title,
            description: page.locator("textarea"),
            chips: page.get_by_test_id("attachment-chip"),
            create: page.locator(r#"button[type="submit"]:has-text("Create")"#),
            question: page.locator(r#"h3:has-text("Discard unsaved changes?")"#),
            page,
        }
    }

    #[track_caller]
    fn click_button(&self, words: &str) {
        self.page
            .locator(&format!(r#"button:has-text("{words}")"#))
            .click();
    }

    /// Pastes a picture of one pixel.
    #[track_caller]
    fn paste_picture(&self) {
        self.description.evaluate(
            "(element) => {
              const picture = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
              const bytes = Uint8Array.from(atob(picture), (character) => character.charCodeAt(0));
              const clipboardData = new DataTransfer();
              clipboardData.items.add(new File([bytes], 'test.png', { type: 'image/png' }));
              element.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
            }",
        );
    }

    /// A place beside the form, which is on the layer behind it.
    #[track_caller]
    fn backdrop(&self) -> (f64, f64) {
        let middle = self.title.evaluate(
            "(element) => {
              const box = element.closest('.shadow-2xl').getBoundingClientRect();
              return box.top + box.height / 2;
            }",
        );
        (20.0, middle.as_f64().expect("the form has a place"))
    }

    #[track_caller]
    fn click_backdrop(&self) {
        let (x, y) = self.backdrop();
        self.page.mouse_click(x, y);
    }

    /// Presses a key four times. The focus may never leave the question for the form behind it.
    #[track_caller]
    fn expect_focus_stays(&self, key: &str) {
        for _ in 0..4 {
            self.page.press(key);
            let (is_in_question, is_on_title) = self.focus();
            assert!(is_in_question, "{key} left the question");
            assert!(!is_on_title, "{key} went to the title of the form");
        }
    }

    /// Whether the focus is in the question, and whether it is on the title of the form behind it.
    #[track_caller]
    fn focus(&self) -> (bool, bool) {
        self.page.read(
            "() => {
              const active = document.activeElement;
              const heading = [...document.querySelectorAll('h3')]
                .find((one) => one.textContent.includes('Discard unsaved changes?'));
              return [
                heading?.closest('.shadow-2xl')?.contains(active) ?? false,
                active instanceof HTMLInputElement && active.placeholder === 'Task title',
              ];
            }",
            Value::Null,
        )
    }
}

fn empty_form() {
    let form = Form::open();
    let page = &form.page;
    expect(&page.locator(r".w-\[840px\]")).to_be_visible();
    expect(&form.description).to_be_visible();
    let body = page.get_by_test_id("description-editor-body");
    expect(&body).to_be_visible();
    // The number itself is a matter of taste. Without any, the editor could shrink to nothing.
    let floor = body.evaluate("(element) => parseFloat(getComputedStyle(element).minHeight)");
    assert!(floor.as_f64() > Some(0.0), "the editor has no floor");

    let hint = page.locator("text=Paste or drop files here");
    expect(&page.locator("text=Describe the task for the agent...")).to_be_visible();
    expect(&hint).to_be_visible();
    // The switch to the preview says that already.
    expect(&page.locator("text=Markdown supported")).to_have_count(0);
    form.description.fill("hello");
    expect(&hint).not().to_be_visible();
    form.click_button("Cancel");
    form.click_button("Discard");
}

fn pasted_picture() {
    let form = Form::open();
    form.paste_picture();
    expect(&form.chips).to_have_count(1);
    expect(&form.chips.first()).to_contain_text(".png");
    let thumbnails = form.page.get_by_test_id("attachment-thumbnails");
    expect(&thumbnails).to_be_visible();
    expect(&thumbnails.locator("img").first()).to_be_visible();
    thumbnails
        .get_by_test_id("attachment-remove")
        .first()
        .click();
    expect(&thumbnails).not().to_be_visible();
    form.click_button("Cancel");
}

/// The second paste comes at once. It once read the list of files from before the first, and both got one name.
fn two_pictures() {
    let form = Form::open();
    form.paste_picture();
    form.paste_picture();
    let (first, second) = (form.chips.first(), form.chips.nth(1));
    expect(&form.chips).to_have_count(2);
    expect(&first.locator("img")).to_be_visible();
    expect(&second.locator("img")).to_be_visible();
    assert_ne!(first.inner_text().trim(), second.inner_text().trim());

    let overlay = form.page.get_by_test_id("attachment-preview-overlay");
    expect(&overlay).to_have_count(0);
    first.locator("img").click();
    expect(&overlay).to_be_visible();
    overlay.click();
    expect(&overlay).to_have_count(0);

    first.get_by_test_id("attachment-remove").click();
    expect(&form.chips).to_have_count(1);
    form.click_button("Cancel");
    form.click_button("Discard");
}

fn create_with_picture() {
    let form = Form::open();
    form.title.fill("Task with image");
    form.paste_picture();
    // Create would go without a file that is not there yet.
    expect(&form.chips).to_have_count(1);
    form.create.click();
    let card = form
        .page
        .get_by_test_id("swimlane")
        .locator("text=Task with image");
    expect(&card.first()).to_be_visible();
}

fn refused_create() {
    let form = Form::open();
    let page = &form.page;
    form.title.fill("Refused with a file");
    form.description.fill("Look at the picture.");
    form.paste_picture();
    expect(&form.chips).to_have_count(1);
    let file = form.chips.inner_text().trim().to_owned();

    // The first create is refused, and the one after it goes through.
    page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          const create = tasks.create;
          tasks.create = async () => {
            tasks.create = async (input) => {
              window.__sentFiles = (input.pendingAttachments ?? []).map((one) => one.filename);
              tasks.create = create;
              return create(input);
            };
            throw new Error('the picture could not be written');
          };
        }",
    );
    form.create.click();
    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't create task");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("The picture could not be written.");
    expect(&page.locator(".fixed.inset-0")).to_be_visible();
    expect(&form.title).to_have_value("Refused with a file");
    expect(&form.create).to_be_enabled();
    expect(&form.chips).to_have_count(1);
    expect(&form.chips).to_contain_text(&file);
    expect(&form.description).to_have_value("Look at the picture.");

    form.create.click();
    expect(&form.chips).to_have_count(0);
    assert_eq!(page.evaluate("() => window.__sentFiles"), json!([file]));
}

fn drop_zone() {
    let form = Form::open();
    let page = &form.page;
    let drag = |kind: &str| {
        page.locator(".space-y-3.relative").first().evaluate_with(
            "(element, kind) => {
              const dataTransfer = new DataTransfer();
              element.dispatchEvent(new DragEvent(kind, { bubbles: true, cancelable: true, dataTransfer }));
            }",
            kind,
        );
    };
    // The whole text, because the hint of the empty form has these words too.
    let overlay = page.locator(r#"text="Drop files here""#);
    drag("dragover");
    expect(&overlay).to_be_visible();
    drag("dragleave");
    expect(&overlay).not().to_be_visible();
}

fn escape_when_dirty() {
    let form = Form::open();
    form.title.fill("Some task title");
    form.page.press("Escape");
    expect(&form.question).to_be_visible();
    form.click_button("Keep editing");
    expect(&form.question).not().to_be_visible();
    expect(&form.title).to_be_visible();

    form.page.press("Escape");
    expect(&form.question).to_be_visible();
    form.click_button("Discard");
    expect(&form.title).not().to_be_visible();
}

fn escape_when_clean() {
    let form = Form::open();
    expect(&form.title).to_be_visible();
    form.page.press("Escape");
    expect(&form.title).not().to_be_visible();
}

fn backdrop_when_dirty() {
    let form = Form::open();
    form.title.fill("Backdrop test task");
    // Who marks text and lets go beside the form has not clicked there. A wrong close would ask as the button comes up. The click after it
    // is at the same place, so it shows that the drag did end on the backdrop.
    let (from_x, from_y) = form.title.bounding_box().middle();
    let (x, y) = form.backdrop();
    form.page.mouse_move(from_x, from_y);
    form.page.mouse_down();
    form.page.mouse_move_in(x, y, 5);
    form.page.mouse_up();
    settle_frames(&form.page, 2);
    assert_eq!(form.question.count(), 0, "the drag asked");

    form.click_backdrop();
    expect(&form.question).to_be_visible();
    expect(&form.title).to_be_visible();
    form.click_button("Discard");
    expect(&form.title).not().to_be_visible();
}

fn backdrop_when_clean() {
    let form = Form::open();
    form.click_backdrop();
    expect(&form.title).not().to_be_visible();
    expect(&form.question).not().to_be_visible();
}

fn focus_trap() {
    let form = Form::open();
    form.title.fill("Shift-Tab focus wrap task");
    form.page.press("Escape");
    expect(&form.question).to_be_visible();
    poll(|| form.focus().0).to_be(true);
    form.expect_focus_stays("Tab");
    form.expect_focus_stays("Shift+Tab");
    form.click_button("Discard");
    expect(&form.title).not().to_be_visible();
}
