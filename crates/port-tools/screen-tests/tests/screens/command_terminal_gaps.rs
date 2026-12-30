//! The Command Terminal panel: hiding it, its terminals' headers and names, its size and the keys that open it. Without these a person can
//! lose a running conversation from sight, lose a typed name, or be left with a button pushed out of a narrow header.
use serde_json::json;

use super::command_terminal_rail::launch_project;
use crate::app::{WINDOW, written_to_session};
use crate::expect::{expect, poll};
use crate::layout_change::expect_no_frame_hold;
use crate::locator::{Area, Click, Find, Locator, Role};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::fire_session_data;

pub const FILE: File = File::free(&[
    (
        "a drag that leaves the panel and a hide end no terminal, and what printed while hidden is there",
        hiding_ends_nothing,
    ),
    (
        "stopping the expanded terminal brings the others back, side by side",
        stopping_the_expanded,
    ),
    (
        "a narrow header keeps Stop, a long name, the pencil and the menu inside, with the folded actions in the menu",
        narrow_header,
    ),
    (
        "a pasted name is cut at 64 characters, spaces give the number back, and Japanese is kept",
        pasted_names,
    ),
    (
        "a double click on the header maximizes and restores the panel, and on its button does no third turn",
        double_click_on_the_header,
    ),
    (
        "on macOS Cmd+Shift+P and Cmd+Shift+M work the panel, and Ctrl leaves it alone",
        keys_on_a_mac,
    ),
    (
        "the shortcut pressed twice at once never leaves two panels",
        pressed_twice,
    ),
    (
        "an agent that never draws again is not left behind its old picture",
        silent_agent,
    ),
]);

struct App {
    page: Page,
    panel: Locator,
    windows: Locator,
    /// What takes the keys of each terminal.
    keyboards: Locator,
    maximize: Locator,
}

impl App {
    #[track_caller]
    fn launch(size: Option<(u32, u32)>, scripts: &[&str]) -> Self {
        let how = Open {
            switches: TERMINAL_TEXT,
            size,
            ..Open::default()
        };
        let page = launch_project(&how, scripts);
        let windows = page.get_by_test_id("command-terminal-window");
        Self {
            panel: page.get_by_test_id("command-terminal-panel"),
            keyboards: windows.locator(".xterm-helper-textarea"),
            maximize: page.get_by_test_id("command-terminal-panel-maximize"),
            windows,
            page,
        }
    }

    /// Opens the panel from the toolbar, with this many terminals running in it. Gives back their sessions.
    #[track_caller]
    fn open_panel(&self, count: usize) -> Vec<String> {
        self.page.get_by_test_id("board-command-terminal").click();
        self.page
            .get_by_test_id("command-terminal-start-new")
            .click();
        expect(&self.windows).to_have_count(1);
        for opened in 2..=count {
            self.page.get_by_test_id("command-terminal-new").click();
            expect(&self.windows).to_have_count(opened);
        }
        poll(|| self.sessions().len()).to_be(count);
        let sessions = self.sessions();
        for session in &sessions {
            self.show_agent(session);
        }
        expect(&self.keyboards).to_have_count(count);
        sessions
    }

    #[track_caller]
    fn sessions(&self) -> Vec<String> {
        self.page.read(
            "async () => (await window.electronAPI.sessions.list())
              .filter((session) => session.transient).map((session) => session.id)",
            (),
        )
    }

    /// The core says that the agent of this session is on screen.
    #[track_caller]
    fn show_agent(&self, session: &str) {
        self.page.evaluate_with(
            "(session) => { window.__mockFireFirstOutput(session); }",
            session,
        );
    }

    #[track_caller]
    fn expect_written(&self, session: &str, text: &str) {
        poll(|| written_to_session(&self.page, session)).to_be(text);
    }
}

