//! What a frame tells the page that hosts it: that it is ready, where its focus is, and an Escape that the app has no use for.
//!
//! The host cannot hear a key itself while the focus lies in the frame. So a frame that keeps an Escape for nothing leaves a visitor in a
//! dialog that does not close, and one that passes on too many closes the dialog under an open menu.
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, READY};
use crate::locator::{Find, Locator, Role};
use crate::runner::File;
use crate::scenes::{scene, text};
use crate::steps::pause;

pub const FILE: File = File::free(&[
    (
        "the ready message carries the focus rect of a dialog scene, and null for a scene without one",
        ready_message,
    ),
    (
        "Escape posts an escape message when the app has nothing of its own to close",
        nothing_to_close,
    ),
    (
        "Escape posts nothing while a plain text field is focused, with no dialog or window involved",
        text_field,
    ),
    (
        "Escape posts nothing while the app owns it, and the app closes its own surface",
        dialog_and_window,
    ),
    (
        "Escape in a task window terminal under the pointer closes the window, then the next one posts",
        terminal_under_the_pointer,
    ),
    (
        "Escape with a terminal find bar open closes the bar, keeps the window, and posts nothing",
        find_bar,
    ),
    (
        "Escape in a Command Terminal posts, since the desktop never closes that window on Escape",
        command_terminal,
    ),
    (
        "Escape in a Command Terminal still posts when a header control holds focus, not the terminal",
        header_of_a_command_terminal,
    ),
    (
        "Escape in a Command Terminal under the pointer still posts and leaves the window open",
        command_terminal_under_the_pointer,
    ),
    (
        "Escape in the bottom panel terminal posts even with a task window open",
        bottom_panel,
    ),
    (
        "an open tip takes the first Escape, in a task window and in the bare app, and the next one goes on",
        open_tip,
    ),
    (
        "a parked task window does not hold Escape once it is closed",
        parked_window,
    ),
    (
        "an Escape a script dispatches never reaches the host",
        escape_of_a_script,
    ),
])
.lasting(Duration::from_secs(30));

const KEYS_OF_A_TERMINAL: &str = ".xterm-helper-textarea";
const KEYS_OF_THE_WINDOW: &str = "[data-testid^=\"window-frame-\"] .xterm-helper-textarea";
const KEYS_OF_THE_PANEL: &str = "[data-testid=\"terminal-session-pane\"] .xterm-helper-textarea";

/// A page that hosts this scene, with the frame ready.
#[track_caller]
fn hosting(scene: &str) -> Demo {
    let demo = Demo::open();
    demo.host_ready(scene);
    demo
}

fn escapes(demo: &Demo) -> usize {
    demo.host_messages("kangentic-demo-escape").len()
}

/// Presses it as a visitor does, so the browser decides which page gets it.
#[track_caller]
fn escape(demo: &Demo) {
    demo.page.press("Escape");
}

#[track_caller]
fn host_gets_it(demo: &Demo) {
    poll(|| escapes(demo)).until(|count| *count > 0);
}

#[track_caller]
fn host_gets_nothing(demo: &Demo) {
    assert_eq!(escapes(demo), 0, "the host got the Escape of the app");
}

/// Focuses an element in the frame, and waits until the browser sends its keys there. That takes a moment in a frame of another site,
/// and an Escape before it would go to the host.
#[track_caller]
fn focus_in_frame(element: &Locator) {
    element.focus();
    poll(|| {
        element.evaluate("(element) => document.hasFocus() && document.activeElement === element")
    })
    .to_be(true);
}

/// A terminal takes the focus once, when its text arrives. Before that it would take it away from whatever a test focuses.
#[track_caller]
fn wait_for_arrival(terminal: &Locator) {
    poll(|| terminal.evaluate("(element) => document.activeElement === element"))
        .timeout(READY)
        .to_be(true);
}

/// Rests the mouse on a terminal, and asks the element that the terminal itself asks.
#[track_caller]
fn point_at(demo: &Demo, terminal: &Locator) {
    let area = terminal.bounding_box();
    demo.page
        .mouse_move(area.x + area.width / 2.0, area.y + area.height / 2.0);
    poll(|| terminal.evaluate("(element) => element.parentElement?.matches(':hover') ?? false"))
        .to_be(true);
}

#[track_caller]
fn frame_has_the_focus(demo: &Demo) {
    let root = demo.hosted().locator("html");
    poll(|| root.evaluate("() => document.hasFocus()")).to_be(true);
}

/// Nothing is open that would keep the key for another reason.
#[track_caller]
fn no_layer_is_open(demo: &Demo) {
    let layers = demo.hosted().locator("[data-dismissable-layer]");
    expect(&layers).to_have_count(0);
}

