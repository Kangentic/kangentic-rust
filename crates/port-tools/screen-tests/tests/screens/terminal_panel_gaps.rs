//! The terminal panel under the board, and the terminals of a task's window. Without these somebody can type to another agent than the one
//! they picked, lose the board behind a tall panel, or look at a terminal that stays covered.
use serde_json::{Value, json};

use crate::app::{fill, open_app, settle_frames, written_to_session};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page, unexpected_errors};
use crate::runner::File;
use crate::terminal::fire_session_data;

pub const FILE: File = File::free(&[
    (
        "with no saved height the first agent still gets a panel with a terminal in it",
        no_saved_height,
    ),
    (
        "a height saved on a tall screen covers a short board until the window changes, then takes half",
        height_of_a_taller_screen,
    ),
    (
        "a panel switched off in the settings is not there at start, and the board takes its place",
        panel_switched_off,
    ),
    (
        "a drag of the panel edge tells the program its new size once, and folding it sends no size of zero",
        drag_of_the_edge,
    ),
    (
        "a tab takes the keyboard to its terminal, and a double click opens its task",
        tab_and_its_task,
    ),
    (
        "a session that ends between the two clicks of a double click opens no empty window",
        session_ends_in_a_double_click,
    ),
    (
        "with one agent Ctrl+Tab leaves the keyboard where it is and sends it no Tab",
        ctrl_tab_with_one_agent,
    ),
    (
        "keys typed before the next terminal has drawn never reach the agent that was left",
        keys_before_the_terminal,
    ),
    (
        "the veil over a terminal lifts when reading its history fails, and the terminal has the keyboard",
        history_cannot_be_read,
    ),
    (
        "terminals go on drawing when the graphics card takes their contexts away",
        lost_graphics,
    ),
    (
        "the shell pane gives its new shell the keyboard, and a long folder leaves its buttons inside",
        shell_pane,
    ),
]);

/// Every read of what a terminal said before waits, until `window.__fail` lets it fail. Each one after that fails at once.
const HISTORY_FAILS: &str = "(() => {
  const waiting = [];
  let hasFailed = false;
  window.__reads = 0;
  window.__fail = () => {
    hasFailed = true;
    waiting.splice(0).forEach((fail) => fail());
  };
  window.electronAPI.sessions.getScrollback = () => new Promise((resolve, reject) => {
    window.__reads += 1;
    const fail = () => reject(new Error('The history could not be read'));
    if (hasFailed) fail();
    else waiting.push(fail);
  });
})();";

/// Keeps the WebGL contexts that the app asks for. To ask a canvas for one from here could make one.
const KEEP_CONTEXTS: &str = "(() => {
  window.__contexts = [];
  const original = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (...given) {
    const context = original.apply(this, given);
    if (context instanceof WebGL2RenderingContext && !window.__contexts.includes(context)) window.__contexts.push(context);
    return context;
  };
})();";

/// How many pixels of a picture are bright. It is read here and not fetched, which a content policy could forbid.
const COUNT_BRIGHT: &str = "async (data) => {
  const bytes = Uint8Array.from(atob(data), (letter) => letter.charCodeAt(0));
  const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
  const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext('2d');
  context.drawImage(bitmap, 0, 0);
  const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height).data;
  let bright = 0;
  for (let index = 0; index < pixels.length; index += 4) {
    if (pixels[index] > 128 && pixels[index + 1] > 128 && pixels[index + 2] > 128) bright += 1;
  }
  return bright;
}";

