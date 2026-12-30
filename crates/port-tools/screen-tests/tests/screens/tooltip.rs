//! The one tooltip of the app: when it opens, where it lies, what a screen reader hears of it, and which key closes it. Without this a tip
//! can come up while the pointer only passes, stay in the way, or let one Escape close the tip and the window under it.
//!
//! The page itself writes down when a tip comes and goes, so the times are those of the page and not of the test.
use crate::app::{WINDOW, create_project, launch_page, open_app_after, run_id};
use crate::board::{let_any_close_finish, open_also};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a label tip opens after the dwell, wraps its prose, and opens no overlay",
        opens_after_a_moment,
    ),
    (
        "Tab focus opens a tip at once, and a script focus after a key and a mouse click do not",
        only_tab_opens_at_once,
    ),
    (
        "Escape closes only the tip, and the next Escape closes the settings panel",
        escape_in_the_settings,
    ),
    (
        "Escape closes only the tip in a task window, and the next Escape closes the window",
        escape_in_a_task_window,
    ),
    (
        "an Escape pressed the moment a tip mounts closes the tip and never reaches the window",
        escape_as_it_comes,
    ),
    (
        "a tip at the window edge is clamped inside it, and its keys follow the user binding",
        at_the_edge,
    ),
    (
        "the rich shape draws a header band over its body",
        rich_shape,
    ),
    (
        "the next tip opens at once while one shows, and waits its dwell again after the warm window",
        next_one_at_once,
    ),
    (
        "a press closes the tip and keeps it shut until the pointer leaves",
        press_keeps_it_shut,
    ),
    ("a disabled control still shows why it is off", disabled),
    (
        "a trigger that appears under a resting pointer opens nothing, so Escape reaches its window",
        resting_pointer,
    ),
]);

/// How long the pointer rests before a tip opens, in milliseconds.
const DWELL: f64 = 400.0;
/// How long after a tip the next one opens at once.
const WARM: f64 = 300.0;
/// The pixels between a tip and what it is about, and between a tip and the edge of the window.
const GAP: f64 = 8.0;
/// What is less than this comes at once.
const AT_ONCE: f64 = 150.0;
const NO_CONVERSATION: &str = "No conversation history for this task yet";

fn tip(page: &Page) -> Locator {
    page.locator("[data-tooltip]")
}

/// Has the page write down each tip that comes or goes, and what can start one.
#[track_caller]
fn watch_tips(page: &Page) {
    page.evaluate(
        "() => {
          const events = [];
          window.__tipLog = events;
          const note = (kind) => events.push([kind, performance.now()]);
          const isTip = (node) => node instanceof Element && node.hasAttribute('data-tooltip');
          new MutationObserver((records) => {
            for (const record of records) {
              for (const node of record.addedNodes) if (isTip(node)) note('open');
              for (const node of record.removedNodes) if (isTip(node)) note('close');
            }
          }).observe(document.body, { childList: true });
          document.addEventListener('pointerover', () => note('over'), true);
          document.addEventListener('focusin', () => note('focus'), true);
        }",
    );
}

#[track_caller]
fn forget_tips(page: &Page) {
    page.evaluate("() => { window.__tipLog.length = 0; }");
}

#[track_caller]
fn tip_events(page: &Page) -> Vec<(String, f64)> {
    page.read("() => window.__tipLog", ())
}

/// How many tips opened since `forget_tips`.
#[track_caller]
fn opened(page: &Page) -> usize {
    let events = tip_events(page);
    events.iter().filter(|(kind, _)| kind == "open").count()
}

/// The milliseconds from the last `cause`, which is `over` or `focus`, to the first tip after it.
#[track_caller]
fn delay_after(page: &Page, cause: &str) -> f64 {
    let events = tip_events(page);
    let Some(open) = events.iter().position(|(kind, _)| kind == "open") else {
        panic!("no tip opened: {events:?}");
    };
    let started = events[..open].iter().rfind(|(kind, _)| kind == cause);
    let Some((_, started)) = started else {
        panic!("no {cause} before the tip: {events:?}");
    };
    events[open].1 - started
}