fn ready_message() {
    let demo = Demo::open();
    let focus = text(&scene("new-task")["focus"]);
    let message = demo.ready_message("new-task");
    assert_eq!(message["scene"], "new-task");
    let part = |name: &str| message["focus"][name].as_f64().expect("a number");
    for name in ["x", "y", "w", "h"] {
        assert!((0.0..=1.0).contains(&part(name)), "{name}: {}", part(name));
    }
    // The dialog is a large box, so a rect that is not its own cannot be taken for it.
    let area = part("w") * part("h");
    assert!(area > 0.1 && area < 0.9, "it covers {area} of the frame");
    // The posters are measured with this function, so the site gets one measure for both.
    let measured = demo.hosted().locator("html").evaluate_with(
        "(_, selector) => window.__demoBoot?.focusRectOf(selector) ?? null",
        focus,
    );
    assert_eq!(measured, message["focus"]);

    let plain = demo.ready_message("board");
    assert_eq!(plain["scene"], "board");
    assert_eq!(plain.get("focus"), Some(&Value::Null));
}

/// The focus is in the frame, on the terminal, so nothing on the host's page ever hears a key.
fn nothing_to_close() {
    let demo = hosting("board");
    let terminal = demo.hosted().locator(KEYS_OF_A_TERMINAL).first();
    terminal.wait_attached(READY);
    focus_in_frame(&terminal);
    escape(&demo);
    host_gets_it(&demo);
    let message = &demo.host_messages("kangentic-demo-escape")[0];
    assert_eq!(message["scene"], "board");
}

/// The search field of the board is always there, so nothing has to be opened that would keep the key for another reason.
fn text_field() {
    let demo = hosting("board");
    let frame = demo.hosted();
    no_layer_is_open(&demo);
    expect(&frame.locator("[data-testid^=\"window-frame-\"]")).to_have_count(0);
    focus_in_frame(&frame.get_by_test_id("board-search"));
    escape(&demo);
    // Nothing comes, so there is nothing to wait for.
    pause(500);
    host_gets_nothing(&demo);

    // The same frame does post from a terminal, so it was the field that kept the key.
    let terminal = frame.locator(KEYS_OF_A_TERMINAL).first();
    terminal.wait_attached(READY);
    focus_in_frame(&terminal);
    escape(&demo);
    host_gets_it(&demo);
}

/// A button has the focus and no field, because a field keeps the key by itself.
fn dialog_and_window() {
    let demo = hosting("new-task");
    let dialog = demo.hosted().get_by_test_id("new-task-dialog");
    expect(&dialog).to_be_visible();
    focus_in_frame(&dialog.get_by_role(&Role::named("button", "Cancel")));
    escape(&demo);
    expect(&dialog).to_be_hidden();
    host_gets_nothing(&demo);

    demo.host_ready("task");
    let window = demo.hosted().get_by_test_id("task-detail-titlebar");
    expect(&window).to_be_visible();
    no_layer_is_open(&demo);
    focus_in_frame(&demo.hosted().get_by_test_id("task-detail-close"));
    escape(&demo);
    expect(&window).to_be_hidden();
    host_gets_nothing(&demo);
}

/// A terminal under the mouse keeps the key for its agent. Here no agent runs, so the key would do nothing at all.
fn terminal_under_the_pointer() {
    let demo = hosting("task");
    let frame = demo.hosted();
    let window = frame.get_by_test_id("task-detail-titlebar");
    expect(&window).to_be_visible();
    let terminal = frame.locator("[data-testid^=\"window-frame-\"] .xterm");
    point_at(&demo, &terminal.first());
    focus_in_frame(&frame.locator(KEYS_OF_THE_WINDOW).first());
    escape(&demo);
    expect(&window).to_be_hidden();
    host_gets_nothing(&demo);

    // What had the focus is gone with the window. A visitor presses again without a click, so the frame still has to get the key.
    frame_has_the_focus(&demo);
    escape(&demo);
    host_gets_it(&demo);
}

fn find_bar() {
    let demo = hosting("task");
    let frame = demo.hosted();
    let window = frame.get_by_test_id("task-detail-titlebar");
    expect(&window).to_be_visible();
    let terminal = frame.locator("[data-testid^=\"window-frame-\"] .xterm");
    point_at(&demo, &terminal.first());
    let keys = frame.locator(KEYS_OF_THE_WINDOW).first();
    focus_in_frame(&keys);
    demo.page.press("ControlOrMeta+f");
    expect(&frame.get_by_test_id("terminal-find-input")).to_be_focused();
    focus_in_frame(&keys);
    escape(&demo);
    expect(&frame.get_by_test_id("terminal-find-bar")).to_have_count(0);
    expect(&window).to_be_visible();
    host_gets_nothing(&demo);
}

