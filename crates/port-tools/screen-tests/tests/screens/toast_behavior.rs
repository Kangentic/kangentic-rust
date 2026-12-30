//! How a notice behaves, whoever raised it. Without this one can go before it is read, take a click that was meant for what lies under
//! it, or stay when it should go.
//!
//! One with a time has a line that runs down, and the pointer on it stops the time. One that stays has a button. A card about one thing
//! opens it on a click. While a dialog or the settings are open, no notice takes a click.
use serde_json::{Value, json};

use crate::app::{launch_page, launch_seeded, open_app, open_settings};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "toast behavior > a timed toast shows its title, its body and a countdown line, and no button",
        timed,
    ),
    (
        "toast behavior > a reported failure draws its line on one line under the body, and an unreported one draws none",
        reported_line,
    ),
    (
        "toast behavior > the Copy button copies the title and body, and the reported line only for a reported failure",
        copy_button,
    ),
    (
        "toast behavior > the crash notice shows on mount and again when main pings with a new one, each with the reported line",
        crash_notice,
    ),
    (
        "toast behavior > a persistent toast shows its button and its age, and draws no countdown",
        persistent,
    ),
    (
        "toast behavior > hovering a click-through toast holds its countdown until the pointer leaves",
        held_by_the_pointer,
    ),
    (
        "toast behavior > a card that opens nothing lets a click through to what is under it",
        click_goes_through,
    ),
    (
        "toast behavior > a card that opens something opens it on a click, then closes",
        opens_and_closes,
    ),
    (
        "toast behavior > a card that opens something and has a button opens on a click and stays, so the button is still there",
        opens_and_stays,
    ),
    (
        "toast behavior > the dismiss X on a card that opens something closes it without opening",
        closes_without_opening,
    ),
    (
        "toast behavior > no toast takes a click while the settings panel is open, and they do again once it closes",
        under_the_settings,
    ),
    (
        "toast behavior > the gate closes at once for a panel opened by keyboard with the pointer resting on a toast",
        gate_closes_at_once,
    ),
    (
        "toast behavior > with Animations off the countdown line steps once a second instead of moving",
        steps_without_motion,
    ),
    (
        "with Animations off a timed toast stays for its time and then closes",
        time_without_motion,
    ),
    (
        "toasts in a pop-out window > a toast raised in the detached Agent Monitor shows there",
        in_its_own_window,
    ),
]);

const REPORTED: &str = "This issue has been automatically reported to Kangentic";
const SETTINGS: &str = r#"h2:has-text("Settings")"#;

/// Raises a notice, and gives back its id.
#[track_caller]
fn raise(page: &Page, toast: &Value) -> String {
    page.read(
        "(toast) => window.__zustandStores.toast.getState().addToast(toast)",
        toast,
    )
}

/// Raises one about a task, whose card sets `__opened` when it opens it.
#[track_caller]
fn raise_that_opens(page: &Page, milliseconds: u32) {
    page.evaluate_with(
        r#"(durationMs) => {
          window.__zustandStores.toast.getState().addToast({
            title: 'Agent finished', message: '"Fix login redirect" is waiting on you.', durationMs,
            onOpen: () => { window.__opened = true; },
          });
        }"#,
        milliseconds,
    );
}

#[track_caller]
fn is_set(page: &Page, flag: &str) -> bool {
    page.read("(flag) => window[flag] === true", flag)
}

fn toasts(page: &Page) -> Locator {
    page.get_by_test_id("toast")
}

/// Whether a click in the middle of a part of the notice lands on it. A box says nothing about what lies on top.
#[track_caller]
fn takes_clicks(page: &Page, part: &str) -> bool {
    page.read(
        r#"(part) => {
          const element = document.querySelector(`[data-testid="${part}"]`);
          if (!element) return false;
          const box = element.getBoundingClientRect();
          const hit = document.elementFromPoint(Math.round(box.left + box.width / 2), Math.round(box.top + box.height / 2));
          return !!hit && element.contains(hit);
        }"#,
        part,
    )
}

#[track_caller]
fn middle_of(toast: &Locator) -> (f64, f64) {
    let (x, y) = toast.bounding_box().middle();
    (x.round(), y.round())
}

