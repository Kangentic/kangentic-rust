//! Somebody who has read the changes in a window of their own and closes it is done with them. Without these the panel comes back beside the
//! terminal and has to be closed once more.
use serde_json::json;

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes pop-out close does not reclaim the inline panel > closing the pop-out leaves the panel closed and the pill inactive",
        panel_stays_closed,
    ),
    (
        "Changes pop-out close does not reclaim the inline panel > a pop-out that outlives its task-detail window still clears the flag",
        window_closed_before,
    ),
]);

/// Drawing the panel, and taking it away, can take a while.
const REDRAW: u64 = 10_000;

struct App {
    page: Page,
    /// The button in the header that opens and closes the panel.
    pill: Locator,
    /// Something that only the panel in the task's window has.
    panel: Locator,
}

impl App {
    #[track_caller]
    fn open() -> Self {
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/changes-popout",
                "branch_name": "feature/changes-popout",
                "base_branch": "main",
            }),
            ..OneAgent::default()
        }
        .launch();
        Self {
            pill: page.get_by_test_id("changes-toggle"),
            panel: page.get_by_test_id("changes-expand"),
            page,
        }
    }

    #[track_caller]
    fn open_task(&self) -> Locator {
        self.page
            .locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=The one task")
            .first()
            .click();
        let dialog = self.page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(5_000);
        dialog
    }

    #[track_caller]
    fn open_panel(&self) {
        self.pill.click();
        expect(&self.panel).timeout(REDRAW).to_be_visible();
    }

    /// The core says that the changes are in a window of their own.
    #[track_caller]
    fn detach(&self) {
        self.tell_windows(&[&format!("changes:{PROJECT}:{TASK}")]);
        expect(&self.panel).not().timeout(REDRAW).to_be_visible();
    }

    /// The core tells which windows are open. A page here opens no second one, so the test sends the message.
    #[track_caller]
    fn tell_windows(&self, open: &[&str]) {
        self.page
            .evaluate_with("(open) => { window.__mockFirePopOutChanged(open); }", open);
    }

    /// Whether the task counts as one with an open panel. It does while the panel is only hidden behind the other window.
    #[track_caller]
    fn is_marked_open(&self) -> bool {
        self.page.read(
            "(id) => Array.from(window.__zustandStores.session.getState().changesOpenTasks).includes(id)",
            TASK,
        )
    }
}

fn panel_stays_closed() {
    let app = App::open();
    app.open_task();
    app.open_panel();
    assert!(app.is_marked_open(), "after the click");

    // The button still says that it hides the changes, because nothing else closes them.
    app.detach();
    expect(&app.pill).to_have_accessible_description(pattern("^Hide changes", ""));
    assert!(app.is_marked_open(), "in the other window");

    app.tell_windows(&[]);
    expect(&app.pill)
        .timeout(REDRAW)
        .to_have_accessible_description(pattern("^Show changes", ""));
    expect(&app.panel).not().to_be_visible();
    assert!(!app.is_marked_open(), "after the other window closed");

    app.open_panel();
}

fn window_closed_before() {
    let app = App::open();
    let dialog = app.open_task();
    app.open_panel();
    app.detach();

    // Escape could go to the terminal.
    app.page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
    // No window of the task is there to notice this.
    app.tell_windows(&[]);
    poll(|| app.is_marked_open()).timeout(REDRAW).to_be(false);

    app.open_task();
    expect(&app.pill)
        .timeout(REDRAW)
        .to_have_accessible_description(pattern("^Show changes", ""));
    expect(&app.panel).not().to_be_visible();
}
