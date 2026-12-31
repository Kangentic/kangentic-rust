//! A person loses a conversation that still runs when the page loads again and its window comes back empty, or with the number of
//! another terminal.
//!
//! Only the page knows which window shows which terminal, and a reload takes that away while the agents go on. So this loads the page
//! again for real, over a real terminal.
use serde::Deserialize;
use serde_json::Value;

use crate::agents::Desk;
use crate::board::{dismiss_onboarding, wait_for_board};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminals::{start_first_terminal, start_next_terminal, stop, windows};

pub const FILE: File = File::free(&[(
    "Command Terminal reload recovery > a real page reload reattaches the survivor under its own terminal number",
    comes_back_under_its_number,
)]);

/// A Command Terminal that runs. The one that started first is the smallest. Its place in the panel is what this looks at, so it cannot say
/// which one is meant.
#[derive(Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
struct Terminal {
    started_at: String,
    id: String,
}

/// The terminals that run, in the order of their starts.
#[track_caller]
fn terminals(page: &Page) -> Vec<Terminal> {
    let mut rows: Vec<Terminal> = page.read(
        "async () => (await window.electronAPI.sessions.list())
          .filter((session) => session.transient && session.status === 'running')
          .map((session) => ({ id: session.id, startedAt: session.startedAt }))",
        Value::Null,
    );
    rows.sort();
    rows
}

fn ids(page: &Page) -> Vec<String> {
    terminals(page).into_iter().map(|row| row.id).collect()
}

fn comes_back_under_its_number() {
    set_timeout(135_000);
    let desk = Desk::start("command-terminal-reload-recovery", &["claude"], "default");
    let page = &desk.page;
    let windows = windows(page);

    start_first_terminal(page);
    poll(|| terminals(page).len()).timeout(30_000).to_be(1);
    start_next_terminal(page);
    poll(|| terminals(page).len()).timeout(30_000).to_be(2);

    // The first one ends, so the one that is left is not number 1. A window that is only given the next free number would say 1.
    let mut both = terminals(page).into_iter().map(|row| row.id);
    let first = both.next().expect("the first terminal");
    let second = both.next().expect("the second terminal");
    stop(page, &first);
    poll(|| ids(page))
        .timeout(15_000)
        .to_be(vec![second.clone()]);

    page.reload();
    dismiss_onboarding(page);
    wait_for_board(page);

    // The terminal went on without its page.
    poll(|| ids(page))
        .timeout(15_000)
        .to_be(vec![second.clone()]);
    // The panel was open, so it opens by itself. The keys would close it here.
    windows.first().wait_visible(20_000);
    expect(&page.get_by_text_exactly("Command Terminal 2").first())
        .timeout(15_000)
        .to_be_visible();

    // A new terminal in the window would look alike, so it has to be the same one and the only one, and the window shows it.
    let after = ids(page);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0], second);
    expect(
        &page
            .locator(&format!("[data-session-id=\"{second}\"]"))
            .first(),
    )
    .timeout(15_000)
    .to_be_visible();
    expect(&windows).to_have_count(1);
}
