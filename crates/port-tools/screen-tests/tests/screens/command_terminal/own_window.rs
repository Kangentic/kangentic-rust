//! The panel in a window of its own. It is never in the app at the same time: every way to open it brings that window to the front, and
//! when the window closes, the panel comes back to the app as long as a terminal runs. The window is a page of its own, which the core
//! tells whose panel it is.
use serde_json::{Value, json};

use super::common::{App, Setup, terminal};
use super::panels::{LATE, NEVER_STARTS, expect_toast, part, press_button, script};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find};
use crate::steps::set_timeout;
use crate::values::assert_matches;

const PROJECT: &str = "proj-detached";
const NAME: &str = "Detached Project";
/// The terminal that runs already.
const LIVE: &str = "sess-detached-live";
/// What a page may take after its start until it shows something.
const BOOT: u64 = 15_000;

fn without_terminal() -> Setup {
    Setup::of(PROJECT, NAME)
}

fn with_terminal() -> Setup {
    Setup {
        terminals: vec![terminal(LIVE, "slot-1")],
        ..without_terminal()
    }
}

/// The window with the panel of a project.
#[track_caller]
fn load_window_of(project: &str, mut setup: Setup) -> App {
    setup.size = (1280, 800);
    setup.after.push(script(
        "([projectId, projectName]) => {
          window.electronAPI.popOut.descriptor = { kind: 'command-terminal', params: { projectId, projectName } };
        }",
        &json!([project, NAME]),
    ));
    setup.load()
}

#[track_caller]
fn load_window(setup: Setup) -> App {
    load_window_of(PROJECT, setup)
}

/// How often the page asked for a new terminal, in whatever project.
#[track_caller]
fn starts(app: &App) -> usize {
    app.page
        .read("() => (window.__mockSpawnTransientCalls ?? []).length", ())
}

/// What the page asked the core about windows, such as `open` or `focus`.
#[track_caller]
fn asked_windows(app: &App, what: &str) -> Vec<Value> {
    app.page.read(
        "(what) => JSON.parse(JSON.stringify(window.__mockPopOut.getCalls().filter((call) => call.type === what)))",
        what,
    )
}

/// The first terminal is this one. One claim.
#[track_caller]
fn expect_in_slot_one(app: &App, session: &str) {
    poll(|| app.sessions_by_slot(PROJECT)["slot-1"].clone()).to_be(session);
}

/// Opens the panel in the app with a new terminal, which the page knows then. Four claims.
#[track_caller]
fn open_one(app: &App) {
    app.open_with(1);
    poll(|| app.terminals_of(PROJECT).len()).to_be(1);
}

pub fn opens_its_own_window() {
    let app = without_terminal().launch();
    open_one(&app);
    part(&app, "panel-pop-out").click();
    expect(&part(&app, "layer")).timeout(3_000).to_have_count(0);
    let wanted = json!({
        "type": "open",
        "kind": "command-terminal",
        "params": { "projectId": PROJECT, "projectName": NAME },
    });
    assert!(asked_windows(&app, "open").contains(&wanted));
}

/// The core keeps the slot of a terminal that is starting. A window opened then would neither find that terminal nor get its slot.
pub fn no_window_while_starting() {
    let app = Setup {
        after: vec![NEVER_STARTS.to_owned()],
        ..without_terminal()
    }
    .launch();
    app.open_with(1);
    let button = part(&app, "panel-pop-out");
    expect(&button).to_be_disabled();
    expect(&button).to_have_accessible_description("Wait for the terminals to start.");
    button.click_with(Click {
        force: true,
        ..Click::default()
    });
    assert_eq!(asked_windows(&app, "open"), Vec::<Value>::new());
}

pub fn own_window_comes_forward() {
    let app = with_terminal().launch();
    app.fire_other_windows(&[&format!("command-terminal:{PROJECT}")]);
    app.toggle();
    press_button(&app);
    poll(|| asked_windows(&app, "focus").len())
        .timeout(3_000)
        .to_be(2);
    assert_matches(
        &asked_windows(&app, "focus")[0],
        &json!({ "kind": "command-terminal", "params": { "projectId": PROJECT } }),
    );
    expect(&part(&app, "layer")).to_have_count(0);
    assert_eq!(starts(&app), 0);
}

pub fn own_window_closes() {
    let app = with_terminal().launch();
    app.fire_other_windows(&[&format!("command-terminal:{PROJECT}")]);
    app.fire_other_windows(&[]);
    app.expect_windows(1);
    expect_in_slot_one(&app, LIVE);
    assert_eq!(starts(&app), 0);
}

