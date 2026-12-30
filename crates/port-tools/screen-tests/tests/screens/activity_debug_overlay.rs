//! The Activity Engine Debugger, the panel that a setting for developers turns on. It asks the core every two seconds, so between two
//! answers it can keep a session that ended or one of another project, lose its shortcut to a terminal, or stay outside of the window.
use serde_json::json;

use crate::app::{WINDOW, fill, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::{Setup, launch_with_transient, open_transient, usual_window};

pub const FILE: File = File::free(&[
    (
        "a session that ends while the panel asks for it leaves the panel, and its late answer does not bring it back",
        late_answer,
    ),
    (
        "after a switch of the project the panel has none of the old rows, and with no session it is gone",
        another_project,
    ),
    (
        "a setting of the project does not turn the panel on",
        setting_of_the_project,
    ),
    (
        "sessions the core knows nothing of are named, and Resync asks for the list again",
        resync,
    ),
    (
        "the shortcut works while a Command Terminal has the keyboard, and a terminal just started has its row",
        in_a_terminal,
    ),
    (
        "a panel left outside a smaller window comes back into it when it is turned off and on",
        smaller_window,
    ),
]);

const FIRST_PROJECT: &str = "proj-overlay-first";
const SECOND_PROJECT: &str = "proj-overlay-second";
/// Turns the panel on and off.
const SHORTCUT: &str = "Control+Alt+Shift+D";
/// A function of the page: what the core says of a session, by its id.
const SNAPSHOT_OF: &str = include_str!("seeds/activity_debug_overlay_snapshot.js");

/// The stand-in core says that this is Windows. The terminal asks the browser itself, and on Linux one with the keyboard keeps the
/// shortcut for its agent. So the browser says the same as the core, on every computer.
const SAY_WINDOWS: &str = "Object.defineProperty(navigator, 'platform', { get: () => 'Win32' });";

/// Where the setting that shows the panel is on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    App,
    ProjectOnly,
}

/// Two projects: two running sessions in the first, which is open, and one in the second.
#[track_caller]
fn open(on: On) -> Page {
    let is_on = (on == On::App).to_string();
    let is_on_in_project = (on == On::ProjectOnly).to_string();
    let seed = fill(
        include_str!("seeds/activity_debug_overlay.js"),
        &[
            ("SNAPSHOT_OF", SNAPSHOT_OF.trim_end()),
            ("IS_ON", &is_on),
            ("IS_ON_IN_PROJECT", &is_on_in_project),
        ],
    );
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[SAY_WINDOWS, &seed]);
    page.locator(r#"[data-task-id="task-one"]"#)
        .wait_visible(15_000);
    page
}

fn overlay(page: &Page) -> Locator {
    page.get_by_test_id("activity-debug-overlay")
}

/// Tells the page that a session has ended.
#[track_caller]
fn end_session(page: &Page, session: &str, project: &str) {
    page.evaluate_with(
        "([session, project]) => { window.__mockFireExit(session, 0, project, false); }",
        [session, project],
    );
}

fn late_answer() {
    let page = open(On::App);
    let overlay = overlay(&page);
    expect(&overlay).to_contain_text("Task one");
    expect(&overlay).to_contain_text("Task two");

    // The next round has asked for the first session when that one ends.
    page.evaluate("() => { window.__holdStats = true; }");
    poll(|| page.read::<u64>("() => window.__heldStats", ()))
        .timeout(8_000)
        .until(|held| *held > 0);
    page.evaluate_with(
        "(project) => {
          window.__holdStats = false;
          window.__mockFireExit('one-session', 0, project, false);
        }",
        FIRST_PROJECT,
    );
    expect(&overlay).not().to_contain_text("Task one");
    page.evaluate("() => { window.__answerStats(); }");
    settle_frames(&page, 2);

    // Read once, because the next round would take a wrong row away again. A row without a title has the start of the session's id.
    let shown = overlay.inner_text();
    assert!(shown.contains("Task two"), "it shows {shown}");
    assert!(!shown.contains("one-sess"), "it shows {shown}");
}

