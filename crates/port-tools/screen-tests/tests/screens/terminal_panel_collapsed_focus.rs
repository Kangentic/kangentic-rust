//! The core sends output only to the terminals that the page says it shows. A closed panel has none, and nobody there would confirm what
//! comes. If the page still named its session, the core would wait for that in the end, and the agent would stand still.
use crate::expect::poll;
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a collapsed terminal panel drops its session from the focused set",
    closed_panel_gets_no_output,
)]);

/// Waits until the last list of sessions that the page gave to the core has the one of the panel, or has it no more.
#[track_caller]
fn expect_output_wanted(page: &Page, is_wanted: bool) {
    let wanted = || -> Vec<String> {
        page.read(
            "() => window.electronAPI.sessions.__setFocusedCalls.at(-1) ?? []",
            (),
        )
    };
    poll(wanted)
        .timeout(10_000)
        .until(|sessions| sessions.iter().any(|one| one == SESSION) == is_wanted);
}

fn closed_panel_gets_no_output() {
    let page = OneAgent {
        lane: Some("Executing"),
        activity: Some("thinking"),
        size: Some((1600, 1000)),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(15_000);
    let terminal = page.get_by_test_id("terminal-session-pane");
    terminal.wait_visible(10_000);
    expect_output_wanted(&page, true);

    page.locator(r#"button[aria-label="Collapse terminal panel"]"#)
        .click();
    // The terminal goes once the panel has slid shut.
    terminal.wait_hidden(10_000);
    expect_output_wanted(&page, false);

    // Without this the terminal would stay silent after it was opened again.
    page.locator(r#"button[aria-label="Expand terminal panel"]"#)
        .click();
    terminal.wait_visible(10_000);
    expect_output_wanted(&page, true);
}