fn timed() {
    let page = launch_page();
    let message = r#""Fix login redirect" is now in Code Review."#;
    raise(
        &page,
        &json!({ "title": "Task moved", "message": message, "durationMs": 30_000 }),
    );
    let toast = toasts(&page);
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Task moved");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(message);
    expect(&toast.get_by_test_id("toast-countdown")).to_have_count(1);
    expect(&toast.get_by_test_id("toast-action"))
        .that_stays()
        .to_have_count(0);
}

fn reported_line() {
    let page = launch_page();
    raise(
        &page,
        &json!({
            "title": "Couldn't resume session",
            "message": "Cannot read properties of undefined (reading 'cwd').",
            "variant": "warning",
            "reported": true,
            "durationMs": 30_000,
        }),
    );
    let toast = toasts(&page);
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-reported")).to_have_text(REPORTED);
    let [body_bottom, line_top, line_height]: [f64; 3] = page.read(
        r#"() => {
          const body = document.querySelector('[data-testid="toast-body"]').getBoundingClientRect();
          const line = document.querySelector('[data-testid="toast-reported"] span').getBoundingClientRect();
          return [body.bottom, line.top, line.height];
        }"#,
        (),
    );
    assert!(line_top >= body_bottom, "{line_top} and {body_bottom}");
    // One line is 16 pixels high, and two would be 32.
    assert!(line_height < 24.0, "{line_height}");

    raise(
        &page,
        &json!({
            "title": "Couldn't resume session",
            "message": "The task is in Done.",
            "variant": "warning",
            "durationMs": 30_000,
        }),
    );
    expect(&toast).to_have_count(2);
    expect(&page.get_by_test_id("toast-reported")).to_have_count(1);
}

fn copy_button() {
    let page = launch_page();
    page.evaluate(
        "() => {
          const copied = [];
          window.__copiedTexts = copied;
          Object.defineProperty(navigator, 'clipboard', {
            configurable: true, value: { writeText: async (text) => { copied.push(text); } },
          });
        }",
    );
    let copied = || -> Vec<String> { page.read("() => window.__copiedTexts", ()) };
    let copy = |title: &str| {
        let toast = toasts(&page).having_text(title);
        expect(&toast).to_have_count(1);
        toast.get_by_test_id("toast-copy").click();
    };

    raise(
        &page,
        &json!({
            "title": "Couldn't resume session",
            "message": "Cannot read properties of undefined (reading 'cwd').",
            "variant": "error",
            "reported": true,
            "durationMs": 30_000,
        }),
    );
    copy("Couldn't resume session");
    poll(copied).to_be(vec![format!(
        "Couldn't resume session\nCannot read properties of undefined (reading 'cwd').\n{REPORTED}"
    )]);

    raise(
        &page,
        &json!({
            "title": "Couldn't reset session",
            "message": "The task is in Done.",
            "variant": "error",
            "durationMs": 30_000,
        }),
    );
    copy("Couldn't reset session");
    poll(|| copied().len()).to_be(2);
    assert_eq!(copied()[1], "Couldn't reset session\nThe task is in Done.");
}

/// The core keeps the notice until the window takes it: as it opens, and each time the core says that there is a new one.
fn crash_notice() {
    let page = launch_seeded("window.__mockCrashNoticePending = { kind: 'app', crashedAt: null };");
    let app = toasts(&page).having_text("Kangentic crashed");
    expect(&app).to_have_count(1);
    expect(&app.get_by_test_id("toast-body")).to_have_text("The last run ended in a crash.");
    expect(&app.get_by_test_id("toast-reported")).to_have_text(REPORTED);

    page.evaluate("() => { window.__mockFireCrashNotice({ kind: 'window', crashedAt: null }); }");
    let window = toasts(&page).having_text("The window crashed and reloaded");
    expect(&window).to_have_count(1);
    expect(&window.get_by_test_id("toast-body")).to_have_text("Your agents kept running.");
    expect(&window.get_by_test_id("toast-reported")).to_have_count(1);
}

