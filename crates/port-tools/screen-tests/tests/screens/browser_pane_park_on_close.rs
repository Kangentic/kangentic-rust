//! Without these closing the window of a task ends the page its agent works in, which logs the agent out and loses what it had there, or
//! a closed window with a page in it stays for good.
use serde_json::{Value, json};

use crate::board::open_context_menu_on;
use crate::browser_pane::{
    PROJECT, SESSION, TASK, calls, card, end_session, guest, open, open_registered, request_close,
    request_open, send_escape, style, task_window, visibility_reports,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "park on close > closing the window parks it: the guest survives, hidden, with no unregister",
        closed,
    ),
    (
        "park on close > reopening the task un-parks the same window: same guest, terminal claim back",
        opened_again,
    ),
    (
        "park on close > Edit from the card menu shows the edit form in a window that is already open",
        edit_in_an_open_window,
    ),
    (
        "park on close > Edit from the card menu brings a parked window back on its edit form",
        edit_in_a_parked_window,
    ),
    (
        "park on close > the edit form keeps a live pane mounted: the same guest going in and coming back",
        under_the_edit_form,
    ),
    (
        "park on close > a window closed from its edit form reopens on its view, with the same guest",
        closed_from_the_edit_form,
    ),
    (
        "park on close > a parked pane keeps compositing under the Backlog view",
        backlog_over_a_parked_window,
    ),
    (
        "park on close > a pane in a window left open keeps compositing under the Backlog view",
        backlog_over_an_open_window,
    ),
    (
        "park on close > a parked window is dropped for real once its session stops running",
        session_stops,
    ),
    (
        "park on close > a parked window is dropped for real once its pane is put away",
        pane_put_away,
    ),
    (
        "park on close > an agent's open_pane leaves a window the user closed parked",
        opened_by_the_agent,
    ),
    (
        "park on close > a window closed with the pane already discarded is removed, not parked",
        closed_without_a_pane,
    ),
]);

#[track_caller]
fn open_pane() -> Page {
    let page = open(&[]);
    open_registered(&page);
    page
}

#[track_caller]
fn is_parked(page: &Page) -> Value {
    task_window(page)["parked"].clone()
}

/// Closes the window, waits until it is parked, and gives its id.
#[track_caller]
fn close_window(page: &Page) -> String {
    send_escape(page);
    poll(|| is_parked(page)).to_be(true);
    match task_window(page)["id"].as_str() {
        Some(id) => id.to_owned(),
        None => panic!("the window is gone, and not parked"),
    }
}

fn frame(page: &Page, window: &str) -> Locator {
    page.get_by_test_id(&format!("window-frame-{window}"))
}

/// The task that the page shows.
#[track_caller]
fn detail_task(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.session.getState().detailTaskId")
}

/// Whether a task window has the terminal, so that the panel at the bottom may not show it.
#[track_caller]
fn has_terminal(page: &Page) -> Value {
    page.evaluate_with(
        "(session) => window.__zustandStores.session.getState().dialogSessionIds.includes(session)",
        SESSION,
    )
}

fn edit_form(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-edit-scroll")
}

/// The terminal and the pane of the window.
fn body(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-body-slot")
}

/// Chooses Edit in the menu of the card. The window can lie over the card.
#[track_caller]
fn edit_from_card(page: &Page) {
    open_context_menu_on(&card(page));
    page.get_by_test_id("context-edit-task").click();
}

#[track_caller]
fn cancel_edit(page: &Page) {
    page.get_by_test_id("task-detail-dialog")
        .get_by_role(&Role::exactly("button", "Cancel"))
        .click();
}

#[track_caller]
fn show_backlog(page: &Page) {
    page.evaluate("() => { window.__zustandStores.board.getState().setActiveView('backlog'); }");
    expect(&page.get_by_test_id("window-overlay")).to_have_attribute("inert", "");
}

/// A guest that computes to `hidden` stops drawing, and an agent waits in vain for a picture of it.
#[track_caller]
fn expect_guest_draws(page: &Page) {
    let guest = guest(page);
    expect(&guest).to_have_count(1);
    assert_eq!(style(&guest, "visibility"), "visible");
}

#[track_caller]
fn assert_same_guest(page: &Page) {
    assert_eq!(calls(page, "register"), 1);
    assert_eq!(calls(page, "unregister"), 0);
}

fn closed() {
    let page = open_pane();
    let window = close_window(&page);

    expect(&guest(&page)).to_have_count(1);
    assert_eq!(calls(&page, "unregister"), 0);

    let frame = frame(&page, &window);
    poll(|| frame.get_attribute("inert")).until(Option::is_some);
    assert_eq!(style(&frame, "opacity"), "0");
    assert_eq!(style(&frame, "visibility"), "visible");

    // For the rest of the app the window is closed.
    poll(|| detail_task(&page)).to_be(Value::Null);
    poll(|| has_terminal(&page)).to_be(false);
}

