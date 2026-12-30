//! Usage, the Agent Monitor and the Knowledge Graph are about all projects, so they never share the window with the Command Terminal.
//!
//! Without this a page about every project names one of them, the panel stays over it, its keys open it over a page it does not belong
//! to, or the Terminal item at the side does nothing.
use serde::Deserialize;

use super::command_terminal_rail::launch_project;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::ensure_command_terminal;

pub const FILE: File = File::free(&[(
    "Usage, Monitor and Graph show no project or toolbar button, and never sit under the panel",
    pages_without_the_panel,
)]);

const USAGE: (&str, &str) = ("usage-stats-button", "stats-page");
/// The item at the side that opens each page, and the page.
const PAGES: [(&str, &str); 3] = [
    USAGE,
    ("agent-monitor-button", "monitor-page"),
    ("knowledge-graph-button", "knowledge-graph-page"),
];

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Panel {
    is_open: bool,
    /// How many terminals the page has a place for.
    terminals: usize,
}

struct App {
    page: Page,
    /// The button in the toolbar of the board, which opens the panel.
    button: Locator,
    /// The item at the side of the window, which does too.
    item: Locator,
    project_name: Locator,
}

impl App {
    #[track_caller]
    fn open() -> Self {
        let how = Open {
            size: Some((1600, 950)),
            ..Open::default()
        };
        let page = launch_project(&how, &[]);
        Self {
            button: page.get_by_test_id("board-command-terminal"),
            item: page.get_by_test_id("app-rail-command-terminal"),
            project_name: page.get_by_test_id("titlebar-project-name"),
            page,
        }
    }

    #[track_caller]
    fn panel(&self) -> Panel {
        self.page.read(
            "() => {
              const state = window.__zustandStores.session.getState();
              return { isOpen: state.commandBarVisible, terminals: Object.keys(state.transientSessions).length };
            }",
            (),
        )
    }

    /// Waits until the panel is open, or closed, with the one terminal that runs.
    #[track_caller]
    fn expect_panel(&self, is_open: bool) {
        let wanted = Panel {
            is_open,
            terminals: 1,
        };
        poll(|| self.panel()).to_be(wanted);
    }

    /// The same, whatever runs in it.
    #[track_caller]
    fn expect_open(&self, is_open: bool) {
        poll(|| self.panel().is_open).to_be(is_open);
    }

    #[track_caller]
    fn open_page(&self, (item, page): (&str, &str)) {
        self.page.get_by_test_id(item).click();
        expect(&self.page.get_by_test_id(page)).to_be_visible();
    }

    #[track_caller]
    fn back_to_board(&self, page: &str) {
        self.page.get_by_test_id("app-rail-projects").click();
        expect(&self.page.get_by_test_id(page)).to_have_count(0);
    }

    /// Whether something lies over the button in the toolbar of the board, or it is not there.
    #[track_caller]
    fn is_toolbar_covered(&self) -> bool {
        self.page.read(
            r#"() => {
              const button = document.querySelector('[data-testid="board-command-terminal"]');
              if (!button) return true;
              const box = button.getBoundingClientRect();
              const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
              return !button.contains(hit);
            }"#,
            (),
        )
    }

    /// How many lines of one pixel stand beside the buttons of the window. `None` is a window without buttons.
    #[track_caller]
    fn lines_beside_window_buttons(&self) -> Option<usize> {
        self.page.read(
            r#"() => {
              const buttons = document.querySelector('[data-testid="window-controls"]');
              if (!buttons) return null;
              return [...buttons.children].filter((child) => getComputedStyle(child).width === '1px').length;
            }"#,
            (),
        )
    }
}

fn pages_without_the_panel() {
    set_timeout(60_000);
    let app = App::open();
    drops_an_open_that_waits(&app);
    for (item, name) in PAGES {
        let page = app.page.get_by_test_id(name);

        // The panel goes, and its terminal runs on. The first turn starts the terminal, and the others find it.
        app.button.click();
        ensure_command_terminal(&app.page);
        app.expect_panel(true);
        app.open_page((item, name));
        app.expect_panel(false);
        app.back_to_board(name);

        // The page has neither the project nor the toolbar. The board has both.
        app.open_page((item, name));
        assert!(app.is_toolbar_covered(), "{name} leaves the toolbar bare");
        expect(&app.item).to_be_visible();
        expect(&app.project_name).to_have_count(0);
        assert_eq!(app.lines_beside_window_buttons(), Some(0), "{name}");
        app.back_to_board(name);
        assert!(!app.is_toolbar_covered(), "the board after {name}");
        expect(&app.project_name).to_be_visible();
        assert_eq!(app.lines_beside_window_buttons(), Some(0), "the board");

        // The keys work on the board, and do nothing on the page.
        for is_open in [true, false] {
            app.page.press("Control+Shift+P");
            app.expect_open(is_open);
        }
        app.open_page((item, name));
        app.page.press("Control+Shift+P");
        // It would have opened before this look, and closed the page.
        assert!(!app.panel().is_open, "{name}");
        expect(&page).to_be_visible();

        // Anything else that opens the panel closes the page.
        app.page.evaluate(
            "() => { window.__zustandStores.session.getState().setPendingOpenCommandTerminal(true); }",
        );
        expect(&page).to_have_count(0);
        app.expect_open(true);
        app.item.click();
        app.expect_open(false);

        // So does the item at the side.
        app.open_page((item, name));
        app.item.click();
        expect(&page).to_have_count(0);
        app.expect_open(true);
        app.item.click();
        app.expect_open(false);
    }
}

/// While the app still brings back the terminals of the last run, the panel waits for that. When a page comes first, it opens no more.
#[track_caller]
fn drops_an_open_that_waits(app: &App) {
    app.page.evaluate(
        "() => {
          const sessions = window.electronAPI.sessions;
          const original = sessions.waitForCommandTerminalRestore;
          const gate = new Promise((resolve) => { window.__releaseRestore = resolve; });
          // Only once.
          sessions.waitForCommandTerminalRestore = () => {
            sessions.waitForCommandTerminalRestore = original;
            return gate;
          };
        }",
    );
    let opening = app.page.get_by_test_id("board-command-terminal-opening");
    app.button.click();
    expect(&opening).to_be_visible();
    app.open_page(USAGE);
    // It would open at once with the release, before the next look, and close the page.
    app.page.evaluate("() => { window.__releaseRestore(); }");
    assert!(!app.panel().is_open);
    expect(&app.page.get_by_test_id(USAGE.1)).to_be_visible();
    app.back_to_board(USAGE.1);
    expect(&opening).to_have_count(0);
}
