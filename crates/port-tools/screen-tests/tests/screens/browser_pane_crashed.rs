//! Without this a page whose process has ended looks like one that works, Reload does nothing, or the red marks stay after it.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::browser_pane::{
    GUEST, SEED, TASK, attach_guest, calls, column, guest, reset_with_url, show_pane, toggle,
};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a crashed page is covered, says why, reloads, and turns the marks outside the pane red",
    crash_and_reload,
)]);

fn cover(page: &Page) -> Locator {
    page.get_by_test_id("browser-pane-crashed")
}

/// The mark on the button of the pane.
fn badge(page: &Page) -> Locator {
    page.get_by_test_id("browser-toggle-alive")
}

/// The guest says that its process has ended. The event has the reason in `details`, as that of Electron does.
#[track_caller]
fn crash(page: &Page, reason: &str) {
    guest(page).evaluate_with(
        "(element, reason) => {
          const details = { reason, exitCode: -36861 };
          element.dispatchEvent(Object.assign(new Event('render-process-gone'), { details }));
        }",
        reason,
    );
}

/// The guest says that it has loaded its page.
#[track_caller]
fn load(page: &Page) {
    guest(page).evaluate("(element) => { element.dispatchEvent(new Event('dom-ready')); }");
}

/// The core tells which pages have stopped, always all of them. Only that turns the marks red.
#[track_caller]
fn tell_stopped(page: &Page, stopped: &Value) {
    page.evaluate_with(
        "(stopped) => { window.__mockBrowser.emitCrashedSurfaces(stopped); }",
        stopped,
    );
}

#[track_caller]
fn open_live_pane() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let page = open_app(&how, &[SEED]);
    column(&page).wait_visible(15_000);
    reset_with_url(&page);
    show_pane(&page);
    guest(&page).wait_attached(5_000);
    guest(&page).evaluate(
        "(element) => {
          window.__guestReloads = 0;
          element.reload = () => { window.__guestReloads += 1; };
        }",
    );
    attach_guest(&page);
    page
}

/// The parts follow each other on one page, because each looks at what the one before left.
fn crash_and_reload() {
    let page = open_live_pane();
    let cover = cover(&page);
    let badge = badge(&page);
    let out_of_memory = json!({ TASK: "out-of-memory" });
    let crashed = json!({ TASK: "crashed" });
    let none = json!({});
    expect(&badge).to_have_attribute("data-badge", "idle");
    expect(&cover).to_have_count(0);

    // It covers the page and says why.
    crash(&page, "oom");
    expect(&cover).to_be_visible();
    expect(&cover).to_contain_text("This page stopped");
    expect(&cover).to_contain_text("It ran out of memory.");
    let is_bar_covered = page.evaluate(
        r#"() => {
          const bar = document.querySelector('[data-testid="annotation-bar"]');
          if (!bar) throw new Error('there is no annotation bar');
          const box = bar.getBoundingClientRect();
          const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
          return Boolean(hit?.closest('[data-testid="browser-pane-crashed"]'));
        }"#,
    );
    assert_eq!(is_bar_covered, true);
    // A guest takes the pointer through whatever lies over it.
    expect(&guest(&page)).to_have_css("pointer-events", "none");
    // The pane itself changes no mark.
    expect(&badge).to_have_attribute("data-badge", "idle");
    tell_stopped(&page, &out_of_memory);
    expect(&badge).to_have_attribute("data-badge", "problems");

    // The next load takes the cover away.
    page.get_by_test_id("browser-pane-crashed-reload").click();
    assert_eq!(page.evaluate("() => window.__guestReloads"), 1);
    load(&page);
    tell_stopped(&page, &none);
    expect(&cover).to_have_count(0);
    expect(&badge).to_have_attribute("data-badge", "idle");
    expect(&guest(&page)).to_have_css("pointer-events", "auto");

    // Any other reason is a crash.
    crash(&page, "killed");
    tell_stopped(&page, &crashed);
    expect(&cover).to_contain_text("It crashed.");

    // With the pane hidden, its button says it.
    let toggle = toggle(&page);
    toggle.click();
    expect(&badge).to_have_attribute("data-badge", "problems");
    expect(&toggle).to_have_accessible_description(pattern("Page crashed", ""));
    tell_stopped(&page, &out_of_memory);
    expect(&toggle).to_have_accessible_description(pattern("Page ran out of memory", ""));

    // With the window closed, the globe on the card says it.
    page.get_by_test_id("task-detail-dialog")
        .get_by_role(&Role::exactly("button", "Close"))
        .first()
        .click();
    let globe = page.get_by_test_id("task-card-browser-alive");
    expect(&globe).to_have_attribute("data-crash-kind", "out-of-memory");
    expect(&globe).to_have_accessible_description(pattern(
        r"ran out of memory\. Open the task to reload it\.",
        "",
    ));
    expect(&globe.locator("svg")).to_have_attribute("aria-label", "Browser page stopped");
    tell_stopped(&page, &crashed);
    expect(&globe).to_have_attribute("data-crash-kind", "crashed");
    expect(&globe)
        .to_have_accessible_description(pattern(r"crashed\. Open the task to reload it\.", ""));

    load(&page);
    tell_stopped(&page, &none);
    expect(&globe)
        .not()
        .to_have_attribute("data-crash-kind", pattern(".+", ""));

    // All of it was one guest.
    let guests: Vec<u32> = page.read(
        "() => {
          const told = window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'register');
          return [...new Set(told.map((call) => call.input.webContentsId))];
        }",
        (),
    );
    assert_eq!(guests, [GUEST]);
    assert_eq!(calls(&page, "unregister"), 0);
}
