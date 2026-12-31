//! Holds this crate against Playwright's recorded answers, in a real Chromium without a window.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod answers;
mod browser;
mod page;
mod running_browser;

use browser::{chromium, with_browser};
use kangentic_browser_page::Text;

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
fn checks_in_frames_as_playwright_does() {
    with_browser(answers::checks_in_frames);
}

#[test]
fn acts_in_frames_as_playwright_does() {
    with_browser(answers::acts_in_frames);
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

#[test]
fn a_busy_page_shows_what_is_in_its_frame() {
    with_browser(page::a_busy_page_shows_what_is_in_its_frame);
}

#[test]
fn tells_the_time_as_playwright_does() {
    with_browser(answers::tells_the_time);
}

#[test]
fn answers_in_place_of_a_server_as_playwright_does() {
    with_browser(answers::answers_in_place_of_a_server);
}

#[test]
fn a_page_without_a_clock_cannot_be_paused() {
    with_browser(page::a_page_without_a_clock_cannot_be_paused);
}

#[test]
fn a_page_that_answers_for_a_server_goes_when_nobody_has_it() {
    with_browser(page::a_page_that_answers_for_a_server_goes_when_nobody_has_it);
}

#[test]
fn a_route_that_fails_does_not_stop_the_next() {
    with_browser(page::a_route_that_fails_does_not_stop_the_next);
}

#[test]
fn a_command_fails_at_once_when_its_page_closes_under_it() {
    with_browser(page::a_command_fails_at_once_when_its_page_closes_under_it);
}

#[test]
fn a_moving_element_never_stands_still_on_a_busy_page() {
    with_browser(page::a_moving_element_never_stands_still_on_a_busy_page);
}

#[test]
fn a_value_that_is_undefined_is_not_in_the_answer() {
    with_browser(page::a_value_that_is_undefined_is_not_in_the_answer);
}

#[test]
fn tells_what_the_page_says_and_what_it_did_not_catch() {
    with_browser(page::tells_what_the_page_says_and_what_it_did_not_catch);
}

#[test]
fn hears_a_frame_of_another_site() {
    with_browser(page::hears_a_frame_of_another_site);
}

#[test]
fn a_page_that_has_gone_is_heard_to_its_end() {
    with_browser(page::a_page_that_has_gone_is_heard_to_its_end);
}

#[test]
fn a_page_listens_while_others_close() {
    with_browser(page::a_page_listens_while_others_close);
}

#[test]
fn hears_the_events_of_the_protocol() {
    with_browser(page::hears_the_events_of_the_protocol);
}

#[test]
fn hears_what_the_page_asks_for() {
    with_browser(page::hears_what_the_page_asks_for);
}

#[test]
fn sends_commands_without_waiting_in_between() {
    with_browser(page::sends_commands_without_waiting_in_between);
}

#[test]
fn loads_pages_with_the_scripts_that_come_first() {
    with_browser(page::loads_pages_with_the_scripts_that_come_first);
}

#[test]
fn waits_for_a_function_of_the_page() {
    with_browser(page::waits_for_a_function_of_the_page);
}

#[test]
fn has_the_size_the_medium_and_the_words_it_was_given() {
    with_browser(page::has_the_size_the_medium_and_the_words_it_was_given);
}

#[test]
fn a_page_may_do_what_its_context_was_given() {
    with_browser(page::a_page_may_do_what_its_context_was_given);
}

#[test]
fn the_mouse_goes_where_it_is_told() {
    with_browser(page::the_mouse_goes_where_it_is_told);
}

#[test]
fn takes_one_element_to_another() {
    with_browser(page::takes_one_element_to_another);
}

#[test]
fn reads_elements_as_they_are() {
    with_browser(page::reads_elements_as_they_are);
}

#[test]
fn a_step_that_cannot_be_done_says_what_was_missing() {
    with_browser(page::a_step_that_cannot_be_done_says_what_was_missing);
}

#[test]
fn gives_and_takes_the_focus_and_makes_events() {
    with_browser(page::gives_and_takes_the_focus_and_makes_events);
}

#[test]
fn an_assertion_tells_what_it_saw_when_a_property_is_another_one() {
    with_browser(page::an_assertion_tells_what_it_saw_when_a_property_is_another_one);
}

#[test]
fn a_browser_that_has_ended_answers_no_more() {
    if let Some(program) = chromium() {
        page::a_browser_that_has_ended_answers_no_more(program);
    }
}

// runs-here: it ends only the Chromium that it started itself, by its handle.
#[test]
fn a_browser_that_runs_already_keeps_what_it_has() {
    if let Some(program) = chromium() {
        running_browser::keeps_what_it_has(program);
    }
}

#[test]
fn a_text_can_come_from_any_kind_of_words() {
    let words = "a word".to_owned();
    assert_eq!(Text::from(&words), Text::from("a word"));
    assert_eq!(Text::from(words), Text::from("a word"));
}

/// The engine can tell its makers that it was started. Here that part is not even compiled.
#[test]
fn has_no_code_that_reports_its_use() {
    assert!(!kangentic_browser_page::sends_telemetry());
}
