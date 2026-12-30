//! An agent asks the core for a Browser pane, and the page opens or closes it. Without these the agent waits for a pane that never
//! comes, or a pane slides in over what the user is looking at.
use crate::app::settle_frames;
use crate::browser_pane::{
    GUEST, PROJECT, TASK, URL, attach_guest, calls, card, flags, held, open, pane, request_close,
    request_open, reset_with_url, right_panel, style, toggle,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "browser pane request bridge > an open push with no window open mounts the pane in a parked window",
        no_window,
    ),
    (
        "browser pane request bridge > an own-work push with the task window open mounts the pane held, behind the terminal",
        own_work_in_a_window,
    ),
    (
        "browser pane request bridge > an own-work push with no window open mounts the pane held in a parked window",
        own_work_without_a_window,
    ),
    (
        "browser pane request bridge > an open push that beats the task to the board mounts the pane once the task lands",
        push_before_the_task,
    ),
    (
        "browser pane request bridge > an open push makes a pane sitting on the empty state pick up the seeded URL",
        leaves_the_empty_state,
    ),
    (
        "browser pane request bridge > a second open push on an already-active pane refetches without remounting the live guest",
        second_push,
    ),
    (
        "browser pane request bridge > a close push hides the pane but leaves the task-detail window open",
        close_push,
    ),
]);

const FOR_USER: &str = "for-user";
/// The agent works in the page itself, and the user needs not see it.
const OWN_WORK: &str = "own-work";

/// The board with a task whose address the core has saved, as it does before it asks for the pane.
#[track_caller]
fn open_with_url() -> Page {
    let page = open(&[]);
    reset_with_url(&page);
    page
}

#[track_caller]
fn push(page: &Page, purpose: &str) {
    request_open(page, [PROJECT, TASK, purpose]);
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn empty_state(page: &Page) -> Locator {
    page.get_by_test_id("browser-empty-state")
}

fn loading(page: &Page) -> Locator {
    page.get_by_test_id("browser-pane-loading")
}

/// The window that the pane is in.
fn frame(page: &Page) -> Locator {
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having(&pane(page))
}

/// Nobody can see the window or reach it with a key.
#[track_caller]
fn assert_parked(page: &Page) {
    let frame = frame(page);
    assert!(
        frame.get_attribute("inert").is_some(),
        "the window takes keys"
    );
    assert_eq!(style(&frame, "opacity"), "0");
}

#[track_caller]
fn assert_held(page: &Page) {
    let flags = flags(page);
    assert_eq!((flags.open, flags.held), (false, true), "{flags:?}");
}

fn no_window() {
    let page = open_with_url();
    expect(&dialog(&page)).to_have_count(0);

    push(&page, FOR_USER);
    pane(&page).wait_attached(10_000);
    assert_parked(&page);
    // Transparent and not `hidden`, so that the page goes on drawing.
    assert_eq!(style(&frame(&page), "visibility"), "visible");
}

fn own_work_in_a_window() {
    let page = open_with_url();
    card(&page).click();
    dialog(&page).wait_visible(10_000);

    push(&page, OWN_WORK);
    held(&page).wait_attached(10_000);
    expect(&right_panel(&page)).to_have_count(0);
    expect(&held(&page).get_by_test_id("browser-pane")).to_have_count(1);
    assert_held(&page);
}

fn own_work_without_a_window() {
    let page = open_with_url();
    expect(&dialog(&page)).to_have_count(0);

    push(&page, OWN_WORK);
    pane(&page).wait_attached(10_000);
    assert_parked(&page);
    assert_held(&page);
}

/// The core asks once. A task that comes to the board a moment later would leave the agent waiting until its time is over.
fn push_before_the_task() {
    let page = open_with_url();
    page.evaluate(
        "() => {
          const { board } = window.__zustandStores;
          window.__heldTasks = board.getState().tasks;
          board.setState({ tasks: [] });
        }",
    );
    push(&page, FOR_USER);
    expect(&pane(&page)).to_have_count(0);

    page.evaluate(
        "() => { window.__zustandStores.board.setState({ tasks: window.__heldTasks }); }",
    );
    pane(&page).wait_attached(10_000);
    assert_parked(&page);
}

/// The pane reads its address when its task changes, and here it does not. So the push has to make it read again.
fn leaves_the_empty_state() {
    let page = open(&[]);
    page.evaluate("() => { window.__mockBrowser.reset(); }");
    card(&page).click();
    dialog(&page).wait_visible(10_000);
    toggle(&page).click();
    empty_state(&page).wait_visible(10_000);

    seed_url(&page);
    push(&page, FOR_USER);
    pane(&page).wait_visible(10_000);
    expect(&empty_state(&page)).to_have_count(0);
}

#[track_caller]
fn seed_url(page: &Page) {
    page.evaluate_with(
        "([task, url]) => { window.__mockBrowser.seedTaskUrl(task, url); }",
        [TASK, URL],
    );
}

/// Whether the element is the one that got the guest. An element made anew has no such function. The calls to the core cannot tell
/// it here: nothing of the task changed, so a new element would just never be told.
#[track_caller]
fn has_same_guest(page: &Page) -> bool {
    page.read(
        r#"(guest) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          return typeof element?.getWebContentsId === 'function' && element.getWebContentsId() === guest;
        }"#,
        GUEST,
    )
}

fn second_push() {
    let page = open_with_url();
    push(&page, FOR_USER);
    dialog(&page).wait_visible(10_000);
    pane(&page).wait_visible(10_000);
    attach_guest(&page);
    let registers = || {
        page.evaluate(
            "() => window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'register').length",
        )
    };
    poll(registers).to_be(1);

    // The mock answers in the same turn, and then a pane that shows its spinner meanwhile never draws it. A real answer takes time.
    page.evaluate(
        "() => {
          const { browser } = window.electronAPI;
          const getUrls = browser.getUrls;
          browser.getUrls = (task, project) => new Promise((resolve) => {
            window.__urlAsked = true;
            setTimeout(() => {
              resolve(getUrls(task, project));
              window.__urlAnswered = true;
            }, 500);
          });
        }",
    );
    seed_url(&page);
    push(&page, FOR_USER);

    // While the answer is on its way.
    poll(|| page.evaluate("() => window.__urlAsked === true"))
        .pauses(&[20])
        .to_be(true);
    settle_frames(&page, 2);
    expect(&loading(&page)).to_have_count(0);
    assert!(has_same_guest(&page), "the guest went meanwhile");

    // And once it is there.
    page.wait_for_function("() => window.__urlAnswered === true", (), 5_000);
    settle_frames(&page, 2);
    expect(&pane(&page)).to_be_visible();
    expect(&loading(&page)).to_have_count(0);
    assert!(has_same_guest(&page), "the guest went at the end");
    assert_eq!(calls(&page, "register"), 1);
    assert_eq!(calls(&page, "unregister"), 0);
}

/// It puts the pane away as the user's own button does. The window is the user's.
fn close_push() {
    let page = open_with_url();
    push(&page, FOR_USER);
    dialog(&page).wait_visible(10_000);
    pane(&page).wait_visible(10_000);

    request_close(&page);
    pane(&page).wait_hidden(10_000);
    expect(&dialog(&page)).to_be_visible();
}
