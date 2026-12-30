//! Links in the terminal of a task's window and of the panel below the board. A window has the Kangentic browser beside its terminal, so a
//! link can open there. Without these it opens in the wrong browser, takes the page away that was open, or opens nowhere.
//!
//! The Command Terminal has its own file, `terminal_link_click.rs`.
use serde_json::{Value, json};

use crate::app::mark_first_output;
use crate::browser_pane::{GUEST, PROJECT, SESSION, TASK, URL, card, flags, guest, open, toggle};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::terminal_replies::{draw_and_wait, wait_for_first_reply};

pub const FILE: File = File::free(&[
    (
        "with the task's Browser popped out, the tip lists both clicks and Ctrl+click sends the link to that window, with no request for an in-app pane",
        browser_in_its_own_window,
    ),
    (
        "a task window's terminal lists both clicks and Ctrl+click shows its Kangentic browser on the link, and a second Ctrl+click keeps it open and loads the link through its page",
        browser_beside_the_terminal,
    ),
    (
        "a link click with Changes open puts Changes away and shows the Browser pane",
        in_place_of_changes,
    ),
    (
        "a request made before the pane's first dom-ready waits, and loads once the page is ready",
        waits_for_the_page,
    ),
    (
        "a clicked link is the first page of a task whose pane was closed and has a saved URL",
        before_the_saved_address,
    ),
    (
        "with no Kangentic browser beside the terminal, an OSC 8 link stacks its destination over one row, and a plain link has one row and Ctrl+click opens the default browser",
        panel_below_the_board,
    ),
]);

const LINK: &str = "http://localhost:5173/signup";
const OTHER_LINK: &str = "http://localhost:5173/login";
const BOTH_CLICKS: [&str; 2] = ["Open in default browser", "Open in Kangentic browser"];

#[track_caller]
fn open_board() -> Page {
    let page = open(&[]);
    mark_first_output(&page, SESSION);
    page
}

#[track_caller]
fn open_task(page: &Page) -> Locator {
    card(page).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
}

/// The part of the terminal with the text.
fn screen(inside: &Locator) -> Locator {
    inside.locator(".xterm-screen").first()
}

fn tip(page: &Page) -> Locator {
    page.get_by_test_id("terminal-link-tip")
}

fn clicks_of(tip: &Locator) -> Locator {
    tip.locator("[data-link-target]")
}

fn address(page: &Page) -> Locator {
    page.get_by_test_id("browser-url-input")
}

/// Writes a text into the first row, and waits until the terminal has read it. What comes while the terminal still loads is dropped, so
/// first it is asked until it answers.
#[track_caller]
fn draw_first_row(page: &Page, text: &str) {
    wait_for_first_reply(page, SESSION);
    draw_and_wait(page, SESSION, &format!("\u{1b}[2J\u{1b}[1;1H{text}"));
}

#[track_caller]
fn hover_first_row(page: &Page, screen: &Locator) {
    let area = screen.bounding_box();
    page.mouse_move(area.x + 40.0, area.y + 6.0);
    page.mouse_move(area.x + 42.0, area.y + 6.0);
    expect(screen).to_have_class(pattern("xterm-cursor-pointer", ""));
}

/// Goes off the link and back. The terminal looks for a link only when the pointer comes to another letter.
#[track_caller]
fn hover_first_row_again(page: &Page, screen: &Locator) {
    let area = screen.bounding_box();
    page.mouse_move(area.x + 20.0, area.bottom() - 10.0);
    hover_first_row(page, screen);
}

#[track_caller]
fn ctrl_click(page: &Page) {
    page.key_down("Control");
    page.mouse_down();
    page.mouse_up();
    page.key_up("Control");
}

/// The links that went to the default browser.
#[track_caller]
fn opened_outside(page: &Page) -> Vec<String> {
    page.read("() => window.__openedExternalUrls ?? []", ())
}

/// The link that still waits for the page of the pane, or null.
#[track_caller]
fn waiting_link(page: &Page) -> Value {
    page.evaluate_with(
        "(task) => window.__zustandStores.session.getState().browserNavigateRequests?.[task] ?? null",
        TASK,
    )
}

/// Whether the pane is open, and whether it is hidden while its page lives on.
#[track_caller]
fn open_and_held(page: &Page) -> (bool, bool) {
    let flags = flags(page);
    (flags.open, flags.held)
}

#[track_caller]
fn save_address(page: &Page, url: &str) {
    page.evaluate_with(
        "([task, url]) => { window.__mockBrowser.seedTaskUrl(task, url); }",
        [TASK, url],
    );
}

/// Gives the pane what the app asks its page for, and writes down what the page is told to load.
#[track_caller]
fn stub_guest(page: &Page) {
    page.evaluate_with(
        r#"([guest, url]) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          window.__loads = [];
          element.getWebContentsId = () => guest;
          element.getURL = () => url;
          element.loadURL = async (wanted) => { window.__loads.push(wanted); };
        }"#,
        json!([GUEST, URL]),
    );
}

/// The page of the pane says that it is there.
#[track_caller]
fn say_ready(page: &Page) {
    guest(page).evaluate("(element) => { element.dispatchEvent(new Event('dom-ready')); }");
}

#[track_caller]
fn loads(page: &Page) -> Vec<String> {
    page.read("() => window.__loads ?? []", ())
}

