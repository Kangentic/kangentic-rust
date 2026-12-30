//! When a tip closes, what it does with Escape, and what never opens one. Without these a tip could stay over what the user works on,
//! keep Escape from an agent that has to stop, or come up while the user drags or touches.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, launch_seeded};
use crate::board::{let_any_close_finish, open_also};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::terminal::{Setup, launch_with_transient, open_transient, usual_window};

pub const FILE: File = File::free(&[
    (
        "Escape closes a tip but keeps going to a focused terminal",
        escape_goes_on_to_a_terminal,
    ),
    (
        "Escape closes a tip but keeps going to a hotkey rebind capture",
        escape_goes_on_to_a_new_hotkey,
    ),
    (
        "the PR pill shows one tip: the PR with the readiness caveat as its detail, over the open action",
        pull_request,
    ),
    (
        "a keyboard click made with the pointer elsewhere does not keep the next hover shut",
        hover_after_a_click_by_key,
    ),
    (
        "a tip closed by Escape with focus still on the trigger does not keep the next hover open",
        hover_after_an_escape,
    ),
    (
        "a trigger whose menu is open shows no tip, and shows it again once the menu closes",
        open_menu,
    ),
    (
        "a tip that goes from shut to open under a resting pointer opens on the next move",
        text_that_comes_and_goes,
    ),
    (
        "a scroll of the trigger holder closes the tip and a scroll of anything else does not",
        only_its_own_scroll,
    ),
    (
        "Escape closes the tip, and the next tip waits its full dwell",
        closed_by_escape,
    ),
    (
        "a press of the trigger closes the tip, and the next tip waits its full dwell",
        closed_by_a_press,
    ),
    (
        "a keyboard click of the focused trigger closes the tip, and the next tip waits its full dwell",
        closed_by_a_click_by_key,
    ),
    (
        "a scroll of the trigger holder closes the tip, and the next tip waits its full dwell",
        closed_by_a_scroll,
    ),
    (
        "a window resize closes the tip, and the next tip waits its full dwell",
        closed_by_another_size,
    ),
    (
        "the window losing focus closes the tip, and the next tip waits its full dwell",
        closed_by_another_window,
    ),
    (
        "the close button follows a live rebind, in its chips and in what a screen reader hears",
        another_hotkey,
    ),
    (
        "a pointer that arrives with a mouse button held opens no tip, and does once it is released",
        pointer_that_drags,
    ),
    (
        "a touch pointer opens no tip, and a mouse pointer on the same trigger does",
        touch,
    ),
    (
        "a tip open when its window unmounts goes with it, and frees the shared slot",
        window_that_goes,
    ),
    (
        "the version pill is a button with a pointer cursor and a tip, since it opens the Updates page",
        version_pill,
    ),
    (
        "the Monitor card's state mark carries the status line as its tip, on the slot that takes the pointer",
        mark_in_the_monitor,
    ),
]);

/// How long the pointer rests before a tip opens, in milliseconds.
const DWELL: f64 = 400.0;
/// How long after a tip the next one opens at once.
const WARM: f64 = 300.0;

fn tip(page: &Page) -> Locator {
    page.locator("[data-tooltip]")
}

