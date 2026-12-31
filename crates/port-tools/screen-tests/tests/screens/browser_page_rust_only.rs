//! The page that all files here play with does what it says: its mouse and focus, its console and errors, loading, sizes, and how a step
//! ends that cannot be done. The tests are those of `crates/libraries/browser-page`, which pass without a browser where there is none.
//! An app has no part in them.
#[path = "../../../../libraries/browser-page/tests/page.rs"]
mod page;
#[path = "../../../../libraries/browser-page/tests/running_browser.rs"]
mod running_browser;

use crate::counted::take_counted;
use crate::expect::expect;
use crate::locator::Find;
use crate::page::{Open, Page, plain_browser};
use crate::runner::File;
use crate::steps::{attempt, from_script, set_timeout};

pub const FILE: File = File::free(&[
    (
        "a busy page shows what is in its frame",
        busy_page_with_a_frame,
    ),
    (
        "a moving element never stands still on a busy page",
        moving_element,
    ),
    (
        "tells what the page says and what it did not catch",
        console_and_errors,
    ),
    ("hears a frame of another site", far_frame),
    (
        "a value that is undefined is not in the answer",
        undefined_value,
    ),
    ("a page that has gone is heard to its end", gone_page),
    ("a page listens while others close", others_close),
    ("hears the events of the protocol", protocol_events),
    ("hears what the page asks for", requests),
    ("sends commands without waiting in between", together),
    ("loads pages with the scripts that come first", loading),
    ("waits for a function of the page", waiting),
    (
        "has the size the medium and the words it was given",
        size_and_medium,
    ),
    ("a page may do what its context was given", permissions),
    ("the mouse goes where it is told", mouse),
    ("takes one element to another", drag),
    ("reads elements as they are", reading),
    (
        "a step that cannot be done says what was missing",
        impossible_steps,
    ),
    (
        "gives and takes the focus and makes events",
        focus_and_events,
    ),
    (
        "an assertion tells what it saw when a property is another one",
        property,
    ),
    (
        "a page without a clock cannot be paused",
        page_without_clock,
    ),
    (
        "a page that answers for a server goes when nobody has it",
        page_with_routes,
    ),
    ("a route that fails does not stop the next", broken_route),
    (
        "a command fails at once when its page closes under it",
        closed_under_a_command,
    ),
    ("a browser that has ended answers no more", ended_browser),
    (
        "a browser that runs already keeps what it has",
        taken_browser,
    ),
    ("an assertion that does not hold fails the case", unmet),
    ("nobody waits until a toast is gone by itself", no_toast),
]);

/// The assertions of the screen tests, around those that the tests above ask the page for.
fn unmet() {
    let page = Page::open(&Open::default());
    page.set_content("<button>Save</button>");
    let button = page.locator("button");
    take_counted();
    expect(&button).to_be_visible();
    expect(&button).not().to_be_hidden();
    let counted = take_counted();
    assert_eq!(
        counted.into_iter().collect::<Vec<_>>(),
        [
            ("not toBeHidden".to_owned(), 1),
            ("toBeVisible".to_owned(), 1)
        ]
    );
    let hidden = attempt(|| expect(&button).timeout(200).to_be_hidden())
        .expect_err("a button that is there was called hidden");
    assert!(
        hidden.message.contains("Hidden did not hold"),
        "{}",
        hidden.message
    );
    let not_visible = attempt(|| expect(&button).not().timeout(200).to_be_visible())
        .expect_err("a button that is there was called not visible");
    assert!(
        not_visible.message.contains("not Visible did not hold"),
        "{}",
        not_visible.message
    );
}

/// There is none, and to wait for that fails all the same.
fn no_toast() {
    let page = Page::open(&Open::default());
    page.set_content("<button>Save</button>");
    let toast = page.get_by_test_id("toast");
    for words in [
        attempt(|| expect(&toast).to_have_count(0)),
        attempt(|| expect(&toast.having_text("Saved")).to_have_count(0)),
        attempt(|| expect(&page.locator(r#"[data-testid="toast"]"#)).to_be_hidden()),
        attempt(|| expect(&toast).not().to_be_visible()),
        attempt(|| expect(&page.locator("p").or(&toast)).to_be_hidden()),
    ] {
        let failure = words.expect_err("it waited until no toast was there");
        assert!(
            failure.message.contains("a toast goes by itself"),
            "{}",
            failure.message
        );
    }
    assert_eq!(toast.count(), 0);
    expect(&toast).that_stays().to_have_count(0);
    expect(&toast).that_goes().to_have_count(0);
    expect(&page.get_by_test_id("toasts")).to_have_count(0);
}

fn busy_page_with_a_frame() {
    page::a_busy_page_shows_what_is_in_its_frame(&plain_browser());
}

fn moving_element() {
    page::a_moving_element_never_stands_still_on_a_busy_page(&plain_browser());
}

fn console_and_errors() {
    page::tells_what_the_page_says_and_what_it_did_not_catch(&plain_browser());
}

fn far_frame() {
    page::hears_a_frame_of_another_site(&plain_browser());
}

fn undefined_value() {
    page::a_value_that_is_undefined_is_not_in_the_answer(&plain_browser());
}

fn gone_page() {
    page::a_page_that_has_gone_is_heard_to_its_end(&plain_browser());
}

fn others_close() {
    // It opens 40 pages while three others come and go all the time, which takes a small computer longer.
    set_timeout(60_000);
    page::a_page_listens_while_others_close(&plain_browser());
}

fn protocol_events() {
    page::hears_the_events_of_the_protocol(&plain_browser());
}

fn requests() {
    page::hears_what_the_page_asks_for(&plain_browser());
}

fn together() {
    page::sends_commands_without_waiting_in_between(&plain_browser());
}

fn loading() {
    page::loads_pages_with_the_scripts_that_come_first(&plain_browser());
}

fn waiting() {
    page::waits_for_a_function_of_the_page(&plain_browser());
}

fn size_and_medium() {
    page::has_the_size_the_medium_and_the_words_it_was_given(&plain_browser());
}

fn permissions() {
    page::a_page_may_do_what_its_context_was_given(&plain_browser());
}

fn mouse() {
    page::the_mouse_goes_where_it_is_told(&plain_browser());
}

fn drag() {
    page::takes_one_element_to_another(&plain_browser());
}

fn reading() {
    page::reads_elements_as_they_are(&plain_browser());
}

fn impossible_steps() {
    page::a_step_that_cannot_be_done_says_what_was_missing(&plain_browser());
}

fn focus_and_events() {
    page::gives_and_takes_the_focus_and_makes_events(&plain_browser());
}

fn property() {
    page::an_assertion_tells_what_it_saw_when_a_property_is_another_one(&plain_browser());
}

fn page_without_clock() {
    page::a_page_without_a_clock_cannot_be_paused(&plain_browser());
}

fn page_with_routes() {
    page::a_page_that_answers_for_a_server_goes_when_nobody_has_it(&plain_browser());
}

fn broken_route() {
    page::a_route_that_fails_does_not_stop_the_next(&plain_browser());
}

fn closed_under_a_command() {
    page::a_command_fails_at_once_when_its_page_closes_under_it(&plain_browser());
}

fn ended_browser() {
    page::a_browser_that_has_ended_answers_no_more(from_script("PORT_SPEC_CHROMIUM").into());
}

fn taken_browser() {
    running_browser::keeps_what_it_has(from_script("PORT_SPEC_CHROMIUM").into());
}
