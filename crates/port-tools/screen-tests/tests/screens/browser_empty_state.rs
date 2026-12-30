//! What a Browser pane shows before it has an address. Without these a user can press Open or one of the usual addresses and get no
//! page, or can save an address that is none.
use serde_json::Value;

use crate::app::open_app;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "BrowserEmptyState (Windows platform) > renders all four quick picks with the expected labels",
        quick_picks,
    ),
    (
        "BrowserEmptyState (Windows platform) > quick pick click seeds the task URL and dismisses the empty state",
        quick_pick_opens,
    ),
    (
        "BrowserEmptyState (Windows platform) > typing a URL and pressing Open submits the normalized value",
        typed_address,
    ),
    (
        "BrowserEmptyState (Windows platform) > blank input surfaces an error and does not seed a URL",
        blank_address,
    ),
    (
        "BrowserEmptyState (Windows platform) > WSL hint renders when platform === win32",
        hint_on_windows,
    ),
    (
        "BrowserEmptyState (macOS platform) > WSL hint is hidden when platform !== win32",
        no_hint_on_a_mac,
    ),
]);

const WSL_HINT: &str = "On Windows: if your dev server runs in WSL";

/// One task with an agent, on a computer with this system.
#[track_caller]
fn launch_on(platform: &str) -> Page {
    let how = Open {
        size: Some((1280, 900)),
        ..Open::default()
    };
    let platform = format!("window.__mockPlatform = '{platform}';");
    let page = open_app(
        &how,
        &[&platform, include_str!("seeds/browser_empty_state.js")],
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// Runs a case with the pane open on the page they share, and closes the window for the next one.
#[track_caller]
fn on_windows(case: impl FnOnce(&Page)) {
    let page = shared(|| launch_on("win32"));
    open_browser_pane(&page, "Control+Shift+B");
    case(&page);
    close_dialog(&page);
}

fn empty_state(page: &Page) -> Locator {
    page.get_by_test_id("browser-empty-state")
}

fn address(page: &Page) -> Locator {
    page.get_by_test_id("browser-empty-state-input")
}

#[track_caller]
fn open_browser_pane(page: &Page, keys: &str) {
    // The case before may have saved an address.
    page.evaluate("() => { window.__mockBrowser.reset(); }");
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Empty Browser Task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    // The app remembers for each task whether its pane is open, and the keys would close it. The button can be out of sight in a
    // narrow window, and the keys always work.
    if !empty_state(page).is_visible() {
        page.press(keys);
    }
    empty_state(page).wait_visible(5_000);
}

/// Takes the pane away before the window closes. While an agent runs, a closed window keeps its pane and only hides it, and the
/// keys only hide the pane too. Only what an agent sends to close it takes it away.
#[track_caller]
fn close_dialog(page: &Page) {
    // By now it can show a page and no longer the empty state.
    let pane = page.locator(r#"[data-testid="browser-pane"], [data-testid="browser-empty-state"]"#);
    if pane.count() > 0 {
        page.evaluate(
            "() => {
              window.__mockBrowser.emitPaneCloseRequest('proj-browser-empty', ['task-browser-empty']);
            }",
        );
        pane.first().wait_detached(3_000);
    }
    page.get_by_test_id("task-detail-close").click();
    page.get_by_test_id("task-detail-dialog").wait_hidden(3_000);
}

/// The address that is saved for the task.
#[track_caller]
fn saved_address(page: &Page) -> Value {
    page.evaluate(
        "async () => (await window.electronAPI.browser.getUrls('task-browser-empty')).taskOverride",
    )
}

#[track_caller]
fn press_open(page: &Page) {
    page.get_by_test_id("browser-empty-state-open").click();
}

fn quick_picks() {
    on_windows(|page| {
        for label in [
            "localhost:3000",
            "localhost:5173",
            "localhost:4321",
            "localhost:8080",
        ] {
            expect(&page.get_by_test_id(&format!("browser-quick-pick-{label}"))).to_be_visible();
        }
    });
}

fn quick_pick_opens() {
    on_windows(|page| {
        page.get_by_test_id("browser-quick-pick-localhost:5173")
            .click();
        expect(&empty_state(page)).timeout(3_000).to_be_hidden();
        // An address without a path gets a slash at its end.
        assert_eq!(saved_address(page), "http://localhost:5173/");
    });
}

fn typed_address() {
    on_windows(|page| {
        address(page).fill("example.com");
        press_open(page);
        expect(&empty_state(page)).timeout(3_000).to_be_hidden();
        assert_eq!(saved_address(page), "http://example.com/");
    });
}

fn blank_address() {
    on_windows(|page| {
        address(page).fill("   ");
        press_open(page);
        expect(&page.get_by_text("Enter a valid http:// or https:// URL.")).to_be_visible();
        assert_eq!(saved_address(page), Value::Null);
        expect(&empty_state(page)).to_be_visible();
    });
}

fn hint_on_windows() {
    on_windows(|page| expect(&page.get_by_text(WSL_HINT)).to_be_visible());
}

fn no_hint_on_a_mac() {
    let page = launch_on("darwin");
    open_browser_pane(&page, "Meta+Shift+B");
    expect(&page.get_by_text(WSL_HINT)).to_be_hidden();
    close_dialog(&page);
}