/// Has the page write down each tip that opens, and each time the pointer comes to something.
#[track_caller]
fn watch_tips(page: &Page) {
    page.evaluate(
        "() => {
          const events = [];
          window.__tipLog = events;
          new MutationObserver((records) => {
            for (const node of records.flatMap((record) => [...record.addedNodes])) {
              if (node instanceof Element && node.hasAttribute('data-tooltip')) events.push(['open', performance.now()]);
            }
          }).observe(document.body, { childList: true });
          document.addEventListener('pointerover', () => events.push(['over', performance.now()]), true);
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

/// Lets this much time of the page go by, in which something must not happen.
#[track_caller]
fn wait_in_page(page: &Page, milliseconds: f64) {
    let end: f64 = page.read("(span) => performance.now() + span", milliseconds);
    page.wait_for_function("(end) => performance.now() >= end", end, 15_000);
}

#[track_caller]
fn expect_no_tip_opened(page: &Page) {
    let events = tip_events(page);
    assert!(events.iter().all(|(kind, _)| kind != "open"), "{events:?}");
}

/// Fails unless the pointer rested for the whole time before the first tip since `forget_tips`.
#[track_caller]
fn expect_full_dwell(page: &Page) {
    let events = tip_events(page);
    let Some(open) = events.iter().position(|(kind, _)| kind == "open") else {
        panic!("no tip opened: {events:?}");
    };
    let Some((_, over)) = events[..open].last() else {
        panic!("the pointer came to nothing before the tip: {events:?}");
    };
    let delay = events[open].1 - over;
    assert!(delay >= DWELL - 5.0, "{delay}");
}

/// Takes the pointer to a place where nothing has a tip.
#[track_caller]
fn park_pointer(page: &Page) {
    let (width, height) = page.viewport_size();
    page.mouse_move(width / 2.0, height - 20.0);
}

/// Goes away from the trigger and back by Tab. That opens its tip at once, and a focus by a script opens none.
#[track_caller]
fn focus_by_tab(page: &Page, trigger: &Locator) {
    trigger.focus();
    page.press("Shift+Tab");
    expect(trigger).not().to_be_focused();
    page.press("Tab");
    expect(trigger).to_be_focused();
    // What lies before it may have shown a tip on the way. For a moment after that the next would open at once.
    wait_in_page(page, WARM + 50.0);
}

#[track_caller]
fn wait_for_pointer_on(trigger: &Locator) {
    poll(|| trigger.evaluate("(element) => element.matches(':hover')")).to_be(true);
}

/// Takes the pointer to a place near the upper left corner of an element, once the element stands still and nothing covers it.
#[track_caller]
fn hover_corner(trigger: &Locator, distance: f64) {
    trigger.scroll_into_view();
    let place = trigger.evaluate_with(
        "async (element, distance) => {
          const end = performance.now() + 3000;
          const places = ['end', 'center', 'start'];
          let last = null;
          while (performance.now() < end) {
            await new Promise((resolve) => requestAnimationFrame(resolve));
            const { x, y } = element.getBoundingClientRect();
            const isStill = last?.x === x && last.y === y;
            last = { x, y };
            if (!isStill) continue;
            if (element.contains(document.elementFromPoint(x + distance, y + distance))) return last;
            // Something lies over it here, so it goes to another place of what scrolls.
            const side = places.shift();
            places.push(side);
            element.scrollIntoView({ block: side, inline: side });
          }
          const { x, y, width, height } = element.getBoundingClientRect();
          const cover = document.elementFromPoint(x + distance, y + distance)?.outerHTML.slice(0, 200);
          throw new Error(`At ${[x, y, width, height]} lies ${cover}`);
        }",
        distance,
    );
    let at = |side: &str| place[side].as_f64().expect("a place") + distance;
    trigger.page().mouse_move(at("x"), at("y"));
}

/// Marks an element, to see later that it is still the same one.
#[track_caller]
fn mark(element: &Locator) {
    element.evaluate("(element) => { element.dataset.testTag = 'same-node'; }");
}

/// Counts each Escape that the page gets. An open tip that takes the key does so before this hears it.
#[track_caller]
fn count_escapes(page: &Page) {
    page.evaluate(
        "() => {
          window.__escapes = 0;
          document.addEventListener('keydown', (event) => { if (event.key === 'Escape') window.__escapes += 1; }, true);
        }",
    );
}

#[track_caller]
fn escapes(page: &Page) -> Value {
    page.evaluate("() => window.__escapes")
}

/// The settings on Hotkeys, where many rows have a button that explains them.
struct Settings {
    page: Page,
    panel: Locator,
    infos: Locator,
}

impl Settings {
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        create_project(&page, "Hover tip behaviour");
        watch_tips(&page);
        page.get_by_test_id("settings-button").click();
        page.get_by_test_id("settings-tab-hotkeys").click();
        let panel = page.get_by_test_id("settings-panel");
        expect(&panel).to_be_visible();
        let infos = panel.get_by_role(&Role::named("button", pattern("^About ", "")));
        expect(&infos.nth(1)).to_be_visible();
        park_pointer(&page);
        Self { page, panel, infos }
    }

    /// Words that do nothing and have no tip.
    fn dead_space(&self) -> Locator {
        self.panel.get_by_role(&Role::of("heading")).first()
    }
}