pub fn own_window_shows_its_terminal() {
    set_timeout(30_000);
    let app = load_window(with_terminal());
    expect(&part(&app, "detached"))
        .timeout(BOOT)
        .to_be_visible();
    app.expect_windows(1);
    expect_in_slot_one(&app, LIVE);
    assert_eq!(starts(&app), 0);
    let rail = part(&app, "rail");
    expect(&rail).to_be_visible();
    // The system moves and closes this window, so the frame of the panel is not there.
    expect(&app.panel()).to_have_count(0);
    expect(&app.page.get_by_test_id("command-window-backdrop")).to_have_count(0);
    let title = format!("Command Terminal - {NAME}");
    expect(&app.page.get_by_text(title)).to_be_visible();
    // It asks the core for the output of that terminal itself.
    let seen = || {
        app.page
            .evaluate("() => window.electronAPI.sessions.__setFocusedCalls.at(-1) ?? null")
    };
    poll(seen).to_be(json!([LIVE]));

    // Its rail has the one button for one more terminal, as in the app.
    let add = rail.get_by_test_id("command-terminal-new");
    expect(&add).to_be_visible();
    expect(&part(&app, "new")).to_have_count(1);
    app.add_terminal(2);
}

pub fn own_window_with_nothing_running() {
    let app = load_window(without_terminal());
    let start = part(&app, "start-new");
    expect(&start).timeout(BOOT).to_be_visible();
    settle_frames(&app.page, LATE);
    assert_eq!(starts(&app), 0);

    start.click();
    app.expect_windows(1);
    assert_eq!(starts(&app), 1);
}

/// While the core still brings back the terminals of the last time, a new one could take the slot of one that is about to come.
pub fn own_window_waits_for_the_restore() {
    let app = load_window(Setup {
        is_restore_held: true,
        ..without_terminal()
    });
    let loading = part(&app, "window-loading");
    expect(&loading).timeout(BOOT).to_be_visible();
    // The sign itself comes a little later, so that a short wait shows none.
    expect(&loading.locator("svg.animate-spin")).to_be_visible();
    settle_frames(&app.page, LATE);
    expect(&loading).to_be_visible();
    expect(&part(&app, "detached")).to_have_count(0);
    app.expect_windows(0);
    assert_eq!(starts(&app), 0);

    app.run_unseen(PROJECT, "restored-detached", "slot-1");
    app.release_restore();
    expect(&app.windows()).timeout(10_000).to_have_count(1);
    expect_in_slot_one(&app, "restored-detached");
    assert_eq!(starts(&app), 0);
}

pub fn own_window_without_a_terminal() {
    let app = load_window(with_terminal());
    expect(&app.windows()).timeout(BOOT).to_have_count(1);
    app.page
        .get_by_test_id("command-bar-terminate-button")
        .click();
    let asked = || -> Vec<String> {
        app.page
            .read("() => window.__mockWindowControls.getCalls()", ())
    };
    poll(asked).until(|calls| calls.iter().any(|call| call == "close"));
}

/// The window says this in place of the panel, and starts nothing. Three claims.
#[track_caller]
fn expect_only_words(app: &App, name: &str, words: &str) {
    expect(&part(app, name)).timeout(10_000).to_have_text(words);
    expect(&part(app, "detached")).to_have_count(0);
    settle_frames(&app.page, LATE);
    assert_eq!(starts(app), 0);
}

pub fn own_window_without_its_project() {
    let app = load_window_of("proj-removed-since", without_terminal());
    expect_only_words(
        &app,
        "window-missing",
        "This project is no longer in Kangentic.",
    );
}

/// The window cannot read something that it needs. With the panel there all the same, it would offer a new conversation although
/// terminals may run that it does not know.
#[track_caller]
fn cannot_read(failure: &str) {
    let app = load_window(Setup {
        after: vec![failure.to_owned()],
        ..without_terminal()
    });
    expect_only_words(
        &app,
        "window-failed",
        "Couldn't load the terminals for this window.",
    );
}

pub fn own_window_without_the_projects() {
    cannot_read(
        "window.electronAPI.projects.list = () => Promise.reject(new Error('projects unavailable'));",
    );
}

pub fn own_window_without_the_config() {
    cannot_read(
        "window.electronAPI.config.get = () => Promise.reject(new Error('config unavailable'));",
    );
}

pub fn own_window_without_the_agents() {
    cannot_read("window.__mockAgentListRejects = true;");
}

pub fn own_window_without_the_sessions() {
    cannot_read(
        "window.electronAPI.sessions.list = () => Promise.reject(new Error('sessions unavailable'));",
    );
}

/// The button hides the panel before the core answers. Without the window, the terminal would go on with nothing that shows it.
#[track_caller]
fn comes_back_without_its_window(refuse: &str) {
    // It starts a terminal, which takes a while on a busy computer.
    set_timeout(45_000);
    let app = without_terminal().launch();
    open_one(&app);
    let before = starts(&app);
    app.page.evaluate(refuse);

    part(&app, "panel-pop-out").click();
    expect_toast(
        &app,
        "Couldn't open the window",
        "The terminals are back in the panel.",
    );
    expect(&app.panel()).to_be_visible();
    app.expect_windows(1);
    settle_frames(&app.page, LATE);
    assert_eq!(starts(&app), before);
}

pub fn own_window_is_refused() {
    comes_back_without_its_window("() => { window.__mockPopOut.setOpenResult(false); }");
}

pub fn own_window_fails() {
    comes_back_without_its_window(
        "() => {
          window.electronAPI.popOut.open = () => Promise.reject(new Error('no window could be created'));
        }",
    );
}
