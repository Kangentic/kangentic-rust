//! An attachment that cannot be saved or removed says so. Without that a pasted picture never appears, or one that is still there
//! looks gone, and nothing on the screen tells why.
use crate::app::{create_project, launch_page, run_id};
use crate::board::create_task;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Attachment remove failure > a rejected attachments.remove surfaces the \"Couldn't remove\" warning toast, and the chip stays",
        remove_fails,
    ),
    (
        "Attachment add failure > a rejected attachments.add surfaces a warning toast naming the file, and adds no chip",
        add_fails,
    ),
]);

#[track_caller]
fn open() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Attachment Add Failure Test {}", run_id()));
    page
}

/// Makes a task in To Do and clicks its card. A task without a session opens in its edit form at once.
#[track_caller]
fn open_task(page: &Page, title: &str) -> Locator {
    create_task(page, title, "");
    page.locator(&format!("text={title}")).first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
}

/// Pastes a picture of one pixel into the description. The app gives a pasted file a name of its own, and the first one of a task
/// is `pasted-image-1.png`.
#[track_caller]
fn paste_image(page: &Page) {
    page.evaluate(
        r#"() => {
          const textarea = document.querySelector('[data-testid="task-description"]');
          if (!textarea) throw new Error('the description is not there');
          const picture = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
          const bytes = Uint8Array.from(atob(picture), (letter) => letter.charCodeAt(0));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([bytes], 'clipboard-image.png', { type: 'image/png' }));
          textarea.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }"#,
    );
}

fn chips(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("attachment-chip")
}

/// The notice that has these words has this title and this text.
#[track_caller]
fn expect_toast(page: &Page, words: &str, title: &str, body: &str) {
    let toast = page.get_by_test_id("toast").having_text(words);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
    expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
}

/// Nothing but the title was typed, so Escape asks no question.
#[track_caller]
fn close(page: &Page, dialog: &Locator) {
    page.press("Escape");
    expect(dialog).not().to_be_visible();
}

fn remove_fails() {
    let page = open();
    let dialog = open_task(&page, "Attachment Remove Failure Task");
    paste_image(&page);
    expect(&chips(&dialog)).to_have_count(1);

    page.evaluate(
        "() => {
          window.electronAPI.attachments.remove = async () => {
            throw new Error('EBADF: bad file descriptor, unlink');
          };
        }",
    );
    dialog.get_by_test_id("attachment-remove").click();
    expect_toast(
        &page,
        "Couldn't remove attachment",
        "Couldn't remove attachment",
        "EBADF: bad file descriptor, unlink.",
    );
    // The file is still there, so its chip is too.
    expect(&chips(&dialog)).to_have_count(1);
    close(&page, &dialog);
}

fn add_fails() {
    let page = open();
    page.evaluate(
        "() => {
          window.electronAPI.attachments.add = async () => {
            throw new Error('EBADF: bad file descriptor, write');
          };
        }",
    );
    let dialog = open_task(&page, "Attachment Add Failure Task");
    paste_image(&page);
    expect_toast(
        &page,
        "pasted-image-1.png",
        "Couldn't add \"pasted-image-1.png\"",
        "EBADF: bad file descriptor, write.",
    );
    // No chip for a file that was not saved.
    expect(&chips(&dialog)).to_have_count(0);
    close(&page, &dialog);
}