fn another_project() {
    let page = open(On::App);
    let overlay = overlay(&page);
    expect(&overlay).to_contain_text("Task one");

    page.get_by_test_id(&format!("project-row-{SECOND_PROJECT}"))
        .click();
    expect(&overlay).to_contain_text("Task other");
    expect(&overlay).not().to_contain_text("Task one");
    expect(&overlay).not().to_contain_text("Task two");

    // The last session of this project ends, and nothing is left to show.
    end_session(&page, "other-session", SECOND_PROJECT);
    expect(&overlay).to_have_count(0);
}

fn setting_of_the_project() {
    let page = open(On::ProjectOnly);
    // The setting of the project has arrived, and the one of the app is still off.
    let settings = || {
        page.evaluate(
            "() => {
              const { config, globalConfig } = window.__zustandStores.config.getState();
              return [config.developer?.activityDebugOverlay, globalConfig.developer?.activityDebugOverlay];
            }",
        )
    };
    poll(settings).to_be(json!([true, false]));
    settle_frames(&page, 2);
    expect(&overlay(&page)).to_have_count(0);
    // The shortcut reads the setting of the app as off, so it turns the panel on.
    page.press(SHORTCUT);
    expect(&overlay(&page)).to_be_visible();
}

fn resync() {
    let page = open(On::App);
    let overlay = overlay(&page);
    expect(&overlay).to_contain_text("Task one");
    page.evaluate("() => { window.__stats = {}; }");
    expect(&overlay)
        .timeout(8_000)
        .to_contain_text("Activity engine has no state for 2 sessions");
    expect(&overlay).to_contain_text("Task one");

    // The list of the core has one session less, and nothing told the page.
    page.evaluate(
        "() => {
          const { sessions } = window.electronAPI;
          const list = sessions.list.bind(sessions);
          sessions.list = async () => (await list()).filter((session) => session.id !== 'one-session');
        }",
    );
    overlay
        .get_by_role(&Role::named("button", "Resync"))
        .click();
    expect(&overlay)
        .timeout(8_000)
        .to_contain_text("Activity engine has no state for 1 session ");
    expect(&overlay).not().to_contain_text("Task one");
}

fn in_a_terminal() {
    let session = "session-overlay-terminal";
    let setup = Setup {
        before_load: Some(SAY_WINDOWS),
        ..Setup::new(FIRST_PROJECT, "Overlay First", session)
    };
    let page = launch_with_transient(&usual_window(), &setup);
    page.evaluate_with(
        &format!(
            "(session) => {{
              const snapshotOf = {};
              const snapshot = snapshotOf(session);
              window.electronAPI.sessions.getActivityStats = async () => snapshot;
            }}",
            SNAPSHOT_OF.trim_end()
        ),
        session,
    );
    let terminal = open_transient(&page, session);
    let keyboard = terminal.locator(".xterm-helper-textarea").first();
    keyboard.focus();
    expect(&keyboard).to_be_focused();

    page.press(SHORTCUT);
    // The core has not sent the list of its sessions again, so the row comes from the start itself.
    expect(&overlay(&page)).to_contain_text("Command Terminal");

    expect(&keyboard).to_be_focused();
    page.press(SHORTCUT);
    expect(&overlay(&page)).to_have_count(0);
}

fn smaller_window() {
    let page = open(On::App);
    let overlay = overlay(&page);
    expect(&overlay).to_contain_text("Task one");
    let start = overlay
        .get_by_text("Activity Engine Debugger")
        .bounding_box();
    page.mouse_move(start.x + 5.0, start.y + 5.0);
    page.mouse_down();
    page.mouse_move_in(1900.0, 1060.0, 5);
    page.mouse_up();
    let is_inside = || {
        overlay.evaluate(
            "(panel) => {
              const box = panel.getBoundingClientRect();
              return box.left >= 0 && box.top >= 0
                && box.right <= window.innerWidth + 1 && box.bottom <= window.innerHeight + 1;
            }",
        )
    };
    assert_eq!(is_inside(), true, "the drag put it outside of the window");

    page.set_viewport_size(964, 700);
    assert_eq!(is_inside(), false, "the smaller window still has all of it");

    page.press(SHORTCUT);
    expect(&overlay).to_have_count(0);
    page.press(SHORTCUT);
    // It comes back into the window when its rows are there and it has its full width.
    expect(&overlay).to_contain_text("Task two");
    poll(is_inside).to_be(true);
}