/// Lets this much time of the page go by, in which something must not happen.
#[track_caller]
fn wait_in_page(page: &Page, milliseconds: f64) {
    let end: f64 = page.read("(span) => performance.now() + span", milliseconds);
    page.wait_for_function("(end) => performance.now() >= end", end, 15_000);
}

/// A tip grows a little as it comes. This waits until it has its size.
#[track_caller]
fn settle(tip: &Locator) {
    tip.evaluate(
        "async (element) => { await Promise.all(element.getAnimations().map((animation) => animation.finished)); }",
    );
}

/// Takes the pointer to a place where nothing has a tip.
#[track_caller]
fn park_pointer(page: &Page) {
    page.mouse_move(960.0, 1060.0);
}

/// The settings, on a tab where many rows have a button that explains them.
struct Settings {
    page: Page,
    panel: Locator,
    infos: Locator,
}

impl Settings {
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        create_project(&page, &format!("Hover tip {}", run_id()));
        watch_tips(&page);
        page.get_by_test_id("settings-button").click();
        page.get_by_test_id("settings-tab-task").click();
        let panel = page.get_by_test_id("settings-panel");
        expect(&panel).to_be_visible();
        let infos = panel.get_by_role(&Role::named("button", pattern("^About ", "")));
        expect(&infos.nth(1)).to_be_visible();
        park_pointer(&page);
        Self { page, panel, infos }
    }
}