#[track_caller]
fn hosting_command_terminal() -> (Demo, Locator) {
    let demo = hosting("command-terminal");
    let window = demo.hosted().get_by_test_id("command-terminal-window");
    expect(&window).to_be_visible();
    (demo, window)
}

/// The host gets the key and the window stays, as it does in the app.
#[track_caller]
fn host_gets_it_and_the_window_stays(demo: &Demo, window: &Locator) {
    escape(demo);
    host_gets_it(demo);
    expect(window).to_be_visible();
}

fn command_terminal() {
    let (demo, window) = hosting_command_terminal();
    focus_in_frame(&window.locator(KEYS_OF_A_TERMINAL).first());
    host_gets_it_and_the_window_stays(&demo, &window);
}

/// From a button of the window the key takes another way through the frame than from its terminal.
fn header_of_a_command_terminal() {
    let (demo, window) = hosting_command_terminal();
    no_layer_is_open(&demo);
    wait_for_arrival(&window.locator(KEYS_OF_A_TERMINAL).first());
    focus_in_frame(&window.locator("button[aria-label=\"Actions\"]"));
    host_gets_it_and_the_window_stays(&demo, &window);
}

/// This window has no button that closes a task's window, and a frame that looks for one must not fail.
fn command_terminal_under_the_pointer() {
    let (demo, window) = hosting_command_terminal();
    point_at(&demo, &window.locator(".xterm").first());
    focus_in_frame(&window.locator(KEYS_OF_A_TERMINAL).first());
    host_gets_it_and_the_window_stays(&demo, &window);
}

/// A terminal outside of the window passes on no key, so the window never hears of it and stays.
fn bottom_panel() {
    let demo = hosting("task");
    let window = demo.hosted().get_by_test_id("task-detail-titlebar");
    expect(&window).to_be_visible();
    focus_in_frame(&demo.hosted().locator(KEYS_OF_THE_PANEL).first());
    host_gets_it_and_the_window_stays(&demo, &window);
}

/// A tip closes itself after the frame has looked at the key. So the frame sees the tip still open, and has to leave the key to it.
fn open_tip() {
    let demo = hosting("task");
    let frame = demo.hosted();
    let window = frame.get_by_test_id("task-detail-titlebar");
    let tip = frame.locator("[data-tooltip]");
    let has_focus = "(element) => document.activeElement === element";
    expect(&window).to_be_visible();
    wait_for_arrival(&frame.locator(KEYS_OF_THE_WINDOW).first());

    // In the window, with the focus on a button that has no tip. A terminal would keep the key for its agent.
    let button = frame.get_by_test_id("task-detail-maximize");
    focus_in_frame(&button);
    frame.get_by_test_id("changes-toggle").hover();
    expect(&tip).to_be_visible();
    assert_eq!(button.evaluate(has_focus), true);
    escape(&demo);
    expect(&tip).to_have_count(0);
    expect(&window).to_be_visible();
    host_gets_nothing(&demo);
    escape(&demo);
    expect(&window).to_be_hidden();
    host_gets_nothing(&demo);

    // Without a window, where nothing but the tip can keep the key.
    let panel = frame.locator(KEYS_OF_THE_PANEL).first();
    focus_in_frame(&panel);
    frame.get_by_test_id("status-bar-version-pill").hover();
    expect(&tip).to_be_visible();
    assert_eq!(panel.evaluate(has_focus), true);
    escape(&demo);
    expect(&tip).to_have_count(0);
    host_gets_nothing(&demo);
    escape(&demo);
    host_gets_it(&demo);
}

/// A window with a live page in it is not taken away when it closes, but kept where nobody sees it.
fn parked_window() {
    let demo = hosting("browser");
    let window = demo.hosted().locator("[data-testid^=\"window-frame-\"]");
    let window = window.first();
    expect(&window).to_be_visible();
    focus_in_frame(&window.locator(KEYS_OF_A_TERMINAL).first());
    escape(&demo);
    // It is still there. Else this would only see a window that went away.
    expect(&window).to_have_attribute("inert", "");
    host_gets_nothing(&demo);
    frame_has_the_focus(&demo);
    escape(&demo);
    host_gets_it(&demo);
}

/// The keys of a scene's own steps are for the app. Only a visitor closes the dialog around the frame.
fn escape_of_a_script() {
    let demo = hosting("board");
    let terminal = demo.hosted().locator(KEYS_OF_A_TERMINAL).first();
    terminal.wait_attached(READY);
    focus_in_frame(&terminal);
    let key = json!({ "key": "Escape", "bubbles": true, "cancelable": true });
    terminal.evaluate_with(
        "(element, key) => element.dispatchEvent(new KeyboardEvent('keydown', key))",
        key,
    );
    pause(500);
    host_gets_nothing(&demo);
    escape(&demo);
    host_gets_it(&demo);
}