#[track_caller]
fn launch_board() -> Page {
    let page = launch_seeded(include_str!("seeds/tooltip_behaviour.js"));
    page.locator(r#"[data-swimlane-name="Testing"]"#)
        .wait_visible(10_000);
    watch_tips(&page);
    page
}

/// Opens the window of the plain task and leaves the pointer where it is.
#[track_caller]
fn open_task(page: &Page) -> Locator {
    open_also(page, "task-plain");
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    window
}

fn escape_goes_on_to_a_terminal() {
    let session = "sess-tip-terminal";
    let page = launch_with_transient(
        &usual_window(),
        &Setup::new("proj-tip-terminal", "Tip Terminal", session),
    );
    let pill = page.get_by_test_id("status-bar-version-pill");
    let tip = tip(&page);
    count_escapes(&page);

    // Nothing has the focus, so the tip takes the key. This comes first, because a terminal that arrives takes the focus.
    let has_none = page.evaluate("() => document.activeElement === document.body");
    assert_eq!(has_none, true);
    pill.hover();
    expect(&tip).to_be_visible();
    page.press("Escape");
    expect(&tip).to_have_count(0);
    assert_eq!(escapes(&page), 0);

    // Who types into a terminal wants to stop the agent with it.
    park_pointer(&page);
    let window = open_transient(&page, session);
    let input = window.locator(".xterm-helper-textarea").first();
    input.focus();
    expect(&input).to_be_focused();
    pill.hover();
    expect(&tip).to_be_visible();
    let has_focus = input.evaluate("(element) => document.activeElement === element");
    assert_eq!(has_focus, true);
    let writes_before = page.evaluate("() => window.electronAPI.sessions.__writeCalls.length");
    page.press("Escape");
    expect(&tip).to_have_count(0);
    assert_eq!(escapes(&page), 1);
    let written = || -> String {
        page.read(
            "(before) => window.electronAPI.sessions.__writeCalls.slice(before).map((call) => call.payload).join('')",
            &writes_before,
        )
    };
    poll(written).until(|text| text.contains('\u{1b}'));
}

fn escape_goes_on_to_a_new_hotkey() {
    let Settings { page, panel, infos } = Settings::open();
    let tip = tip(&page);
    let capture = page.get_by_test_id("key-capture-box");
    count_escapes(&page);

    // Nobody records a key, so the tip takes it and the settings stay.
    infos.first().hover();
    expect(&tip).to_be_visible();
    page.press("Escape");
    expect(&tip).to_have_count(0);
    assert_eq!(escapes(&page), 0);
    let_any_close_finish(&page);
    expect(&panel).to_be_visible();

    // The box that records a key ends with it.
    page.get_by_test_id("key-capture-input").first().click();
    expect(&capture).to_be_focused();
    park_pointer(&page);
    infos.nth(1).hover();
    expect(&tip).to_be_visible();
    page.press("Escape");
    expect(&tip).to_have_count(0);
    assert_eq!(escapes(&page), 1);
    expect(&capture).to_have_count(0);
    let_any_close_finish(&page);
    expect(&panel).to_be_visible();
}

fn pull_request() {
    let page = launch_board();
    let tip = tip(&page);
    let expect_one_tip = |task: &str, number: &str, state: &str| {
        let pill = page
            .locator(&format!(r#"[data-task-id="{task}"]"#))
            .get_by_test_id("task-card-pr-link");
        hover_corner(&pill, 4.0);
        expect(&tip).to_have_count(1);
        expect(&tip).to_contain_text(number);
        expect(&tip).to_contain_text("Open in default browser");
        expect(&tip).to_contain_text(state);
    };
    expect_one_tip("task-blocked", "PR #302", "Merge blocked");

    park_pointer(&page);
    expect(&tip).to_have_count(0);
    // Nothing holds this one up, so the tip says what became of it.
    expect_one_tip("task-merged", "PR #305", "merged");
}

fn hover_after_a_click_by_key() {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    let tip = tip(&page);
    focus_by_tab(&page, &trigger);
    expect(&tip).to_be_visible();
    page.press("Enter");
    expect(&tip).to_have_count(0);

    // A click holds the tip shut until the pointer leaves. It was never here, so nothing may be held.
    forget_tips(&page);
    trigger.hover();
    expect(&tip).to_be_visible();
    expect_full_dwell(&page);
}

fn hover_after_an_escape() {
    let settings = Settings::open();
    let dead_space = settings.dead_space();
    let Settings { page, infos, .. } = settings;
    let trigger = infos.first();
    let tip = tip(&page);
    focus_by_tab(&page, &trigger);
    expect(&tip).to_be_visible();
    page.press("Escape");
    expect(&tip).to_have_count(0);
    expect(&trigger).to_be_focused();

    trigger.hover();
    expect(&tip).to_be_visible();

    // A tip that the focus opened would stay as long as the focus does. This one came from the pointer, and goes with it.
    forget_tips(&page);
    dead_space.hover();
    expect(&tip).to_have_count(0);
    expect(&trigger).to_be_focused();
    wait_in_page(&page, DWELL + 200.0);
    expect_no_tip_opened(&page);
}

fn open_menu() {
    let page = launch_board();
    let actions = open_task(&page).get_by_role(&Role::named("button", "Actions"));
    actions.click();
    expect(&actions).to_have_attribute("aria-expanded", "true");

    // The click itself holds the tip shut until the pointer has left. After that only the open menu can.
    park_pointer(&page);
    forget_tips(&page);
    actions.hover();
    wait_for_pointer_on(&actions);
    wait_in_page(&page, DWELL + 200.0);
    expect_no_tip_opened(&page);

    page.press("Escape");
    expect(&actions).to_have_attribute("aria-expanded", "false");
    // Another place on the same button, so that the pointer moves.
    hover_corner(&actions, 3.0);
    expect(&tip(&page)).to_have_text("Actions");
}

/// Says that the team's settings no longer have the column, or that they have it again. Only without them its header has a tip.
#[track_caller]
fn set_removed(page: &Page, is_removed: bool) {
    page.evaluate_with(
        "(isGhost) => {
          window.__zustandStores.board.setState((state) => ({
            swimlanes: state.swimlanes.map((lane) => (lane.name === 'Testing' ? { ...lane, is_ghost: isGhost } : lane)),
          }));
        }",
        is_removed,
    );
}

fn text_that_comes_and_goes() {
    let page = launch_board();
    let lane = page.locator(r#"[data-testid="swimlane"][data-swimlane-name="Testing"]"#);
    let tip = tip(&page);
    let removed = || pattern("^Removed from team config", "");
    mark(&lane);
    let area = lane.bounding_box();
    let (x, y) = (area.x + area.width / 2.0, area.bottom() - 20.0);

    set_removed(&page, true);
    page.mouse_move(x, y);
    expect(&tip).to_have_text(removed());
    set_removed(&page, false);
    expect(&tip).to_have_count(0);

    // The pointer has not moved since, so nothing opens until it does.
    set_removed(&page, true);
    forget_tips(&page);
    wait_in_page(&page, DWELL + 200.0);
    expect_no_tip_opened(&page);
    page.mouse_move(x + 1.0, y);
    expect(&tip).to_have_text(removed());

    // A new element would have forgotten all this, and showed nothing about it.
    expect(&lane).to_have_attribute("data-test-tag", "same-node");
}

/// Finds what scrolls around the trigger, and marks it.
#[track_caller]
fn mark_scroller(trigger: &Locator) {
    let is_found = trigger.evaluate(
        "(element) => {
          for (let holder = element.parentElement; holder; holder = holder.parentElement) {
            const scrolls = ['auto', 'scroll'].includes(getComputedStyle(holder).overflowY);
            if (scrolls && holder.scrollHeight > holder.clientHeight + 40) {
              holder.dataset.testScroller = 'holder';
              return true;
            }
          }
          return false;
        }",
    );
    assert_eq!(is_found, true, "nothing around the trigger scrolls");
}

/// Scrolls it by so little that the trigger stays under the pointer. Else the pointer would leave it, and that closes a tip too.
#[track_caller]
fn scroll_a_little(trigger: &Locator) {
    trigger.evaluate(
        r#"(element) => { element.closest('[data-test-scroller="holder"]').scrollTop += 2; }"#,
    );
}

fn only_its_own_scroll() {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    let tip = tip(&page);
    mark_scroller(&trigger);
    // Something else that scrolls, in a corner where the pointer is not.
    page.evaluate(
        "() => {
          const other = document.createElement('div');
          other.id = 'other-scroller';
          other.style.cssText = 'position:fixed;left:4px;bottom:4px;width:80px;height:40px;overflow:auto;z-index:1';
          const filler = document.createElement('div');
          filler.style.height = '400px';
          other.appendChild(filler);
          document.body.appendChild(other);
          window.__otherScrolls = 0;
          window.addEventListener('scroll', (event) => { if (event.target === other) window.__otherScrolls += 1; }, true);
        }",
    );
    trigger.hover();
    expect(&tip).to_be_visible();

    page.evaluate("() => { document.getElementById('other-scroller').scrollTop = 120; }");
    let scrolls = || -> u32 { page.read("() => window.__otherScrolls", ()) };
    poll(scrolls).until(|count| *count > 0);
    // The tip has heard of it too, and has time to close if it wants to.
    wait_in_page(&page, 150.0);
    expect(&tip).to_have_count(1);

    scroll_a_little(&trigger);
    expect(&tip).to_have_count(0);
}

/// Opens a tip and has `close` close it. The next one must not come at once, as it does when the pointer goes from one to another.
#[track_caller]
fn expect_cold_close(opens_by_focus: bool, close: impl FnOnce(&Page, &Locator)) {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    let tip = tip(&page);
    if opens_by_focus {
        focus_by_tab(&page, &trigger);
    } else {
        trigger.hover();
    }
    expect(&tip).to_be_visible();
    close(&page, &trigger);
    expect(&tip).to_have_count(0);

    park_pointer(&page);
    forget_tips(&page);
    infos.nth(1).hover();
    expect(&tip).to_be_visible();
    expect_full_dwell(&page);
}

fn closed_by_escape() {
    expect_cold_close(false, |page, _| page.press("Escape"));
}

fn closed_by_a_press() {
    expect_cold_close(false, |page, _| {
        page.mouse_down();
        page.mouse_up();
    });
}

fn closed_by_a_click_by_key() {
    expect_cold_close(true, |page, _| page.press("Enter"));
}

fn closed_by_a_scroll() {
    expect_cold_close(false, |_, trigger| {
        mark_scroller(trigger);
        scroll_a_little(trigger);
    });
}

// The page only hears of these two. A window that really changes can move the trigger away from the pointer, which closes a tip too.
fn closed_by_another_size() {
    expect_cold_close(false, |page, _| {
        page.evaluate("() => { window.dispatchEvent(new Event('resize')); }");
    });
}

fn closed_by_another_window() {
    expect_cold_close(false, |page, _| {
        page.evaluate("() => { window.dispatchEvent(new Event('blur')); }");
    });
}

/// What a screen reader says for the keys that a tip draws. A Mac has signs for them, with nothing in between.
fn spoken(keys: &[String]) -> String {
    let is_mac = keys
        .first()
        .is_some_and(|key| ["⌘", "⌃", "⌥", "⇧"].contains(&key.as_str()));
    keys.join(if is_mac { "" } else { "+" })
}

fn another_hotkey() {
    let page = launch_board();
    let close = open_task(&page).get_by_test_id("task-detail-close");
    let tip = tip(&page);
    mark(&close);
    close.hover();
    expect(&tip).to_be_visible();
    let before = tip.locator("kbd").all_text_contents();
    // The app closes a window with Shift, W and Control or Command.
    assert_eq!(before.last().map(String::as_str), Some("W"));
    expect(&close).to_have_accessible_description(spoken(&before));

    park_pointer(&page);
    expect(&tip).to_have_count(0);
    page.evaluate(
        "async () => {
          const { updateConfig } = window.__zustandStores.config.getState();
          await updateConfig({ hotkeyOverrides: { 'panel.close': 'Mod+Alt+K' } });
        }",
    );
    close.hover();
    expect(&tip).to_be_visible();
    let after = tip.locator("kbd").all_text_contents();
    assert_eq!(after.last().map(String::as_str), Some("K"));
    assert_ne!(after, before);
    expect(&close).to_have_accessible_description(spoken(&after));
    // It is the same button, which has read its new keys.
    expect(&close).to_have_attribute("data-test-tag", "same-node");
}

