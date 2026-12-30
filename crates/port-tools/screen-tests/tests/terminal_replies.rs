//! What a terminal answers to a program that asks what it is. The answer to that is also how a test knows that a text was read.
use crate::app::written_to_session;
use crate::expect::poll;
use crate::page::Page;
use crate::terminal::fire_session_data;

/// Asks a terminal what it is. It always answers.
const ATTRIBUTES_QUERY: &str = "\u{1b}[c";
/// Asks for more of the same. The answer to this one looks different, so a late one to the first question is not taken for it.
const SECOND_QUERY: &str = "\u{1b}[>c";
const SECOND_REPLY: &str = "\u{1b}[>0;";

/// How often a text has the answer to the first question, such as `ESC[?1;2c`.
fn count_replies(written: &str) -> usize {
    let is_reply = |rest: &&str| {
        let after = rest.trim_start_matches(|one: char| one.is_ascii_digit() || one == ';');
        after.len() < rest.len() && after.starts_with('c')
    };
    written.split("\u{1b}[?").skip(1).filter(is_reply).count()
}

/// How often the terminal of a session has answered.
#[track_caller]
fn replies(page: &Page, session: &str) -> usize {
    count_replies(&written_to_session(page, session))
}

/// Asks the terminal until it answers. What comes while it still loads is dropped.
#[track_caller]
pub fn wait_for_first_reply(page: &Page, session: &str) {
    poll(|| {
        fire_session_data(page, session, ATTRIBUTES_QUERY);
        replies(page, session)
    })
    .timeout(10_000)
    .pauses(&[250])
    .until(|count| *count > 0);
}

/// Sends a text to the terminal and waits until it is read. The question comes after it, so the answer says that.
#[track_caller]
pub fn draw_and_wait(page: &Page, session: &str, text: &str) {
    let answers = || {
        written_to_session(page, session)
            .matches(SECOND_REPLY)
            .count()
    };
    let before = answers();
    fire_session_data(page, session, &format!("{text}{SECOND_QUERY}"));
    poll(answers).until(|count| *count > before);
}