fn opened_again() {
    let page = open_pane();
    let window = close_window(&page);

    card(&page).click();

    poll(|| is_parked(&page)).to_be(false);
    assert_eq!(task_window(&page)["id"], window.as_str());
    let frame = frame(&page, &window);
    poll(|| frame.get_attribute("inert")).to_be(None::<String>);
    assert_eq!(style(&frame, "opacity"), "1");
    poll(|| detail_task(&page)).to_be(TASK);
    poll(|| has_terminal(&page)).to_be(true);

    assert_same_guest(&page);
    expect(&guest(&page)).to_have_count(1);
}

fn edit_in_an_open_window() {
    let page = open_pane();
    let form = edit_form(&page);
    expect(&form).to_have_count(0);

    edit_from_card(&page);
    expect(&form).to_be_visible();

    // The second one asks for what was asked before, and has to work all the same.
    cancel_edit(&page);
    expect(&form).to_have_count(0);
    edit_from_card(&page);
    expect(&form).to_be_visible();
}

fn edit_in_a_parked_window() {
    let page = open_pane();
    close_window(&page);

    edit_from_card(&page);

    poll(|| is_parked(&page)).to_be(false);
    expect(&edit_form(&page)).to_be_visible();
}

fn under_the_edit_form() {
    let page = open_pane();
    let form = edit_form(&page);
    let body = body(&page);
    let terminal = body.get_by_test_id("terminal-tab-container");
    let last_report = || visibility_reports(&page).pop();

    expect(&terminal).to_have_count(1);
    poll(last_report).to_be(Some("showing".to_owned()));

    edit_from_card(&page);
    expect(&form).to_be_visible();
    expect(&guest(&page)).to_have_count(1);
    poll(last_report).to_be(Some("hidden".to_owned()));
    expect(&terminal).to_have_count(0);
    assert_eq!(calls(&page, "unregister"), 0);
    expect(&body).to_have_attribute("inert", "");
    assert_eq!(style(&body, "opacity"), "0");
    expect_guest_draws(&page);
    let area = guest(&page).bounding_box();
    assert!(area.width > 0.0, "{area:?}");
    assert!(area.height > 0.0, "{area:?}");

    cancel_edit(&page);
    expect(&form).to_have_count(0);
    expect(&body).not().to_have_attribute("inert", "");
    poll(last_report).to_be(Some("showing".to_owned()));
    expect(&terminal).to_have_count(1);
    assert_same_guest(&page);
}

fn closed_from_the_edit_form() {
    let page = open_pane();
    edit_from_card(&page);
    let form = edit_form(&page);
    expect(&form).to_be_visible();

    page.get_by_test_id("task-detail-close").click();
    poll(|| is_parked(&page)).to_be(true);

    card(&page).click();
    poll(|| is_parked(&page)).to_be(false);
    expect(&form).to_have_count(0);
    expect(&body(&page)).not().to_have_attribute("inert", "");
    assert_same_guest(&page);
}

fn backlog_over_a_parked_window() {
    let page = open_pane();
    close_window(&page);
    show_backlog(&page);
    expect_guest_draws(&page);
}

fn backlog_over_an_open_window() {
    let page = open_pane();
    show_backlog(&page);
    expect_guest_draws(&page);
}

fn session_stops() {
    let page = open_pane();
    close_window(&page);

    end_session(&page);

    poll(|| calls(&page, "unregister")).to_be(1);
    poll(|| task_window(&page)).to_be(Value::Null);
    expect(&guest(&page)).to_have_count(0);
}

/// An agent that closes its pane ends here too.
fn pane_put_away() {
    let page = open_pane();
    close_window(&page);

    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setBrowserOpen(task, false); }",
        TASK,
    );

    poll(|| calls(&page, "unregister")).to_be(1);
    poll(|| task_window(&page)).to_be(Value::Null);
}

/// The user closed the window on purpose, so it stays closed, however often the agent opens its pane.
fn opened_by_the_agent() {
    let page = open_pane();
    let window = close_window(&page);

    for _ in 0..2 {
        request_open(&page, [PROJECT, TASK]);
    }

    assert_eq!(task_window(&page), json!({ "id": window, "parked": true }));
    assert_same_guest(&page);
}

fn closed_without_a_pane() {
    let page = open_pane();
    // The button of the pane would only hide it, and the window of a hidden pane is parked too.
    request_close(&page);
    guest(&page).wait_detached(5_000);

    send_escape(&page);

    poll(|| task_window(&page)).to_be(Value::Null);
}
