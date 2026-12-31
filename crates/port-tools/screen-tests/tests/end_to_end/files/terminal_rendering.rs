//! The panel below the board has a tab for a new session, and its terminal is drawn there.
use crate::agents::Desk;
use crate::expect::expect;
use crate::locator::{Find, pattern};
use crate::runner::File;
use crate::sessions::wait_for_task_scrollback;

pub const FILE: File = File::free(&[(
    "Terminal Rendering > bottom terminal panel shows xterm after session spawn",
    draws_its_terminal,
)]);

fn draws_its_terminal() {
    let desk = Desk::start("terminal-rendering", &["claude"], "default");
    let page = &desk.page;
    let task = desk.plan("Term Panel", "Test terminal in bottom panel");
    wait_for_task_scrollback(page, &task, "MOCK_CLAUDE_SESSION:", 15_000);

    let panel = page.locator(".resize-handle ~ div");
    let tab = panel
        .locator("button")
        .having_text(pattern("term-panel", "i"))
        .first();
    expect(&tab).to_be_visible();
    tab.click();
    expect(&panel.locator(".xterm").first()).to_be_visible();
    let screen = panel.locator(".xterm-screen").first();
    expect(&screen).to_be_visible();
    let place = screen.bounding_box();
    assert!(place.width > 50.0);
    assert!(place.height > 20.0);
}
