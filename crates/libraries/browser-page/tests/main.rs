//! Holds this crate against Playwright's recorded answers, in a real Chromium without a window.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod answers;
mod browser;
mod page;

use browser::with_browser;

/// How many parts the checks are cut into, so that no case takes long.
const PARTS: usize = 4;

#[test]
fn finds_what_playwright_finds() {
    with_browser(answers::finds);
}

#[test]
fn names_and_describes_as_playwright_does() {
    with_browser(answers::names_and_describes);
}

#[test]
fn names_a_whole_screen_as_playwright_does() {
    with_browser(answers::names_a_whole_screen);
}

#[test]
fn checks_as_playwright_does() {
    with_browser(|browser| (0..PARTS).for_each(|part| answers::checks(browser, part, PARTS)));
}

#[test]
fn tells_the_focus_as_playwright_does() {
    with_browser(answers::tells_the_focus);
}

#[test]
fn clicks_as_playwright_does() {
    with_browser(answers::clicks);
}

#[test]
fn fills_and_types_as_playwright_does() {
    with_browser(answers::fills_and_types);
}

/// The engine can tell its makers that it was started. Here that part is not even compiled.
#[test]
fn has_no_code_that_reports_its_use() {
    assert!(!kangentic_browser_page::sends_telemetry());
}
