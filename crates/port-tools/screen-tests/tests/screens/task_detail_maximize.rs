//! The window of a task that fills the screen and goes back: its button, its keys and its focus. Its terminal takes the new size without a
//! flash, keeps all that the agent says meanwhile, and tells the agent of the new size once.
//! The same for the other ways to change a window's size: a drag of its edge, a drop at the edge of the screen, and the edge of the app.
use serde::Deserialize;
use serde_json::json;

use crate::app::mark_first_output;
use crate::expect::{expect, poll};
use crate::layout_change::read_terminal_trace;
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;
use crate::terminal::fire_session_data;

mod hold;
mod layout;
mod lost_release;
mod pictures;
mod shortcuts;
mod window_edge;

pub const FILE: File = File::free(&[
    (
        "Task Detail: the terminal through a maximize > maximize shows at once with the terminal holding its frame, then the new one: one PTY resize",
        pictures::shows_at_once,
    ),
    (
        "Task Detail: the terminal through a maximize > an agent whose finished frame lands 130 ms after the resize ends the hold on that frame, drawn whole",
        pictures::ends_on_the_agents_frame,
    ),
    (
        "Task Detail: the terminal through a maximize > a terminal whose box grows draws no old text in it until the agent's frame is in",
        pictures::grows,
    ),
    (
        "Task Detail: the terminal through a maximize > a terminal whose box shrinks keeps its bottom rows, the input box, where the agent's frame puts them",
        pictures::shrinks,
    ),
    (
        "Task Detail: the terminal through a maximize > a frame in a box that grew fades in, and one in a box that shrank does not, with Animations on",
        hold::fades_in,
    ),
    (
        "Task Detail: the terminal through a maximize > output that never stops still ends the hold by the cap, and every byte of it is drawn",
        hold::endless_output,
    ),
    (
        "Task Detail: the terminal through a maximize > when main refuses the terminal, the repaint wait is released at the answer and the hold ends",
        hold::size_refused,
    ),
    (
        "Task Detail: the terminal through a maximize > when main keeps another grid for the terminal, the repaint wait is released at the answer and the hold ends",
        hold::another_size_kept,
    ),
    (
        "Task Detail: the terminal through a maximize > a pty-resized echo during a frame hold is skipped: the hold sends its grid once and nothing re-asserts",
        hold::echo_is_skipped,
    ),
    (
        "Task Detail: the terminal through a maximize > dropping a window on the screen edge snaps it as a layout change: its terminal holds its frame until it repaints",
        hold::dropped_at_the_edge,
    ),
    (
        "Task Detail: the terminal through a maximize > a terminal still under its launch overlay does not hold a frame through a maximize",
        hold::nothing_to_hold_yet,
    ),
    (
        "Task Detail: the terminal through a maximize > a terminal still replaying its scrollback does not hold a frame through a maximize",
        hold::still_loads_its_text,
    ),
    (
        "Task Detail: the terminal through a drag of the OS window edge > a maximized task window terminal resizes a few times, not once a step, and ends on the final grid",
        window_edge::maximized_window,
    ),
    (
        "Task Detail: the terminal through a drag of the OS window edge > the bottom panel terminal, which the gate holds too, still refits once the drag ends",
        window_edge::panel_below,
    ),
    (
        "Task Detail: window shortcuts and the Command Terminal panel > Ctrl+Shift+M maximizes the Command Terminal panel, and Ctrl+Shift+W hides it, never the task window under it",
        shortcuts::over_a_task,
    ),
    (
        "Task Detail: window shortcuts and the Command Terminal panel > Ctrl+Shift+M and Ctrl+Shift+W act on a conversation window, but with the Command Terminal open over it only the panel reacts",
        shortcuts::over_a_conversation,
    ),
    (
        "Task Detail: window shortcuts and the Command Terminal panel > Ctrl+Shift+M and Ctrl+Shift+W act on the Agent Monitor's task window, and Ctrl+Shift+P opens no panel over it",
        shortcuts::in_the_monitor,
    ),
    (
        "Task Detail: a resize whose release went unseen > the next maximize still refits the terminal: the drag closes once the pointer shows its button up",
        lost_release::next_maximize_fits,
    ),
    (
        "Task Detail: a resize whose release went unseen > a tiled group's outer edge drag ends where it stood once the pointer shows its button up, and the edge takes the next drag",
        lost_release::edge_of_a_group,
    ),
    (
        "Task Detail: maximize / restore > maximize fills the screen and insets the backdrop; restore returns to windowed size",
        layout::fills_the_screen,
    ),
    (
        "Task Detail: maximize / restore > Ctrl+Shift+B toggles the Browser pane when canShowBrowser is true",
        layout::browser_by_keys,
    ),
    (
        "Task Detail: maximize / restore > edit mode: maximize button is present and Ctrl+Shift+M toggles the layout",
        layout::form,
    ),
    (
        "Task Detail: maximize / restore > edit mode: discarding unsaved changes confirms, layered over the still-visible dialog",
        layout::asks_before_it_discards,
    ),
    (
        "Task Detail: maximize / restore > New Task create dialog: maximize button and Ctrl+Shift+M toggle the layout",
        layout::new_task,
    ),
    (
        "Task Detail: maximize / restore > BaseDialog default props: non-maximize consumer keeps inset-0 and rounded-lg",
        layout::plain_dialog,
    ),
    (
        "Task Detail: pop out of tiling > a tiled pane has a named Pop out of tiling control that floats it, and a lone window has none",
        layout::pops_out,
    ),
    (
        "Task Detail: maximize focus restore > maximize then restore via button returns keyboard focus to the xterm textarea",
        layout::gives_the_focus_back,
    ),
]);