fn hiding_ends_nothing() {
    let app = App::launch(None, &[]);
    let page = &app.page;
    page.evaluate(
        "() => {
          window.__history = '';
          window.__killed = [];
          const sessions = window.electronAPI.sessions;
          sessions.getScrollback = () => Promise.resolve(window.__history);
          const kill = sessions.killTransient;
          sessions.killTransient = (session, options) => {
            window.__killed.push(session);
            return kill(session, options);
          };
        }",
    );
    let sessions = app.open_panel(1);
    let session = &sessions[0];

    // A press inside the panel that is let go on the dimmed board keeps the panel.
    let inside = app.windows.locator(".xterm-screen").bounding_box();
    let outside = page
        .get_by_test_id("command-window-backdrop")
        .bounding_box();
    page.mouse_move(inside.x + 40.0, inside.y + 40.0);
    page.mouse_down();
    page.mouse_move_in(outside.x + 8.0, outside.y + 8.0, 10);
    page.mouse_up();
    app.keyboards.focus();
    page.type_text("still");
    app.expect_written(session, "still");
    expect(&app.panel).to_be_visible();

    // What came while the panel was hidden is drawn when it is back.
    page.get_by_test_id("command-terminal-panel-hide").click();
    expect(&app.panel).to_have_count(0);
    let printed = "printed-out-of-sight\r\n";
    page.evaluate_with("(text) => { window.__history = text; }", printed);
    fire_session_data(page, session, printed);
    page.get_by_test_id("board-command-terminal").click();
    expect(&app.windows.locator(".xterm-rows")).to_contain_text("printed-out-of-sight");
    assert_eq!(app.sessions(), sessions);
    assert_eq!(page.evaluate("() => window.__killed"), json!([]));
}

fn stopping_the_expanded() {
    let app = App::launch(Some(WINDOW), &[]);
    app.open_panel(3);
    let first = app.windows.first();
    let expand = first.get_by_test_id("command-bar-expand");
    expand.click();
    expect(&expand).to_have_accessible_name("Restore the grid");

    first.get_by_test_id("command-bar-terminate-button").click();
    expect(&app.windows).to_have_count(2);
    expect(&app.windows.nth(0)).to_be_visible();
    expect(&app.windows.nth(1)).to_be_visible();
    let are_side_by_side = || {
        let areas = [0, 1].map(|place| app.windows.nth(place).try_bounding_box());
        let [Some(one), Some(other)] = areas else {
            return false;
        };
        let (left, right) = if one.x < other.x {
            (one, other)
        } else {
            (other, one)
        };
        left.right() <= right.x + 1.0
    };
    poll(are_side_by_side).to_be(true);
}

fn narrow_header() {
    let app = App::launch(Some((1400, 900)), &[]);
    app.open_panel(4);
    let tile = app.windows.first();
    let header = tile.get_by_test_id("command-bar-header");
    let field = tile.get_by_test_id("command-bar-name-field");
    let label = tile.get_by_test_id("command-bar-label");
    let menu = tile.get_by_role(&Role::named("button", "Actions"));
    tile.get_by_test_id("command-bar-rename").click();
    field.fill("A very long terminal name that goes on and on past any header ok");
    field.press("Enter");
    expect(&label).to_contain_text("A very long terminal name");

    let controls = [
        ("Stop", tile.get_by_test_id("command-bar-terminate-button")),
        ("name", label),
        ("pencil", tile.get_by_test_id("command-bar-rename")),
        ("menu", menu.clone()),
        ("expand", tile.get_by_test_id("command-bar-expand")),
    ];
    let is_inside = |area: Area, header: Area| {
        area.width >= 8.0 && area.x >= header.x - 1.0 && area.right() <= header.right() + 1.0
    };
    let left_out = || -> Vec<&str> {
        let Some(header) = header.try_bounding_box() else {
            return vec!["header"];
        };
        controls
            .iter()
            .filter(|(_, control)| {
                !control
                    .try_bounding_box()
                    .is_some_and(|area| is_inside(area, header))
            })
            .map(|(name, _)| *name)
            .collect()
    };
    poll(left_out).to_be([""; 0]);

    menu.click();
    for item in ["open-folder", "commands", "toggle-changes", "stop"] {
        let item = format!("command-bar-kebab-{item}");
        expect(&app.page.get_by_test_id(&item)).to_be_visible();
    }
}

