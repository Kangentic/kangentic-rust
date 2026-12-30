//! Without these a user who hides the Browser pane to see more of the terminal resets the page the agent works in, or a page nobody can
//! reach runs on after its agent has ended.
use serde_json::{Value, json};

use crate::browser_pane::{
    PROJECT, TASK, calls, end_session, flags, guest, held, open, open_registered, request_close,
    request_open, right_panel, send_escape, style, task_window, toggle,
};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "hold on hide > hiding the pane with the pill keeps the guest mounted, hidden, with the terminal full width",
        hidden,
    ),
    (
        "hold on hide > showing the pane again is the same guest",
        shown_again,
    ),
    (
        "hold on hide > opening Changes over the pane holds it, and the two coexist in their own slots",
        changes_over_it,
    ),
    (
        "hold on hide > closing the window with a held pane parks it, like a showing one",
        window_closed,
    ),
    (
        "hold on hide > the hold ends when the session stops: the pane unmounts, the window stays",
        session_stops,
    ),
    (
        "hold on hide > an agent's open_pane for the user shows a held pane again: the same guest, now visible",
        opened_for_the_user,
    ),
    (
        "hold on hide > an agent's open_pane for its own work leaves a held pane held, on the same guest",
        opened_for_own_work,
    ),
    (
        "hold on hide > an agent's open_pane for its own work leaves a showing pane showing",
        opened_while_showing,
    ),
    (
        "hold on hide > an agent's close_pane discards a held pane",
        closed_by_the_agent,
    ),
]);

#[track_caller]
fn open_pane() -> Page {
    let page = open(&[]);
    open_registered(&page);
    page
}

#[track_caller]
fn open_hidden() -> Page {
    let page = open_pane();
    toggle(&page).click();
    held(&page).wait_attached(5_000);
    page
}

#[track_caller]
fn assert_flags(page: &Page, is_open: bool, is_held: bool) {
    let flags = flags(page);
    assert_eq!((flags.open, flags.held), (is_open, is_held));
}

fn hidden() {
    let page = open_hidden();

    expect(&guest(&page)).to_have_count(1);
    assert_eq!(calls(&page, "unregister"), 0);
    assert_flags(&page, false, true);

    // Transparent and not `hidden`, and with a size. Else the guest stops drawing, and a picture of it never comes.
    let held = held(&page);
    poll(|| held.get_attribute("inert")).until(Option::is_some);
    assert_eq!(style(&held, "opacity"), "0");
    assert_eq!(style(&held, "visibility"), "visible");
    let area = held.bounding_box();
    assert!(area.width > 50.0, "{area:?}");
    assert!(area.height > 50.0, "{area:?}");

    // The terminal has the whole row.
    expect(&right_panel(&page)).to_have_count(0);
    expect(&page.get_by_test_id("task-detail-split-divider")).to_have_count(0);
}

fn shown_again() {
    let page = open_hidden();

    toggle(&page).click();
    right_panel(&page).wait_attached(5_000);
    expect(&held(&page)).to_have_count(0);
    assert_flags(&page, true, false);

    assert_eq!(calls(&page, "register"), 1);
    assert_eq!(calls(&page, "unregister"), 0);
    expect(&guest(&page)).to_have_count(1);
}

fn changes_over_it() {
    let page = open_pane();

    // Only one of the two shows, so this hides the pane.
    page.get_by_test_id("changes-toggle").click();
    held(&page).wait_attached(5_000);
    expect(&right_panel(&page)).to_have_count(1);
    assert_flags(&page, false, true);
    assert_eq!(calls(&page, "unregister"), 0);
    expect(&guest(&page)).to_have_count(1);

    toggle(&page).click();
    expect(&held(&page)).to_have_count(0);
    expect(&right_panel(&page)).to_have_count(1);
    assert_flags(&page, true, false);
    assert_eq!(calls(&page, "register"), 1);
    assert_eq!(calls(&page, "unregister"), 0);
}

fn window_closed() {
    let page = open_hidden();

    send_escape(&page);

    let is_parked = || -> Value { task_window(&page)["parked"].clone() };
    poll(is_parked).to_be(true);
    assert_eq!(calls(&page, "unregister"), 0);
    expect(&guest(&page)).to_have_count(1);
}

fn session_stops() {
    let page = open_hidden();

    end_session(&page);

    poll(|| calls(&page, "unregister")).to_be(1);
    poll(|| flags(&page).held).to_be(false);
    expect(&guest(&page)).to_have_count(0);
    expect(&held(&page)).to_have_count(0);
    // Nobody closed the window.
    assert_matches(&task_window(&page), &json!({ "parked": false }));
}

fn opened_for_the_user() {
    let page = open_hidden();

    request_open(&page, [PROJECT, TASK, "for-user"]);

    right_panel(&page).wait_attached(5_000);
    expect(&held(&page)).to_have_count(0);
    assert_flags(&page, true, false);
    assert_eq!(calls(&page, "register"), 1);
    assert_eq!(calls(&page, "unregister"), 0);
    expect(&guest(&page)).to_have_count(1);
    assert_matches(&task_window(&page), &json!({ "parked": false }));
}

/// The core sends nothing for own work in a pane that is there. A late message can still come, and must not show the pane.
fn opened_for_own_work() {
    let page = open_hidden();

    request_open(&page, [PROJECT, TASK, "own-work"]);

    expect(&held(&page)).to_have_count(1);
    expect(&right_panel(&page)).to_have_count(0);
    assert_flags(&page, false, true);
    assert_eq!(calls(&page, "register"), 1);
    assert_eq!(calls(&page, "unregister"), 0);
}

/// An agent never hides what the user looks at.
fn opened_while_showing() {
    let page = open_pane();

    request_open(&page, [PROJECT, TASK, "own-work"]);

    expect(&right_panel(&page)).to_have_count(1);
    expect(&held(&page)).to_have_count(0);
    assert_flags(&page, true, false);
}

fn closed_by_the_agent() {
    let page = open_hidden();

    request_close(&page);

    poll(|| calls(&page, "unregister")).to_be(1);
    expect(&guest(&page)).to_have_count(0);
    assert_flags(&page, false, false);
}