/// A board with one task. `first` runs before the mock.
#[track_caller]
fn launch_with_task(first: &[&str]) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app_after(&how, first, &[include_str!("seeds/tooltip.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    watch_tips(&page);
    page
}

/// Opens the window of the task and leaves the pointer where it is.
#[track_caller]
fn open_task(page: &Page) -> Locator {
    open_also(page, "task-hover-tip");
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    window
}

fn opens_after_a_moment() {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    let layers = page.locator("[data-dismissable-layer]");
    let layers_before = layers.count();
    forget_tips(&page);
    trigger.hover();
    let tip = tip(&page);
    expect(&tip).to_be_visible();
    let delay = delay_after(&page, "over");
    assert!(delay >= DWELL - 5.0, "{delay}");

    expect(&tip).to_have_attribute("role", "tooltip");
    expect(&tip).to_have_attribute("data-shape", "label");
    let takes_pointer = tip.evaluate("(element) => getComputedStyle(element).pointerEvents");
    assert_eq!(takes_pointer, "none");
    settle(&tip);
    let width = tip.try_bounding_box().map_or(0.0, |area| area.width);
    assert!(width <= 281.0, "{width}");
    // The button keeps its own name, and is described by what the tip says.
    expect(&trigger).to_have_accessible_description(tip.text_content());
    expect(&trigger).to_have_accessible_name(pattern("^About ", ""));
    assert_eq!(layers.count(), layers_before);

    park_pointer(&page);
    expect(&tip).to_have_count(0);
}

fn only_tab_opens_at_once() {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    let tip = tip(&page);

    // A dialog gives the focus to one of its buttons. After a key the browser takes that for the keyboard too, and a tip that came up
    // then would take the next Escape.
    forget_tips(&page);
    page.press("Shift");
    trigger.focus();
    expect(&trigger).to_be_focused();
    wait_in_page(&page, 150.0);
    assert_eq!(opened(&page), 0);

    // Away from it, and back by Tab itself.
    page.press("Shift+Tab");
    expect(&trigger).not().to_be_focused();
    forget_tips(&page);
    page.press("Tab");
    expect(&trigger).to_be_focused();
    expect(&tip).to_be_visible();
    let delay = delay_after(&page, "focus");
    assert!(delay < AT_ONCE, "{delay}");
    trigger.blur();
    expect(&tip).to_have_count(0);
    // For a moment after that one the pointer would open the next at once. After it only the focus of the click could, and must not.
    wait_in_page(&page, WARM + 50.0);

    forget_tips(&page);
    infos.nth(1).click();
    wait_in_page(&page, DWELL + 200.0);
    assert_eq!(opened(&page), 0);
}

fn escape_in_the_settings() {
    let Settings { page, panel, infos } = Settings::open();
    infos.first().hover();
    let tip = tip(&page);
    expect(&tip).to_be_visible();

    page.press("Escape");
    expect(&tip).to_have_count(0);
    expect(&panel).to_be_visible();
    // A panel on its way out can still be seen, and has this class.
    expect(&panel)
        .not()
        .to_have_class(pattern("overlay-panel-out", ""));

    page.press("Escape");
    expect(&panel).timeout(3_000).to_be_hidden();
}

fn escape_in_a_task_window() {
    let page = launch_with_task(&[]);
    let window = open_task(&page);
    page.get_by_test_id("task-detail-close").hover();
    let tip = tip(&page);
    expect(&tip).to_be_visible();

    page.press("Escape");
    expect(&tip).to_have_count(0);
    let_any_close_finish(&page);
    expect(&window).to_be_visible();

    park_pointer(&page);
    page.press("Escape");
    expect(&window).timeout(3_000).to_be_hidden();
}

fn escape_as_it_comes() {
    let page = launch_with_task(&[]);
    let window = open_task(&page);
    // On a busy computer the app can draw a tip and set up its keys a moment later. An Escape between the two would close the window. To
    // make that moment here, the page is busy for a while after each tip it adds. No key from outside can hit it, so the page sends one.
    page.evaluate(
        "() => {
          window.__escapesReachingDocument = 0;
          window.__escapeDispatchedAtMount = false;
          const beBusyAfterTip = (node) => {
            if (!(node instanceof Element) || !node.hasAttribute('data-tooltip')) return;
            const until = performance.now() + 12;
            while (performance.now() < until) { /* busy */ }
          };
          for (const name of ['appendChild', 'insertBefore']) {
            const insert = document.body[name].bind(document.body);
            document.body[name] = (node, ...reference) => {
              const inserted = insert(node, ...reference);
              beBusyAfterTip(node);
              return inserted;
            };
          }
          document.addEventListener('keydown', (event) => {
            if (event.key === 'Escape') window.__escapesReachingDocument += 1;
          });
          const observer = new MutationObserver(() => {
            if (document.querySelector('[data-tooltip]') === null) return;
            observer.disconnect();
            document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
            window.__escapeDispatchedAtMount = true;
          });
          observer.observe(document.body, { childList: true, subtree: true });
        }",
    );

    page.get_by_test_id("task-detail-close").hover();
    // Before the tip has come, all below would hold too.
    page.wait_for_function("() => window.__escapeDispatchedAtMount", (), 15_000);
    expect(&tip(&page)).to_have_count(0);
    let_any_close_finish(&page);
    expect(&window).to_be_visible();
    assert_eq!(
        page.evaluate("() => window.__escapesReachingDocument"),
        0,
        "the window heard the key"
    );
}

fn at_the_edge() {
    let page = launch_with_task(&[
        "window.__mockConfigOverrides = { hotkeyOverrides: { 'panel.close': 'Mod+Alt+K' } };",
    ]);
    open_task(&page);
    page.get_by_test_id("task-detail-maximize").click();
    let close = page.get_by_test_id("task-detail-close");
    close.hover();
    let tip = tip(&page);
    expect(&tip).to_be_visible();
    settle(&tip);

    // The button is at the right edge, so a tip in its middle would go past the window.
    let (window_width, _) = page.viewport_size();
    let tip_area = tip.bounding_box();
    let right = tip_area.right();
    assert!(
        (right - (window_width - GAP)).abs() <= 1.0,
        "the tip ends at {right} of {window_width}"
    );
    let has_room_above = close.bounding_box().y - GAP - tip_area.height >= GAP;
    let side = if has_room_above { "above" } else { "below" };
    expect(&tip).to_have_attribute("data-side", side);

    let keys = tip.locator("kbd").all_text_contents();
    assert_eq!(keys.last().map(String::as_str), Some("K"));
    // A Mac writes its signs without a plus between them.
    let is_mac = keys[0] == "\u{2318}";
    expect(&close).to_have_accessible_name("Close");
    expect(&close).to_have_accessible_description(keys.join(if is_mac { "" } else { "+" }));
}

fn rich_shape() {
    let page = launch_page();
    create_project(&page, &format!("Hover tip rich {}", run_id()));
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .locator("text=Executing")
        .click();
    let manager = page.get_by_test_id("board-manager-dialog");
    expect(&manager).timeout(3_000).to_be_visible();
    manager
        .locator(r#"[data-testid="column-automation-add"][data-trigger="turn_end"]"#)
        .click();
    page.locator(r#"[data-testid="column-automation-picker-type"][data-type="notify"]"#)
        .click();
    // The tip is on a line about the reply, among the conditions. They do nothing until their switch is on.
    let condition = page.get_by_test_id("edit-automation-card-condition");
    for part in [
        "edit-automation-card-condition-header",
        "edit-automation-card-condition-switch",
        "edit-automation-add-condition",
    ] {
        condition.get_by_test_id(part).click();
    }
    page.get_by_test_id("edit-automation-add-condition-reply")
        .click();
    let info = page.get_by_test_id("edit-automation-patterns-info");
    expect(&info).to_be_visible();

    info.hover();
    let tip = page.get_by_test_id("edit-automation-patterns-tip");
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("data-shape", "rich");
    expect(&tip.locator(r#"[data-tooltip-part="header"]"#)).to_have_text("Patterns");
    // Four examples, and two of them have two patterns each.
    expect(&tip.locator(r#"[data-tooltip-part="body"] code"#)).to_have_count(6);
    expect(&info).to_have_accessible_name("Patterns");
    expect(&info).to_have_accessible_description(pattern(
        r"^Patterns\. Read once each time the agent ends its turn",
        "",
    ));
}

fn next_one_at_once() {
    let page = launch_with_task(&[]);
    open_task(&page);
    let first = page.get_by_test_id("branch-pill");
    let tip = tip(&page);

    first.hover();
    expect(&tip).to_be_visible();
    forget_tips(&page);
    page.get_by_test_id("conversation-pill").hover();
    expect(&tip).to_have_text(NO_CONVERSATION);
    let delay = delay_after(&page, "over");
    assert!(delay < AT_ONCE, "{delay}");

    park_pointer(&page);
    expect(&tip).to_have_count(0);
    wait_in_page(&page, WARM + 50.0);
    forget_tips(&page);
    first.hover();
    expect(&tip).to_be_visible();
    let delay = delay_after(&page, "over");
    assert!(delay >= DWELL - 5.0, "{delay}");
}

fn press_keeps_it_shut() {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    trigger.hover();
    let tip = tip(&page);
    expect(&tip).to_be_visible();

    page.mouse_down();
    expect(&tip).to_have_count(0);
    page.mouse_up();
    // Only a move of the pointer can start the wait for a tip, so it moves on the button, and then has all the time a tip needs.
    let (x, y) = trigger.bounding_box().middle();
    forget_tips(&page);
    page.mouse_move(x + 1.0, y);
    page.mouse_move(x - 1.0, y);
    wait_in_page(&page, DWELL + 200.0);
    assert_eq!(opened(&page), 0);

    // Once it has left, the next visit opens the tip again.
    park_pointer(&page);
    trigger.hover();
    expect(&tip).to_be_visible();
}

fn disabled() {
    let page = launch_with_task(&[]);
    open_task(&page);
    let button = page.get_by_test_id("conversation-pill");
    expect(&button).to_be_disabled();
    button.hover();
    expect(&tip(&page)).to_have_text(NO_CONVERSATION);
    expect(&button).to_have_accessible_name("View conversation");
    expect(&button).to_have_accessible_description(NO_CONVERSATION);
}

fn resting_pointer() {
    let page = launch_with_task(&[]);
    // Where the button to close comes up, read once while the window is there.
    let window = open_task(&page);
    let close = page.get_by_test_id("task-detail-close");
    let (x, y) = close.bounding_box().middle();
    page.press("Escape");
    expect(&window).timeout(3_000).to_be_hidden();

    page.mouse_move(x, y);
    open_task(&page);
    // If the pointer were beside the button, no tip would say nothing.
    poll(|| close.evaluate("(element) => element.matches(':hover')")).to_be(true);
    forget_tips(&page);
    wait_in_page(&page, DWELL + 200.0);
    assert_eq!(opened(&page), 0);

    page.press("Escape");
    expect(&window).timeout(3_000).to_be_hidden();
}