fn persistent() {
    let page = launch_page();
    page.evaluate(
        "() => {
          window.__zustandStores.toast.getState().addToast({
            title: '2 idle agents paused', message: 'Kangentic paused them to free memory.', persistent: true,
            since: new Date().toISOString(),
            action: { label: 'Review', icon: 'review', onClick: () => { window.__reviewed = true; } },
          });
        }",
    );
    let toast = toasts(&page);
    expect(&toast).to_have_attribute("data-persistent", "true");
    expect(&toast.get_by_test_id("toast-countdown"))
        .that_stays()
        .to_have_count(0);
    expect(&toast.get_by_test_id("toast-age")).to_be_visible();
    toast.get_by_test_id("toast-action").click();
    poll(|| is_set(&page, "__reviewed")).to_be(true);
}

fn held_by_the_pointer() {
    let page = launch_page();
    let id = raise(
        &page,
        &json!({ "title": "Saved", "message": "Column order saved.", "durationMs": 4_000 }),
    );
    // This one has more time and starts later. Once it has gone, the first would be gone too if nothing held it. It comes before the
    // pointer does, because a new card moves those that are there.
    raise(
        &page,
        &json!({
            "title": "Later toast",
            "message": "Closes after the first would have.",
            "durationMs": 4_500,
        }),
    );
    expect(&toasts(&page)).to_have_count(2);
    let sliding = || {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect.target?.getAttribute('data-testid') === 'toast').length",
        )
    };
    poll(sliding).to_be(0);
    let (x, y) = middle_of(&toasts(&page).having_text("Column order saved."));
    page.mouse_move(x - 5.0, y);
    page.mouse_move(x, y);
    let is_held = || {
        page.evaluate_with(
            "(id) => {
              const toast = window.__zustandStores.toast.getState().toasts.find((one) => one.id === id);
              return toast ? toast.runningSince === null : null;
            }",
            &id,
        )
    };
    poll(is_held).to_be(true);

    expect(&toasts(&page).having_text("Later toast"))
        .that_goes()
        .timeout(10_000)
        .to_have_count(0);
    assert_eq!(toast_count_right_now(&page, ""), 1);

    page.mouse_move(5.0, 5.0);
    poll(|| toast_count_right_now(&page, ""))
        .timeout(8_000)
        .to_be(0);
}

fn click_goes_through() {
    let page = launch_page();
    raise(
        &page,
        &json!({ "title": "Saved", "message": "Column order saved.", "durationMs": 30_000 }),
    );
    expect(&toasts(&page)).to_have_count(1);
    assert!(
        !takes_clicks(&page, "toast-body"),
        "the body took the click"
    );
    assert!(
        !takes_clicks(&page, "toast-countdown"),
        "the line took the click"
    );
    assert!(
        takes_clicks(&page, "toast-dismiss"),
        "nobody can click on the X"
    );
}

fn opens_and_closes() {
    let page = launch_page();
    raise_that_opens(&page, 30_000);
    expect(&toasts(&page)).to_have_count(1);
    assert!(takes_clicks(&page, "toast-body"));
    page.get_by_test_id("toast-body").click();
    poll(|| is_set(&page, "__opened")).to_be(true);
    poll(|| toast_count_right_now(&page, "")).to_be(0);
}

fn opens_and_stays() {
    let page = launch_page();
    page.evaluate(
        r#"() => {
          window.__zustandStores.toast.getState().addToast({
            title: 'Automation failed', message: '"Fix login redirect": "Notify the channel" failed on Code Review.',
            persistent: true, onOpen: () => { window.__opened = true; },
            action: { label: 'Run again', icon: 'retry', onClick: () => { window.__ranAgain = true; } },
          });
        }"#,
    );
    expect(&toasts(&page)).to_have_count(1);
    page.get_by_test_id("toast-body").click();
    poll(|| is_set(&page, "__opened")).to_be(true);

    // A card that closes is gone a second after the click at the latest. Once this one has come and gone, that second is over.
    raise(
        &page,
        &json!({ "title": "Later toast", "message": "Closes by itself.", "durationMs": 1_500 }),
    );
    let later = toasts(&page).having_text("Later toast");
    expect(&later).to_have_count(1);
    expect(&later).that_goes().timeout(10_000).to_have_count(0);
    assert_eq!(toast_count_right_now(&page, ""), 1);
    assert!(!is_set(&page, "__ranAgain"));

    page.get_by_test_id("toast-action").click();
    poll(|| is_set(&page, "__ranAgain")).to_be(true);
}