const TITLE: &str = "Maximize Task";
/// A second task, which the seed adds to To Do.
const EDIT_TASK: &str = "task-to-edit";
const EDIT_TITLE: &str = "Edit Mode Task";
/// The area that the windows lie in.
const OVERLAY: &str = r#"[data-testid="window-overlay"]"#;
/// The last line of what the agent of `Window::open_still` has said.
const LAST_LINE: usize = 23;

/// What the terminal holds.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Grid {
    cols: u32,
    viewport_rows: Vec<String>,
    cursor_row: Option<usize>,
}

/// The board with a running task in Code Review and the other one in To Do.
#[track_caller]
fn launch() -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "title": TITLE,
            "description": "Task used for the maximize toggle test",
            "worktree_path": "/mock/worktrees/maximize",
            "branch_name": "feature/maximize",
            "base_branch": "main",
            "use_worktree": null,
        }),
        after: include_str!("seeds/task_detail_maximize.js").to_owned(),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(15_000);
    page
}

/// The size of each terminal that the page has told the core, by the session, the oldest first.
#[track_caller]
fn sizes_sent(page: &Page) -> Vec<(String, u32)> {
    page.read(
        "() => window.electronAPI.sessions.__resizeCalls.map(({ sessionId, cols }) => [sessionId, cols])",
        (),
    )
}

#[track_caller]
fn forget_sizes(page: &Page) {
    page.evaluate("() => { window.electronAPI.sessions.__resizeCalls.length = 0; }");
}

/// Waits until no size was told for a moment, and forgets all until then.
#[track_caller]
fn settle_sizes(page: &Page) {
    let mut before = None;
    poll(|| {
        let count = sizes_sent(page).len();
        let is_settled = before == Some(count);
        before = Some(count);
        is_settled
    })
    .pauses(&[300])
    .timeout(8_000)
    .to_be(true);
    forget_sizes(page);
}

/// The window of a task.
struct Window {
    page: Page,
}

impl Window {
    /// Opens the window of the task that runs.
    #[track_caller]
    fn open() -> Self {
        Self::open_on(launch())
    }

    #[track_caller]
    fn open_on(page: Page) -> Self {
        Self::click_card(&page, "Code Review", TITLE);
        Self { page }
    }

    /// Opens the task in To Do, which shows its form.
    #[track_caller]
    fn open_form() -> Self {
        let page = launch();
        wait_for_panel(&page);
        Self::click_card(&page, "To Do", EDIT_TITLE);
        let window = Self { page };
        window.dialog().wait_visible(5_000);
        window
    }