fn pointer_that_drags() {
    let settings = Settings::open();
    settings.dead_space().hover();
    let Settings { page, infos, .. } = settings;
    let trigger = infos.first();
    page.mouse_down();
    forget_tips(&page);
    trigger.hover();
    wait_for_pointer_on(&trigger);
    wait_in_page(&page, DWELL + 200.0);
    expect_no_tip_opened(&page);

    // Without the button the next move is one like any other.
    page.mouse_up();
    let (x, y) = trigger.bounding_box().middle();
    page.mouse_move(x + 1.0, y);
    expect(&tip(&page)).to_be_visible();
}

fn touch() {
    let Settings { page, infos, .. } = Settings::open();
    let trigger = infos.first();
    let arrive_as = |pointer: &str| {
        trigger.evaluate_with(
            "(element, pointerType) => {
              const how = { bubbles: true, cancelable: true, composed: true, pointerType, pointerId: 7, isPrimary: true, buttons: 0 };
              element.dispatchEvent(new PointerEvent('pointerover', how));
              element.dispatchEvent(new PointerEvent('pointermove', how));
            }",
            pointer,
        );
    };
    forget_tips(&page);
    arrive_as("touch");
    wait_in_page(&page, DWELL + 200.0);
    expect_no_tip_opened(&page);

    arrive_as("mouse");
    expect(&tip(&page)).to_be_visible();
}

