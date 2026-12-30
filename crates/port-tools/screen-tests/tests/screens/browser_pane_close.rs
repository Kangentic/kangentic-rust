//! Without these Close browser can leave a page running that nobody sees, the core can take the user's close for an accident and start
//! the page again, or the marks on the card and the button can lie about whether a page runs.
use serde_json::json;

use crate::browser_pane::{
    Flags, GUEST, calls, flags, guest, held, open, open_registered, right_panel, send_escape,
    task_window, toggle, visibility_reports,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "Close browser > the pane control closes deliberately: main is told first, then the guest unmounts with no hold",
        closed_by_its_button,
    ),
    (
        "Close browser > hiding with the pill keeps the badge and reports hidden; the kebab closes a pane the user cannot see",
        closed_while_hidden,
    ),
    (
        "Close browser > showing a hidden pane again reports showing, on the same guest",
        shown_again,
    ),
    (
        "Close browser > closing the window reports parked, and the card still shows the guest is alive",
        window_closed,
    ),
    (
        "Close browser > the card carries a solid green globe; the pill badge is a still clock until an agent drives",
        marks,
    ),
]);

const NOTHING_KEPT: Flags = Flags {
    open: false,
    held: false,
    guest: None,
};

/// The pane with a guest that the core and the page know.
#[track_caller]
fn open_pane() -> Page {
    let page = open(&[]);
    open_registered(&page);
    poll(|| flags(&page).guest).to_be(Some(GUEST));
    page
}

/// The mark on the card of a task whose page runs.
fn globe(page: &Page) -> Locator {
    page.get_by_test_id("task-card-browser-alive")
}

/// The mark on the button of a task whose page runs.
fn badge(page: &Page) -> Locator {
    page.get_by_test_id("browser-toggle-alive")
}

fn closed_by_its_button() {
    let page = open_pane();
    expect(&globe(&page)).to_have_count(1);
    expect(&badge(&page)).to_have_count(1);

    page.get_by_test_id("browser-close").click();

    poll(|| calls(&page, "user-close")).to_be(1);
    guest(&page).wait_detached(5_000);
    assert_eq!(flags(&page), NOTHING_KEPT);
    expect(&held(&page)).to_have_count(0);
    // The core has to hear that the user closed it before it hears that the guest is gone.
    let [closed, gone]: [i64; 2] = page.read(
        "(guest) => {
          const calls = window.__mockBrowser.getPaneCalls();
          return ['user-close', 'unregister'].map(
            (kind) => calls.findIndex((call) => call.type === kind && call.webContentsId === guest),
          );
        }",
        GUEST,
    );
    assert!(closed >= 0, "the core never heard of the close");
    assert!(gone > closed, "gone at {gone}, closed at {closed}");
    expect(&globe(&page)).to_have_count(0);
    assert_matches(&task_window(&page), &json!({ "parked": false }));
}

fn closed_while_hidden() {
    let page = open_pane();

    let toggle = toggle(&page);
    expect(&toggle).to_have_accessible_description(pattern("^Hide browser.*Page kept$", ""));

    toggle.click();
    held(&page).wait_attached(5_000);
    expect(&toggle).to_have_accessible_description(pattern("^Show browser.*Page kept$", ""));
    // No agent works in it.
    let badge = badge(&page);
    expect(&badge).to_have_attribute("data-badge", "idle");
    poll(|| visibility_reports(&page)).to_be(["showing", "hidden"]);

    // The pane's own button is out of reach now, and the menu of the window has one.
    page.locator(r#"[data-testid="task-detail-dialog"] button[aria-label="Actions"]"#)
        .first()
        .click();
    page.get_by_test_id("kebab-close-browser").click();

    poll(|| calls(&page, "user-close")).to_be(1);
    guest(&page).wait_detached(5_000);
    assert_eq!(flags(&page), NOTHING_KEPT);
    expect(&badge).to_have_count(0);
    expect(&globe(&page)).to_have_count(0);
}

fn shown_again() {
    let page = open_pane();
    toggle(&page).click();
    held(&page).wait_attached(5_000);
    toggle(&page).click();
    right_panel(&page).wait_attached(5_000);

    poll(|| visibility_reports(&page)).to_be(["showing", "hidden", "showing"]);
    assert_eq!(calls(&page, "register"), 1);
    assert_eq!(calls(&page, "unregister"), 0);
    expect(&badge(&page)).to_have_count(1);
}

fn window_closed() {
    let page = open_pane();
    send_escape(&page);
    poll(|| task_window(&page)["parked"].clone()).to_be(true);

    poll(|| visibility_reports(&page)).to_be(["showing", "parked"]);
    // The button went with the window, so only the card tells of the page.
    expect(&globe(&page)).to_have_count(1);
    assert_eq!(calls(&page, "user-close"), 0);
}

fn marks() {
    let page = open_pane();
    // The globe is there only while a page runs, so it needs no badge. The button is always there, so it has one.
    let globe = globe(&page);
    let badge = badge(&page);
    expect(&globe).to_have_count(1);
    expect(&globe).to_have_class(pattern("text-active", ""));
    expect(&page.get_by_test_id("task-card-browser-running-dot")).to_have_count(0);
    expect(&badge).to_have_class(pattern("bg-active", ""));
    // A page that nobody works on stands still.
    expect(&globe)
        .not()
        .to_have_class(pattern("animate-pulse", ""));
    expect(&badge).to_have_attribute("data-badge", "idle");
    expect(&badge)
        .not()
        .to_have_class(pattern("animate-pulse", ""));

    // Two calls with a gap, as an agent makes them. The page keeps each badge it draws, because one that came and went is not
    // there any more afterwards.
    page.evaluate_with(
        r#"async (guest) => {
          const badge = document.querySelector('[data-testid="browser-toggle-alive"]');
          if (!badge) throw new Error('the button has no badge');
          const drawn = [];
          window.__badgesDrawn = drawn;
          new MutationObserver(() => drawn.push(badge.getAttribute('data-badge') ?? ''))
            .observe(badge, { attributes: true, attributeFilter: ['data-badge'] });
          const pause = () => new Promise((resolve) => setTimeout(resolve, 600));
          window.__mockBrowser.emitAgentInput(guest, true);
          await pause();
          window.__mockBrowser.emitAgentInput(guest, false);
          await pause();
          window.__mockBrowser.emitAgentInput(guest, true);
        }"#,
        GUEST,
    );
    expect(&badge).to_have_attribute("data-badge", "running");
    expect(&badge).to_have_class(pattern("animate-pulse", ""));
    // The globe says that a page runs, and an agent in it changes nothing about that.
    expect(&globe).to_have_class(pattern("text-active", ""));
    expect(&globe)
        .not()
        .to_have_class(pattern("animate-pulse", ""));

    page.evaluate_with(
        "(guest) => { window.__mockBrowser.emitAgentInput(guest, false); }",
        GUEST,
    );
    // The app takes the agent's work for over 5 s after its last call.
    expect(&badge)
        .timeout(10_000)
        .to_have_attribute("data-badge", "idle");
    expect(&badge)
        .not()
        .to_have_class(pattern("animate-pulse", ""));
    expect(&globe).to_have_count(1);
    let drawn: Vec<String> = page.read("() => window.__badgesDrawn", ());
    assert_eq!(drawn, ["running", "idle"]);
}
