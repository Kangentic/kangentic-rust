//! Many cases end on "the page had no errors". They have to see an error of the editor library too, which the app catches and writes to
//! the console, and nothing else that stands there: the app also writes down failures it has dealt with.
use serde_json::json;

use crate::expect::poll;
use crate::page::{Open, Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "collectPageErrors console handling > collects the monaco funnel console.error line",
        editor_error,
    ),
    (
        "collectPageErrors console handling > ignores console errors that are not the monaco funnel line",
        other_errors,
    ),
    (
        "collectPageErrors console handling > ignores the monaco tag at a non-error console level",
        other_levels,
    ),
]);

/// An error that has to be heard. It comes last, so all that stands before it was heard too.
const LAST: &str = "[MONACO] sentinel to prove the listener ran";

/// Writes the lines to the console of an empty page, and waits until the errors are these.
#[track_caller]
fn hears_only(lines: &[(&str, &str)], errors: &[&str]) {
    let page = Page::open(&Open::default());
    page.evaluate_with(
        "(lines) => { for (const [level, text] of lines) console[level](text); }",
        json!(lines),
    );
    poll(unexpected_errors).to_be(errors);
}

fn editor_error() {
    let line = "[MONACO] Illegal value for lineNumber, reported as handled";
    hears_only(&[("error", line)], &[line]);
}

fn other_errors() {
    hears_only(
        &[
            (
                "error",
                "[ANALYTICS] Failed to initialize renderer error reporting: boom",
            ),
            ("error", "unrelated [MONACO] mention"),
            ("error", LAST),
        ],
        &[LAST],
    );
}

fn other_levels() {
    hears_only(
        &[
            ("warn", "[MONACO] warn level"),
            ("log", "[MONACO] log level"),
            ("info", "[MONACO] info level"),
            ("error", LAST),
        ],
        &[LAST],
    );
}
