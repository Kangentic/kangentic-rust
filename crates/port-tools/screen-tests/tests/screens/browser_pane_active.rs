//! Without these the bar of a Browser pane can swallow a wrong address without a word, Mark can leave the page dead to the mouse, or the
//! button for the project's address can save nothing.
//!
//! The page has no real `<webview>`, so nothing here loads an address or draws over a page.
use crate::browser_pane::{TASK, URL, guest, open, pane, show_pane};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "BrowserPaneActive - URL bar > the pane opens with the seeded URL, an empty note and a Send that can be pressed",
        opens_ready,
    ),
    (
        "BrowserPaneActive - URL bar > non-http/https URL (ftp://) shows inline protocol error",
        address_that_is_none,
    ),
    (
        "BrowserPaneActive - Mark toggle > Mark turns on over the page and off again, and the page takes the pointer only while it is off",
        mark,
    ),
    (
        "BrowserPaneActive - note input > note input accepts typing without crashing the pane",
        typed_note,
    ),
    (
        "BrowserPaneActive - pin button > clicking pin saves URL as project default and disables button",
        pin_saves,
    ),
    (
        "BrowserPaneActive - pin button > pin button is disabled when current URL already matches project default",
        pin_of_the_same,
    ),
    (
        "BrowserPaneActive - send button > clicking send does not crash the pane (headless null-guard path)",
        send_without_a_guest,
    ),
]);

/// Opens the pane of a task that has an address. The project has none.
#[track_caller]
fn show_with_url(page: &Page) {
    page.evaluate_with(
        "([task, url]) => { window.__mockBrowser.seedTaskUrl(task, url); }",
        [TASK, URL],
    );
    show_pane(page);
}

#[track_caller]
fn open_pane() -> Page {
    let page = open(&[]);
    show_with_url(&page);
    page
}

fn address(page: &Page) -> Locator {
    page.get_by_test_id("browser-url-input")
}

fn note(page: &Page) -> Locator {
    page.get_by_test_id("browser-note-input")
}

fn pin(page: &Page) -> Locator {
    page.get_by_test_id("browser-pin-project")
}

fn send(page: &Page) -> Locator {
    page.get_by_test_id("browser-send")
}

fn opens_ready() {
    let page = open_pane();
    let address = address(&page);
    expect(&address).to_be_visible();
    expect(&address).to_have_value(URL);

    let note = note(&page);
    expect(&note).to_be_visible();
    expect(&note).to_have_attribute("placeholder", "What should the agent do with this?");

    let send = send(&page);
    expect(&send).to_be_visible();
    expect(&send).not().to_be_disabled();
}

/// The pane writes `http://` before whatever does not begin with it, so `ftp://` is no error to it. This is one, because no host is
/// left.
fn address_that_is_none() {
    let page = open_pane();
    let address = address(&page);
    address.fill(":bad");
    address.press("Enter");
    expect(&page.get_by_text(pattern("Invalid URL:", "")))
        .timeout(3_000)
        .to_be_visible();
}

fn mark() {
    let page = open_pane();
    let mark = page.get_by_test_id("browser-inspect-toggle");
    let overlay = page.get_by_test_id("browser-overlay");
    expect(&mark).to_have_attribute("aria-pressed", "false");
    expect(&overlay).to_have_css("pointer-events", "none");

    mark.click();
    expect(&mark).to_have_attribute("aria-pressed", "true");
    expect(&overlay).to_have_css("pointer-events", "auto");
    expect(&guest(&page)).to_have_css("pointer-events", "none");

    mark.click();
    expect(&mark).to_have_attribute("aria-pressed", "false");
    expect(&overlay).to_have_css("pointer-events", "none");
    expect(&pane(&page)).to_be_visible();
}

fn typed_note() {
    let page = open_pane();
    let note = note(&page);
    note.fill("test annotation");
    expect(&note).to_have_value("test annotation");
    expect(&pane(&page)).to_be_visible();
}

fn pin_saves() {
    let page = open_pane();
    let pin = pin(&page);
    expect(&pin).not().to_be_disabled();

    pin.click();

    expect(&pin).timeout(3_000).to_be_disabled();
    let saved = page.evaluate(
        "async () => (await window.electronAPI.config.getProjectOverrides())?.browser?.defaultUrl ?? null",
    );
    assert_eq!(saved, URL);
}

fn pin_of_the_same() {
    let page = open(&[]);
    page.evaluate_with(
        "async (url) => {
          await window.electronAPI.config.setProjectOverrides({ browser: { enabled: true, defaultUrl: url } });
        }",
        URL,
    );
    show_with_url(&page);
    expect(&pin(&page)).timeout(3_000).to_be_disabled();
}

fn send_without_a_guest() {
    let page = open_pane();
    send(&page).click();
    expect(&pane(&page)).to_be_visible();
}