fn closes_without_opening() {
    let page = launch_page();
    raise_that_opens(&page, 30_000);
    page.get_by_test_id("toast-dismiss").click();
    poll(|| toast_count_right_now(&page, "")).to_be(0);
    assert!(!is_set(&page, "__opened"));
}

fn under_the_settings() {
    let page = launch_page();
    raise_that_opens(&page, 60_000);
    expect(&toasts(&page)).to_have_count(1);

    open_settings(&page);
    let gate = page.locator("[data-toast-gate]");
    expect(&gate).to_have_attribute("data-toast-gate", "closed");
    assert!(
        !takes_clicks(&page, "toast-body"),
        "the card took a click under the settings"
    );
    assert!(
        !takes_clicks(&page, "toast-dismiss"),
        "the X took a click under the settings"
    );

    page.press("Escape");
    expect(&page.locator(SETTINGS)).to_have_count(0);
    expect(&gate).to_have_attribute("data-toast-gate", "open");
    assert!(takes_clicks(&page, "toast-dismiss"));
}

fn gate_closes_at_once() {
    let page = launch_page();
    raise_that_opens(&page, 60_000);
    let (x, y) = middle_of(&toasts(&page).first());
    page.mouse_move(x, y);

    // The pointer stands still from here on, so nothing may wait for a move of it.
    page.press("Control+Shift+S");
    page.locator(SETTINGS).wait_visible(5_000);
    page.mouse_click(x, y);
    assert!(
        !is_set(&page, "__opened"),
        "the click went through the settings to the card"
    );
    assert_eq!(toast_count_right_now(&page, ""), 1);
}

#[track_caller]
fn stop_motion(page: &Page) {
    page.evaluate("() => { document.documentElement.classList.add('no-motion'); }");
}

fn steps_without_motion() {
    let page = launch_page();
    let easing_of = |place: usize| {
        page.evaluate_with(
            r#"(place) => {
              const line = document.querySelectorAll('[data-testid="toast-countdown"] > div')[place];
              const animation = line?.getAnimations()[0];
              return animation ? String(animation.effect?.getTiming().easing) : null;
            }"#,
            place,
        )
    };
    raise(
        &page,
        &json!({ "title": "Moving", "message": "The line moves smoothly.", "durationMs": 30_000 }),
    );
    poll(|| easing_of(0)).to_be("linear");

    stop_motion(&page);
    raise(
        &page,
        &json!({ "title": "Stepping", "message": "The line steps.", "durationMs": 30_000 }),
    );
    poll(|| easing_of(1)).until(|easing| {
        easing
            .as_str()
            .is_some_and(|easing| easing.starts_with("steps(30"))
    });
}

fn time_without_motion() {
    let page = launch_page();
    stop_motion(&page);
    // The page takes the time between the two itself, so a slow computer cannot make it shorter.
    page.evaluate(
        r#"() => {
          window.__toastShownFor = null;
          let shownAt = null;
          new MutationObserver(() => {
            const isShown = document.querySelector('[data-testid="toast"]') !== null;
            if (isShown && shownAt === null) shownAt = performance.now();
            if (!isShown && shownAt !== null && window.__toastShownFor === null) window.__toastShownFor = performance.now() - shownAt;
          }).observe(document.body, { childList: true, subtree: true });
        }"#,
    );
    raise(
        &page,
        &json!({ "title": "Short", "message": "Closes by itself.", "durationMs": 2_000 }),
    );
    expect(&toasts(&page)).to_be_visible();
    let shown_for = || -> Option<f64> { page.read("() => window.__toastShownFor", ()) };
    let shown_for = poll(shown_for).timeout(15_000).until(Option::is_some);
    assert!(
        shown_for.is_some_and(|time| time > 1_800.0),
        "{shown_for:?}"
    );
}

fn in_its_own_window() {
    let how = Open {
        size: Some((1400, 900)),
        ..Open::default()
    };
    let page = open_app(
        &how,
        &["window.electronAPI.popOut.descriptor = { kind: 'monitor', params: {} };"],
    );
    page.get_by_test_id("popout-close").wait_visible(15_000);
    raise(
        &page,
        &json!({
            "title": "Couldn't reset session",
            "message": "The task is in Done.",
            "variant": "error",
            "durationMs": 30_000,
        }),
    );
    let toast = toasts(&page);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't reset session");
}
