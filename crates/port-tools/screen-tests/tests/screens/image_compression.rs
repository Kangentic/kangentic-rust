//! A large picture that is pasted into a new task is made smaller before it is kept, so that it does not fill an agent's memory. A small
//! one stays as it is. Only a real browser draws and compresses pictures.
use serde::Deserialize;
use serde_json::json;

use crate::app::{create_project, launch_page};
use crate::expect::expect;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Clipboard image compression > large noise PNG paste compresses to WebP under budget",
        compresses_a_large_one,
    ),
    (
        "Clipboard image compression > an oversized paste is capped on the long edge",
        caps_the_long_edge,
    ),
    (
        "Clipboard image compression > small PNG paste is left untouched",
        keeps_a_small_one,
    ),
]);

/// The mock counts the letters of base64. This is a file of 1.5 MB.
const MOST: u64 = 2 * 1024 * 1024;

/// Makes a PNG of colored noise, which compresses worse than any screenshot.
const NOISE: &str = "async (width, height, colors) => {
  const canvas = new OffscreenCanvas(width, height);
  const context = canvas.getContext('2d');
  const picture = context.createImageData(width, height);
  for (let index = 0; index < picture.data.length; index += 1) {
    picture.data[index] = index % 4 === 3 ? 255 : Math.floor(Math.random() * colors);
  }
  context.putImageData(picture, 0, 0);
  return new File([await canvas.convertToBlob({ type: 'image/png' })], 'noise.png', { type: 'image/png' });
}";

/// A PNG of one pixel.
const PIXEL: &str = "async () => {
  const base64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
  const bytes = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0));
  return new File([bytes], 'tiny.png', { type: 'image/png' });
}";

#[derive(Debug, Deserialize)]
struct Attachment {
    filename: String,
    media_type: String,
    size_bytes: u64,
}

#[track_caller]
fn with_a_project() -> Page {
    let page = launch_page();
    create_project(&page, "Pictures");
    page
}

/// Makes a task with this picture pasted into its description, and reads what is kept of it.
#[track_caller]
fn create_with(picture: &str) -> Vec<Attachment> {
    let page = with_a_project();
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .get_by_text("Add task")
        .click();
    let title = page.locator(r#"input[placeholder="Task title"]"#);
    title.fill("With a picture");
    page.evaluate(&format!(
        "async () => {{
          const clipboardData = new DataTransfer();
          clipboardData.items.add(await ({picture}));
          const paste = new ClipboardEvent('paste', {{ bubbles: true, cancelable: true, clipboardData }});
          document.querySelector('textarea').dispatchEvent(paste);
        }}"
    ));
    expect(&page.get_by_test_id("attachment-chip")).to_have_count(1);
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    expect(&title).not().to_be_visible();
    page.read(
        "async () => {
          const tasks = await window.electronAPI.tasks.list();
          const task = tasks.find((one) => one.title === 'With a picture');
          return task ? window.electronAPI.attachments.list(task.id) : [];
        }",
        (),
    )
}

fn compresses_a_large_one() {
    let kept = create_with(&format!("({NOISE})(3000, 2000, 256)"));
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].media_type, "image/webp");
    assert_eq!(kept[0].filename, "pasted-image-1.webp");
    assert!(kept[0].size_bytes > 1_000, "{kept:?}");
    assert!(kept[0].size_bytes < MOST, "{kept:?}");
}

fn caps_the_long_edge() {
    let page = with_a_project();
    let size = page.evaluate(&format!(
        "async () => {{
          const file = await ({NOISE})(2400, 1200, 200);
          const {{ compressImage }} = window.__kangenticTestModules.imageCompress;
          const picture = await createImageBitmap(await compressImage(file, {{ longEdge: 2000, quality: 0.85 }}));
          return {{ width: picture.width, height: picture.height }};
        }}"
    ));
    assert_eq!(size, json!({ "width": 2000, "height": 1000 }));
}

fn keeps_a_small_one() {
    let kept = create_with(&format!("({PIXEL})()"));
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].media_type, "image/png");
    assert_eq!(kept[0].filename, "pasted-image-1.png");
}
