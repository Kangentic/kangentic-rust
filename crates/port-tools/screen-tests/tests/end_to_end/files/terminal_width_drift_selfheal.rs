//! A terminal whose agent got another size than the window shows gets the window's size back by itself.
//!
//! A resize can be lost, or another one can come after it. The agent then draws for a width that nobody sees: each line begins further to
//! the right than the one above, and the left edge is cut off. A terminal in the page tells its size only when it changes, so without this
//! the user has to resize the window by hand. The test gives the agent a wrong size through the same message that a window sends.
use serde_json::json;

use crate::echoes::{
    Drawing, Echo, drawn_width, echoes, has_drawn, keep_echoes, settled_echoes,
    watch_window_widths, window_widths,
};
use crate::expect::poll;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "terminal width-drift self-heal > a rogue PTY resize under an open task-detail window is healed back to the owner grid",
    gets_its_size_back,
)]);

/// Asks for a size as a window does, and gives back whether the agent had another width before.
#[track_caller]
fn resize(page: &Page, session: &str, (cols, rows): (u32, u32)) -> bool {
    page.read(
        "async ({ session, cols, rows }) => (await window.electronAPI.sessions.resize(session, cols, rows)).colsChanged",
        json!({ "session": session, "cols": cols, "rows": rows }),
    )
}

/// Waits until the agent has drawn at this width last.
#[track_caller]
fn wait_until_drawn_at(page: &Page, session: &str, cols: u32) {
    poll(|| drawn_width(page, session))
        .timeout(15_000)
        .pauses(&[250])
        .to_be(Some(cols));
}

fn gets_its_size_back() {
    set_timeout(120_000);
    let drawing = Drawing::start("terminal-width-drift-selfheal", "20");
    let page = &drawing.desk.page;
    let session = &drawing.session;
    poll(|| has_drawn(page, session))
        .timeout(30_000)
        .pauses(&[100])
        .to_be(true);

    // Right before the window opens, so that the last echo is the size of its terminal and not one of the panel.
    keep_echoes(page, session);
    watch_window_widths(page);
    drawing.open_window();
    let opened = settled_echoes(page, 30_000);
    let own = opened.last().expect("the size of the window").size();
    assert!(own.0 > 10, "{own:?}");
    assert!(own.1 > 5, "{own:?}");
    wait_until_drawn_at(page, session, own.0);

    let wrong = (
        if own.0 == 306 { 320 } else { 306 },
        if own.1 == 15 { 20 } else { 15 },
    );
    assert!(resize(page, session, wrong), "the agent kept its width");
    poll(|| echoes(page).iter().any(|echo| echo.size() == wrong))
        .timeout(10_000)
        .pauses(&[100])
        .to_be(true);

    poll(|| echoes(page).last().map(Echo::size))
        .timeout(15_000)
        .pauses(&[250])
        .to_be(Some(own));
    // The window asks once and no more. Two that go on asking would make the agent draw for ever.
    let all = settled_echoes(page, 15_000);
    let last_wrong = all
        .iter()
        .rposition(|echo| echo.cols == wrong.0)
        .expect("the wrong size, which was there before");
    let answer = Echo {
        cols: own.0,
        rows: own.1,
        origin: "desktop".to_owned(),
    };
    assert_eq!(all[last_wrong + 1..], [answer]);
    // The agent may not have drawn at the wrong width at all, when the right one came fast enough.
    wait_until_drawn_at(page, session, own.0);

    // The terminal that the user sees never took the wrong size itself.
    let widths = window_widths(page);
    assert_eq!(widths.len(), 1, "{widths:?}");
    // Last, because this would give the agent its size back too.
    assert!(!resize(page, session, own), "the agent had another width");
}