fn browser_in_its_own_window() {
    let page = open_board();
    page.evaluate_with(
        "(key) => { window.__mockFirePopOutChanged([key]); }",
        format!("browser:{PROJECT}:{TASK}"),
    );
    let dialog = open_task(&page);
    draw_first_row(&page, LINK);
    hover_first_row(&page, &screen(&dialog));
    let tip = tip(&page);
    expect(&tip).to_be_visible();
    expect(&clicks_of(&tip)).to_have_texts(&BOTH_CLICKS);

    ctrl_click(&page);
    // That window keeps its state for itself, so the core brings the link there.
    poll(|| page.evaluate("() => window.__popOutNavigations ?? []"))
        .to_be(json!([{ "projectId": PROJECT, "ownerKey": TASK, "url": LINK }]));
    let outside = opened_outside(&page);
    assert!(outside.is_empty(), "{outside:?}");
    // Nothing is left behind that would open a pane here.
    assert_eq!(waiting_link(&page), Value::Null);
    assert_eq!(open_and_held(&page), (false, false));
    expect(&guest(&page)).to_have_count(0);
}

fn browser_beside_the_terminal() {
    let page = open_board();
    let dialog = open_task(&page);
    let screen = screen(&dialog);
    expect(&page.get_by_test_id("browser-pane")).to_have_count(0);
    draw_first_row(&page, LINK);
    hover_first_row(&page, &screen);
    let tip = tip(&page);
    expect(&tip).to_be_visible();
    expect(&clicks_of(&tip)).to_have_texts(&BOTH_CLICKS);

    ctrl_click(&page);
    expect(&address(&page)).timeout(10_000).to_have_value(LINK);
    let guest = guest(&page);
    expect(&guest)
        .timeout(10_000)
        .to_have_attribute("src", LINK);
    let outside = opened_outside(&page);
    assert!(outside.is_empty(), "{outside:?}");

    // The pane is there already, and its page takes the second link.
    stub_guest(&page);
    say_ready(&page);
    poll(|| open_and_held(&page)).to_be((true, false));
    draw_first_row(&page, OTHER_LINK);
    hover_first_row_again(&page, &screen);
    ctrl_click(&page);
    poll(|| loads(&page)).to_be([OTHER_LINK]);
    // The button of the pane would have hidden it here.
    assert_eq!(open_and_held(&page), (true, false));
    expect(&guest).to_have_count(1);
}

fn in_place_of_changes() {
    let page = open_board();
    let dialog = open_task(&page);
    let is_changes_open = || {
        page.evaluate_with(
            "(task) => window.__zustandStores.session.getState().changesOpenTasks.has(task)",
            TASK,
        )
    };
    page.get_by_test_id("changes-toggle").click();
    poll(is_changes_open).to_be(true);

    draw_first_row(&page, LINK);
    hover_first_row(&page, &screen(&dialog));
    ctrl_click(&page);
    expect(&guest(&page))
        .timeout(10_000)
        .to_have_attribute("src", LINK);
    poll(is_changes_open).to_be(false);
}

fn waits_for_the_page() {
    let page = open_board();
    save_address(&page, URL);
    open_task(&page);
    toggle(&page).click();
    expect(&guest(&page)).timeout(10_000).to_have_count(1);
    stub_guest(&page);

    // The link and two frames in one go. After 2.5 seconds the pane takes its page for ready without a word from it.
    page.evaluate_with(
        "async ([task, url]) => {
          window.__zustandStores.session.getState().requestBrowserNavigate(task, url);
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        }",
        [TASK, OTHER_LINK],
    );
    let early = loads(&page);
    assert!(early.is_empty(), "{early:?}");
    assert_eq!(waiting_link(&page)["url"], OTHER_LINK);

    say_ready(&page);
    poll(|| loads(&page)).to_be([OTHER_LINK]);
    poll(|| waiting_link(&page)).to_be(Value::Null);
}

fn before_the_saved_address() {
    let page = open_board();
    save_address(&page, "http://localhost:5173/saved");
    let dialog = open_task(&page);
    expect(&page.get_by_test_id("browser-pane")).to_have_count(0);

    draw_first_row(&page, LINK);
    hover_first_row(&page, &screen(&dialog));
    ctrl_click(&page);
    expect(&address(&page)).timeout(10_000).to_have_value(LINK);
    expect(&guest(&page)).to_have_attribute("src", LINK);
}

fn panel_below_the_board() {
    let page = open_board();
    let panel = page.get_by_test_id("terminal-session-pane").first();
    panel.wait_visible(10_000);
    let screen = screen(&panel);
    let tip = tip(&page);

    // A link with words of its own says where it leads.
    let hidden_link = format!("\u{1b}]8;;{LINK}\u{1b}\\canvas\u{1b}]8;;\u{1b}\\");
    draw_first_row(&page, &hidden_link);
    hover_first_row(&page, &screen);
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("data-shape", "stack");
    expect(&tip.locator(r#"[data-tooltip-part="destination"]"#)).to_have_text(LINK);
    expect(&clicks_of(&tip)).to_have_texts(&["Open in default browser"]);
    // The next tip has to be a new one.
    page.mouse_move(0.0, 0.0);
    expect(&tip).to_have_count(0);

    draw_first_row(&page, LINK);
    hover_first_row_again(&page, &screen);
    expect(&tip).to_be_visible();
    expect(&clicks_of(&tip)).to_have_texts(&["Open in default browser"]);
    ctrl_click(&page);
    poll(|| opened_outside(&page)).to_be([LINK]);
    expect(&guest(&page)).to_have_count(0);
}
