//! The terminal does not tell a program its version or its color scheme. Only a terminal that is on the screen could answer, so an agent
//! would behave in one way or another by what the user happened to look at.
use crate::app::written_to_session;
use crate::runner::File;
use crate::terminal::{Setup, launch_with_transient, open_transient, usual_window};
use crate::terminal_replies::{draw_and_wait, wait_for_first_reply};

pub const FILE: File = File::free(&[(
    "the terminal answers device attributes but not XTVERSION or the color-scheme query",
    answers_only_what_it_is,
)]);

const SESSION: &str = "sess-query-replies-1";
fn answers_only_what_it_is() {
    let setup = Setup::new("proj-query-replies", "Query Replies Project", SESSION);
    let page = launch_with_transient(&usual_window(), &setup);
    open_transient(&page, SESSION);
    wait_for_first_reply(&page, SESSION);

    // The version is asked for in both of its forms, then the color scheme. The answer to the last question shows that the others were read.
    draw_and_wait(&page, SESSION, "\u{1b}[>q\u{1b}[>0q\u{1b}[?996n");

    let written = written_to_session(&page, SESSION);
    assert!(!written.contains(">|xterm.js("), "{written:?}");
    assert!(!written.contains("\u{1b}[?997;"), "{written:?}");
}