    #[track_caller]
    fn click_card(page: &Page, lane: &str, title: &str) {
        page.locator(&format!(r#"[data-swimlane-name="{lane}"]"#))
            .locator(&format!("text={title}"))
            .first()
            .click();
    }

    /// Opens it with its agent on screen and its terminal full of text. The cursor is hidden, because it blinks, and nothing is animated.
    #[track_caller]
    fn open_still() -> Self {
        let window = Self::open();
        window.wait_for_terminal();
        window.show_agent();
        let mut screen = String::new();
        for row in 0..=LAST_LINE {
            let line = format!("frame text line {row} ");
            screen.push_str(&format!("{line:.<100}\r\n"));
        }
        fire_session_data(&window.page, SESSION, &format!("{screen}\u{1b}[?25l"));
        window
            .page
            .evaluate("() => { document.documentElement.classList.add('no-motion'); }");
        let last = format!("frame text line {LAST_LINE}");
        poll(|| window.rows().iter().any(|row| row.starts_with(&last)))
            .timeout(8_000)
            .to_be(true);
        settle_sizes(&window.page);
        window
    }

    #[track_caller]
    fn wait_for_terminal(&self) {
        self.dialog().locator(".xterm-screen").wait_visible(10_000);
    }

    /// What lies over the terminal until the agent has said something.
    fn cover(&self) -> Locator {
        self.dialog().get_by_test_id("launch-overlay")
    }

    #[track_caller]
    fn show_agent(&self) {
        mark_first_output(&self.page, SESSION);
        expect(&self.cover()).to_have_count(0);
    }

    fn dialog(&self) -> Locator {
        self.page.get_by_test_id("task-detail-dialog")
    }

    /// The window around it. Its corners are round while it floats, and square when it fills the screen.
    fn frame(&self) -> Locator {
        frame_of(&self.page, &self.dialog())
    }

    /// What the app calls the window.
    #[track_caller]
    fn id(&self) -> String {
        let name = self.frame().get_attribute("data-testid");
        let id = name
            .as_deref()
            .and_then(|name| name.strip_prefix("window-frame-"));
        id.expect("the frame has the name of its window").to_owned()
    }

    fn button(&self) -> Locator {
        self.page.get_by_test_id("task-detail-maximize")
    }

    #[track_caller]
    fn grid(&self) -> Option<Grid> {
        self.page.read(
            "(id) => window.__kangenticTerminalGridRows(id)[0] ?? null",
            SESSION,
        )
    }

    /// The rows of the terminal as it holds them, the top one first.
    #[track_caller]
    fn rows(&self) -> Vec<String> {
        self.grid()
            .map(|grid| grid.viewport_rows)
            .unwrap_or_default()
    }

    /// Why each size since this time was told to the core.
    #[track_caller]
    fn reasons_of_sizes(&self, since: i64) -> Vec<String> {
        read_terminal_trace(&self.page, since, &["resize-request"])
            .iter()
            .map(|one| one.detail["origin"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// The core heard of the new size once, from the terminal that holds its frame.
    #[track_caller]
    fn expect_one_size(&self, since: i64) {
        assert_eq!(self.reasons_of_sizes(since), ["frame-hold"]);
    }
}

/// The window with this inside.
fn frame_of(page: &Page, inside: &Locator) -> Locator {
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having(inside)
}

#[track_caller]
fn expect_round(frame: &Locator) {
    expect(frame).to_have_class(pattern("rounded-lg", ""));
}

#[track_caller]
fn expect_square(frame: &Locator) {
    expect(frame).to_have_class(pattern("rounded-none", ""));
}

/// Waits until the terminal of the panel below the board is there. One that arrives later takes the focus, and then the keys go to it.
#[track_caller]
fn wait_for_panel(page: &Page) {
    page.locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);
}

/// Puts the second window beside the first one, so that the two are tiled.
#[track_caller]
fn tile(page: &Page) {
    page.evaluate(
        "() => {
          const store = window.__zustandStores.window.getState();
          const [first, second] = Object.keys(store.windows);
          store.dockIntoWindow(second, first, 'right');
        }",
    );
}
