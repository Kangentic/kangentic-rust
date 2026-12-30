//! The pictures of a message in the Artifacts view, once the core has said which of them went. Without this a picture that never
//! reached the agent is gone from the message box, or a paste does nothing and says nothing.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Artifacts view image messages > a send keeps exactly the images main could not carry and says so, and the eleventh image is refused",
    images_after_a_send,
)]);

/// The app with an artifact of a running task open.
#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let page = open_app(
        &how,
        &[include_str!("seeds/artifacts_image_message_outcomes.js")],
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-task-id="task-img"]"#)
        .get_by_text("Image task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    page.get_by_test_id("artifacts-view-toggle").click();
    page.get_by_test_id("artifacts-view-card").first().click();
    page
}

/// The rows of the message box, one for each picture.
fn notes(page: &Page) -> Locator {
    page.get_by_test_id("artifact-note")
}

fn toast_title(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("toast-title").having_text(words)
}

#[track_caller]
fn paste_image(page: &Page) {
    page.evaluate(
        r#"async () => {
          const canvas = document.createElement('canvas');
          canvas.width = 120;
          canvas.height = 300;
          const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([blob], 'shot', { type: 'image/png' }));
          document.querySelector('[data-testid="artifact-notes-input"]')?.dispatchEvent(
            new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }),
          );
        }"#,
    );
}

/// Pastes this many pictures, each after the row of the one before is there.
#[track_caller]
fn paste_images(page: &Page, count: usize) {
    for count in 1..=count {
        paste_image(page);
        expect(&notes(page)).to_have_count(count);
    }
}

/// Sends the message, which is the one with this number, and has the core answer like this.
#[track_caller]
fn send(page: &Page, number: u32, answer: &Value) {
    page.evaluate_with(
        "(answer) => { window.__mockArtifactSendResult = answer; }",
        answer,
    );
    let field = page.get_by_test_id("artifact-notes-input");
    field.click();
    field.press("Enter");
    poll(|| page.evaluate("() => (window.__mockArtifactSends ?? []).length")).to_be(number);
}

/// The numbers of the pictures that the message in this place had, counted from 0.
#[track_caller]
fn sent_images(page: &Page, place: usize) -> Vec<u32> {
    page.read(
        "(place) => window.__mockArtifactSends[place].input.images.map((image) => image.number)",
        place,
    )
}

fn images_after_a_send() {
    set_timeout(60_000);
    let page = open();
    let notes = notes(&page);

    // Only picture 2 goes. The other two stay, with new numbers.
    paste_images(&page, 3);
    send(
        &page,
        1,
        &json!({ "outcome": "sent", "sessionId": "session-1", "imagesNotSent": [1, 3] }),
    );
    assert_eq!(sent_images(&page, 0), [1, 2, 3]);
    expect(&toast_title(&page, "Couldn't send 2 images")).to_be_visible();
    expect(&page.get_by_text("Still in the message box to send again.")).to_be_visible();
    expect(&notes).to_have_count(2);
    expect(&notes.nth(0)).to_contain_text("Image 1");
    expect(&notes.nth(1)).to_contain_text("Image 2");

    // A message that waits for the next agent leaves its pictures here, and says so.
    send(
        &page,
        2,
        &json!({ "outcome": "held", "sessionId": null, "imagesNotSent": [1, 2] }),
    );
    assert_eq!(sent_images(&page, 1), [1, 2]);
    expect(&toast_title(&page, "Held for the next agent")).to_be_visible();
    expect(&page.get_by_text("Your images wait in the message box until an agent runs."))
        .to_be_visible();
    expect(&notes).to_have_count(2);

    // All of it goes, so no row stays and nothing is said about pictures.
    send(
        &page,
        3,
        &json!({ "outcome": "sent", "sessionId": "session-1" }),
    );
    expect(&notes).to_have_count(0);
    assert_eq!(toast_count_right_now(&page, "Couldn't send 1 image"), 0);

    // One more than a message takes.
    paste_images(&page, 10);
    paste_image(&page);
    expect(&toast_title(&page, "Couldn't add 1 image")).to_be_visible();
    expect(&page.get_by_text("A message takes up to 10 images that can be read.")).to_be_visible();
    expect(&notes).to_have_count(10);
}
