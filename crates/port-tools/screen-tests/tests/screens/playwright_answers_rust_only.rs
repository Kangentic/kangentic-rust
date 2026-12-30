//! What plays the other files here gives Playwright's answers: which elements it finds, how they are called, which assertion holds,
//! where a click lands. The questions are those of `crates/libraries/browser-page`, whose own tests need no browser to pass. An app has no
//! part in it, so one run is enough.
#[path = "../../../../libraries/browser-page/tests/answers.rs"]
mod answers;

use crate::page::plain_browser;
use crate::runner::File;
use crate::steps::set_timeout;

/// Each case gets its part of the checks, so that all of them end in time.
const PARTS: usize = 4;

pub const FILE: File = File::free(&[
    ("finds what Playwright finds", finds),
    ("names and describes as Playwright does", names),
    ("names a whole screen as Playwright does", names_a_screen),
    ("checks as Playwright does, part 1", checks_first),
    ("checks as Playwright does, part 2", checks_second),
    ("checks as Playwright does, part 3", checks_third),
    ("checks as Playwright does, part 4", checks_last),
    ("checks in frames as Playwright does", checks_in_frames),
    ("acts in frames as Playwright does", acts_in_frames),
    ("tells the focus as Playwright does", tells_the_focus),
    ("clicks as Playwright does", clicks),
    ("fills and types as Playwright does", fills),
    ("tells the time as Playwright does", tells_the_time),
    (
        "answers in place of a server as Playwright does",
        answers_requests,
    ),
]);

fn finds() {
    answers::finds(&plain_browser());
}

fn names() {
    set_timeout(60_000);
    answers::names_and_describes(&plain_browser());
}

fn names_a_screen() {
    set_timeout(60_000);
    answers::names_a_whole_screen(&plain_browser());
}

fn checks(part: usize) {
    set_timeout(60_000);
    answers::checks(&plain_browser(), part, PARTS);
}

fn checks_first() {
    checks(0);
}

fn checks_second() {
    checks(1);
}

fn checks_third() {
    checks(2);
}

fn checks_last() {
    checks(3);
}

fn checks_in_frames() {
    set_timeout(60_000);
    answers::checks_in_frames(&plain_browser());
}

fn acts_in_frames() {
    set_timeout(60_000);
    answers::acts_in_frames(&plain_browser());
}

fn tells_the_focus() {
    answers::tells_the_focus(&plain_browser());
}

fn clicks() {
    set_timeout(60_000);
    answers::clicks(&plain_browser());
}

fn fills() {
    set_timeout(60_000);
    answers::fills_and_types(&plain_browser());
}

fn tells_the_time() {
    answers::tells_the_time(&plain_browser());
}

fn answers_requests() {
    answers::answers_in_place_of_a_server(&plain_browser());
}