/// The app with some running agents. The seed says what else `options` can have. The script runs before the app does.
#[track_caller]
fn launch_with(size: Option<(u32, u32)>, options: &Value, script: Option<&str>) -> Page {
    let seed = fill(
        include_str!("seeds/terminal_panel_gaps.js"),
        &[("OPTIONS", &options.to_string())],
    );
    let how = Open {
        size,
        ..Open::default()
    };
    let scripts: Vec<&str> = std::iter::once(seed.as_str()).chain(script).collect();
    let page = open_app(&how, &scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

#[track_caller]
fn launch(size: Option<(u32, u32)>, options: &Value) -> Page {
    launch_with(size, options, None)
}

fn panel(page: &Page) -> Locator {
    page.get_by_test_id("terminal-panel-container")
}

fn pane(page: &Page) -> Locator {
    page.get_by_test_id("terminal-session-pane")
}

fn pane_of(page: &Page, number: u32) -> Locator {
    page.locator(&format!(
        r#"[data-testid="terminal-session-pane"][data-session-id="sess-{number}"]"#
    ))
}

fn tab(page: &Page, number: u32) -> Locator {
    page.locator(&format!(
        r#"[data-testid="terminal-session-tab"][data-session-id="sess-{number}"]"#
    ))
}

fn card(page: &Page, number: u32) -> Locator {
    page.locator(&format!(r#"[data-task-id="task-{number}"]"#))
}

/// A column goes down to the foot of the board.
fn column(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Executing"]"#)
}

#[track_caller]
fn height(element: &Locator) -> f64 {
    element.try_bounding_box().map_or(0.0, |area| area.height)
}

/// The board above the panel can still be used.
#[track_caller]
fn assert_board_is_there(page: &Page) {
    let board = height(&column(page));
    assert!(board > 100.0, "{board}");
}

/// The panel's terminal of this agent has the keyboard.
#[track_caller]
fn expect_typing_in(page: &Page, number: u32) {
    expect(&pane_of(page, number).locator(".xterm-helper-textarea")).to_be_focused();
}

#[track_caller]
fn expect_typed(page: &Page, session: &str, text: &str) {
    poll(|| written_to_session(page, session)).to_be(text);
}

/// Every size that the page has told a program, as columns and rows.
#[track_caller]
fn sizes(page: &Page) -> Vec<(u32, u32)> {
    page.read(
        "() => window.electronAPI.sessions.__resizeCalls.map((call) => [call.cols, call.rows])",
        (),
    )
}

/// How many sizes there are once no more come: two looks, a while apart, see the same.
#[track_caller]
fn settled_count(page: &Page) -> usize {
    let mut last = 0;
    poll(|| {
        let now = sizes(page).len();
        let is_settled = now > 0 && now == last;
        last = now;
        is_settled
    })
    .pauses(&[600])
    .to_be(true);
    last
}

fn no_saved_height() {
    let page = launch(None, &json!({ "agents": 1, "panelHeight": null }));
    expect(&pane(&page).locator(".xterm-screen")).to_be_visible();
    poll(|| height(&panel(&page))).until(|height| *height > 100.0);
    assert_board_is_there(&page);
}

/// Kept from 0.74.0: the saved height is compared with the window only when the window changes.
fn height_of_a_taller_screen() {
    let options = json!({ "agents": 1, "panelHeight": 900 });
    let page = launch(Some((1200, 600)), &options);
    expect(&pane(&page).locator(".xterm-screen")).to_be_visible();
    expect(&column(&page)).not().to_be_in_viewport();
    page.set_viewport_size(1200, 601);
    // Half of the place below the header is less than half of the window, and far more than the smallest height of a panel.
    poll(|| height(&panel(&page))).until(|height| *height > 200.0 && *height < 301.0);
    assert_board_is_there(&page);
}

fn panel_switched_off() {
    let options = json!({ "agents": 1, "panelVisible": false });
    let page = launch(Some((1200, 800)), &options);
    expect(&card(&page, 1)).to_be_visible();
    expect(&panel(&page)).to_have_count(0);
    expect(&page.get_by_test_id("terminal-session-tab")).to_have_count(0);
    // With an open panel below it the column would end far above the foot of the window.
    let foot = || {
        let area = column(&page).try_bounding_box();
        area.map_or(0.0, |area| area.bottom())
    };
    poll(foot).until(|foot| *foot > 700.0);
}

fn drag_of_the_edge() {
    let options = json!({ "agents": 1, "panelHeight": 200 });
    let page = launch(Some((1600, 1000)), &options);
    expect(&pane(&page).locator(".xterm-screen")).to_be_visible();
    let before = settled_count(&page);

    let handle = page.get_by_test_id("terminal-resize-handle").bounding_box();
    let x = handle.x + 300.0;
    page.mouse_move(x, handle.y + handle.height / 2.0);
    page.mouse_down();
    page.mouse_move_in(x, handle.y - 200.0, 25);
    // Let go in the same moment, the last piece of the drag would slide, and the terminal tell each size on the way.
    poll(|| height(&panel(&page))).until(|height| *height > 398.0);
    page.mouse_up();
    poll(|| sizes(&page).len()).until(|count| *count > before);
    let after_drag = settled_count(&page);
    assert_eq!(after_drag, before + 1, "{:?}", sizes(&page));

    page.get_by_role(&Role::named("button", "Collapse terminal panel"))
        .click();
    expect(&panel(&page)).to_have_attribute("data-collapsed", "true");
    expect(&pane(&page)).to_have_count(0);
    // Open again it tells its size once more. By then each size of the fold has gone out.
    page.get_by_role(&Role::named("button", "Expand terminal panel"))
        .click();
    poll(|| sizes(&page).len()).until(|count| *count > after_drag);
    let mut empty = sizes(&page);
    empty.retain(|(columns, rows)| *columns == 0 || *rows == 0);
    assert!(empty.is_empty(), "{empty:?}");
}

fn tab_and_its_task() {
    let page = launch(None, &json!({ "agents": 2 }));
    tab(&page, 2).click();
    expect_typing_in(&page, 2);
    page.type_text("two");
    expect_typed(&page, "sess-2", "two");
    assert_eq!(written_to_session(&page, "sess-1"), "");

    tab(&page, 1).dblclick();
    let dialog = page.get_by_test_id("task-detail-dialog");
    expect(&dialog).to_contain_text("Task number 1");
    expect(&dialog).to_have_count(1);
}

fn session_ends_in_a_double_click() {
    let page = launch(None, &json!({ "agents": 2 }));
    // The last tab goes, so that no other one moves under the pointer.
    let (x, y) = tab(&page, 2).bounding_box().middle();
    page.mouse_click(x, y);
    page.evaluate(
        "() => {
          const row = {
            id: 'sess-2', taskId: 'task-2', projectId: 'proj-panel', pid: 7002, status: 'running', shell: 'bash',
            cwd: '/mock/panel', startedAt: new Date().toISOString(), exitCode: null,
          };
          window.__mockFireRemoved(row.id, row, row.projectId);
        }",
    );
    expect(&tab(&page, 2)).to_have_count(0);
    // The second click of the double click, where the pointer still is.
    for (kind, buttons) in [("mousePressed", 1), ("mouseReleased", 0)] {
        let event = json!({
            "type": kind, "button": "left", "buttons": buttons, "x": x, "y": y, "clickCount": 2,
        });
        page.send("Input.dispatchMouseEvent", event);
    }

    // This looks before the next click, because a click outside of a window closes it.
    let windows = page.locator(r#"[data-testid^="window-frame-"]"#);
    settle_frames(&page, 4);
    expect(&windows).to_have_count(0);
    // A window does open here: the card of another task opens its own.
    card(&page, 1).click();
    expect(&windows).to_contain_texts(&["Task number 1"]);
    expect(&windows).to_have_count(1);
}

fn ctrl_tab_with_one_agent() {
    let page = launch(None, &json!({ "agents": 1 }));
    pane(&page).locator(".xterm-screen").click();
    expect_typing_in(&page, 1);
    page.press("Control+Tab");
    page.press("Control+Shift+Tab");
    page.type_text("still here");
    expect_typed(&page, "sess-1", "still here");
    expect_typing_in(&page, 1);
}

fn keys_before_the_terminal() {
    let page = launch(None, &json!({ "agents": 2 }));
    pane(&page).locator(".xterm-screen").click();
    expect_typing_in(&page, 1);
    page.evaluate(
        "() => {
          window.__mockScrollbackGate = { 'sess-2': new Promise((resolve) => { window.__release = resolve; }) };
        }",
    );
    page.press("Control+Tab");
    expect(&pane_of(&page, 2)).to_be_visible();
    page.type_text("early");
    page.evaluate("() => { window.__release(); }");
    expect_typing_in(&page, 2);
    page.type_text("late");
    poll(|| written_to_session(&page, "sess-2")).until(|written| written.ends_with("late"));
    assert_eq!(written_to_session(&page, "sess-1"), "");
}

fn history_cannot_be_read() {
    let page = launch_with(None, &json!({ "agents": 1 }), Some(HISTORY_FAILS));
    let veil = page.get_by_test_id("terminal-replay-veil");
    expect(&veil).to_be_visible();
    poll(|| page.read::<u32>("() => window.__reads", ())).until(|reads| *reads > 0);
    page.evaluate("() => { window.__fail(); }");
    expect(&veil).to_have_count(0);
    // Nobody has clicked: the terminal takes the keyboard by itself.
    expect_typing_in(&page, 1);
}

fn lost_graphics() {
    let page = launch_with(None, &json!({ "agents": 1 }), Some(KEEP_CONTEXTS));
    let screen = pane(&page).locator(".xterm-screen");
    expect(&screen).to_be_visible();
    // The ground is dark, so bright pixels are text.
    let bright = || -> u64 { page.read(COUNT_BRIGHT, screen.screenshot()) };
    let text = format!("{}\r\n", "M".repeat(40)).repeat(5);
    // What comes while the terminal still loads is dropped, so it is sent until it shows.
    poll(|| {
        fire_session_data(&page, "sess-1", &text);
        bright()
    })
    .until(|bright| *bright > 500);
    // An empty screen, also without a cursor.
    fire_session_data(&page, "sess-1", "\u{1b}[2J\u{1b}[3J\u{1b}[H\u{1b}[?25l");
    poll(bright).until(|bright| *bright < 50);

    let lost = screen.evaluate(
        "(element) => {
          const live = window.__contexts.filter((context) => context.canvas instanceof HTMLCanvasElement
            && element.contains(context.canvas) && !context.isContextLost());
          for (const context of live) context.getExtension('WEBGL_lose_context')?.loseContext();
          return live.length;
        }",
    );
    assert!(lost.as_u64() > Some(0), "{lost}");
    fire_session_data(&page, "sess-1", &text);
    // A new context draws it, or the rows of the page do. Text lights a part of the terminal, and a dead canvas can be white all over.
    let area = screen.bounding_box();
    let quarter = area.width * area.height / 4.0;
    poll(|| page.read::<f64>(COUNT_BRIGHT, screen.screenshot()))
        .timeout(10_000)
        .until(|bright| *bright > 500.0 && *bright < quarter);
    let errors = unexpected_errors();
    assert!(errors.is_empty(), "{errors:?}");
}

fn shell_pane() {
    let folder = format!(
        "/mock/panel/{}end",
        "a-folder-with-a-very-long-name/".repeat(12)
    );
    let options = json!({ "agents": 1, "folder": folder });
    let page = launch(Some((1200, 800)), &options);
    card(&page, 1).click();
    let shell = page.get_by_test_id("shell-pane");
    let toggle = page.get_by_test_id("shell-toggle");
    let session = || shell.get_attribute("data-session-id").unwrap_or_default();
    toggle.click();
    expect(&shell.locator(".xterm-screen")).to_be_visible();
    let first = session();

    // The name of the folder is cut, so both buttons stay inside.
    expect(&shell.get_by_test_id("shell-cwd")).to_contain_text("a-folder-with-a-very-long-name");
    let outer = shell.bounding_box();
    for name in ["Expand shell", "Open in new window"] {
        let button = shell.get_by_role(&Role::named("button", name));
        expect(&button).to_be_visible();
        let button = button.bounding_box();
        assert!(
            button.right() <= outer.right() + 1.0,
            "{name}: {button:?} in {outer:?}"
        );
    }

    // The shell that comes after an exit takes the keys, and the old one gets none.
    let input = shell.locator(".xterm-helper-textarea");
    expect(&input).to_be_focused();
    page.type_text("exit");
    expect_typed(&page, &first, "exit");
    page.evaluate_with("(shell) => { window.__mockShellExit(shell); }", &first);
    expect(&shell).to_have_count(0);
    toggle.click();
    expect(&shell)
        .not()
        .to_have_attribute("data-session-id", first.as_str());
    let second = session();
    expect(&input).to_be_focused();
    page.type_text("pwd");
    expect_typed(&page, &second, "pwd");
    assert_eq!(written_to_session(&page, &first), "exit");
}