fn window_that_goes() {
    let page = launch_board();
    let window = open_task(&page);
    let tip = tip(&page);
    window.get_by_test_id("task-detail-close").hover();
    expect(&tip).to_be_visible();

    // Not by a click, because a press would close the tip first.
    page.evaluate(
        "() => {
          const { windows, closeWindow } = window.__zustandStores.window.getState();
          for (const id of Object.keys(windows)) closeWindow(id);
        }",
    );
    expect(&window).to_be_hidden();
    expect(&tip).to_have_count(0);

    // For a moment after it the next tip opens at once. If the page still took the old one for open, that moment would never end.
    wait_in_page(&page, WARM + 50.0);
    forget_tips(&page);
    page.get_by_test_id("status-bar-version-pill").hover();
    expect(&tip).to_be_visible();
    expect_full_dwell(&page);
}

fn version_pill() {
    let page = launch_page();
    let pill = page.get_by_test_id("status-bar-version-pill");
    expect(&pill).to_be_visible();
    let looks = pill.evaluate("(element) => [element.tagName, getComputedStyle(element).cursor]");
    assert_eq!(looks, json!(["BUTTON", "pointer"]));
    expect(&pill).to_have_accessible_description(pattern("^Release notes for v", ""));
}

fn mark_in_the_monitor() {
    let page = launch_seeded(include_str!("seeds/tooltip_behaviour_monitor.js"));
    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-grid").wait_visible(10_000);
    let card = page.locator(r#"[data-testid="monitor-card"][data-session-id="session-one"]"#);
    expect(&card.get_by_test_id("monitor-card-activity")).to_have_count(0);

    let mark = card.get_by_label_exactly("Finished");
    expect(&mark).to_be_visible();
    // No pointer reaches the mark itself, so what holds it has the tip.
    let slot = mark.locator("xpath=..");
    expect(&slot).to_have_accessible_description(pattern("^Finished ", ""));
    slot.hover();
    expect(&tip(&page)).to_have_text(pattern("^Finished ", ""));
}