fn pasted_names() {
    let app = App::launch(None, &[]);
    app.open_panel(1);
    let page = &app.page;
    let label = page.get_by_test_id("command-bar-label");
    let field = page.get_by_test_id("command-bar-name-field");
    let rename = |name: &str| {
        page.get_by_test_id("command-bar-rename").click();
        expect(&field).to_be_focused();
        // It goes in as a paste does, so that the field's own limit cuts it.
        page.press("Control+A");
        page.insert_text(name);
        page.press("Enter");
        expect(&field).to_have_count(0);
    };

    rename(&"abcdefgh".repeat(10));
    expect(&label).to_have_text("abcdefgh".repeat(8));
    rename("     ");
    expect(&label).to_have_text("Command Terminal 1");
    rename("テスト用の端末");
    expect(&label).to_have_text("テスト用の端末");
}

fn double_click_on_the_header() {
    let app = App::launch(None, &[]);
    let sessions = app.open_panel(1);
    let header = app.page.get_by_test_id("command-terminal-panel-header");
    app.keyboards.focus();

    for button in ["Restore panel", "Maximize panel"] {
        header.click_with(Click {
            count: 2,
            position: Some((80.0, 8.0)),
            ..Click::default()
        });
        expect(&app.maximize).to_have_accessible_name(button);
        expect(&app.keyboards).to_be_focused();
    }

    // The button moves as the panel grows, so it gets the double click where it is, without the two clicks. A header that heard it
    // would change the size.
    app.maximize.dispatch_event("dblclick", &json!({}));
    app.page.type_text("x");
    app.expect_written(&sessions[0], "x");
    expect(&app.maximize).to_have_accessible_name("Maximize panel");
}

fn keys_on_a_mac() {
    let app = App::launch(None, &["window.__mockPlatform = 'darwin';"]);
    let page = &app.page;
    page.press("Meta+Shift+P");
    expect(&app.panel).to_be_visible();
    page.get_by_test_id("command-terminal-start-new").click();
    expect(&app.keyboards).to_be_attached();
    app.keyboards.focus();

    page.press("Meta+Shift+M");
    expect(&app.maximize).to_have_accessible_name("Restore panel");
    let sessions = app.sessions();
    app.show_agent(&sessions[0]);
    // Ctrl belongs to the program in the terminal here. A terminal has no byte for these keys, so only the letter after them goes there.
    page.press("Control+Shift+P");
    page.type_text("a");
    app.expect_written(&sessions[0], "a");
    page.press("Meta+Shift+M");
    expect(&app.maximize).to_have_accessible_name("Maximize panel");
    expect(&app.panel).to_be_visible();
    page.press("Meta+Shift+P");
    expect(&app.panel).to_have_count(0);
}

fn pressed_twice() {
    let app = App::launch(None, &[]);
    app.page.evaluate(
        "() => {
          for (let press = 0; press < 2; press += 1) {
            document.body.dispatchEvent(new KeyboardEvent('keydown', {
              key: 'P', code: 'KeyP', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true,
            }));
          }
        }",
    );
    expect(&app.panel).to_have_count(1);
    expect(&app.page.get_by_test_id("command-window-backdrop")).to_have_count(1);
    app.page.press("Control+Shift+P");
    expect(&app.panel).to_have_count(0);
}

fn silent_agent() {
    let app = App::launch(Some(WINDOW), &[]);
    let sessions = app.open_panel(2);
    fire_session_data(&app.page, &sessions[0], "a picture from before\r\n");
    // A terminal that gets another size keeps its old picture until its agent has drawn anew. This counts the looks that found one.
    app.page.evaluate(
        "() => {
          window.__held = 0;
          new MutationObserver(() => {
            if (document.querySelector('[data-terminal-frame-hold]')) window.__held += 1;
          }).observe(document.body, { subtree: true, childList: true, attributes: true });
        }",
    );

    app.windows
        .first()
        .get_by_test_id("command-bar-expand")
        .click();
    poll(|| app.page.read::<u32>("() => window.__held", ())).until(|held| *held > 0);
    expect_no_frame_hold(&app.page, 5_000);
}
