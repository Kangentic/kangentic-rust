//! How a notice behaves, whoever raised it. Without this one can go before it is read, take a click that was meant for what lies under
//! it, or stay when it should go.
//!
//! One with a time has a line that runs down, and the pointer on it stops the time. One that stays has a button. A card about one thing
//! opens it on a click. While a dialog, the settings or the search are open, only its X and Copy take a click, and the keyboard stays
//! where it was. A press on a notice never closes what lies under it.
use serde_json::{Value, json};

use crate::app::{
    create_project, launch_page, launch_seeded, open_app, open_settings, run_id, settle_frames,
};
use crate::board::{create_task, let_any_close_finish, toast_count_right_now};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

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
        "toast behavior > a card takes no click while the settings panel is open, its X does, and the card does again once it closes",
        under_the_settings,
    ),
    (
        "toast behavior > the X and Copy work over a New Task with typed text, and typing carries on in the same field",
        buttons_over_typed_text,
    ),
    (
        "toast behavior > a click on a toast's text leaves the overlay under it open, and a click beside the toast closes it",
        text_over_a_backdrop,
    ),
    (
        "toast behavior > a click on a toast's text leaves a full-size image preview open, and a click beside the toast closes it",
        text_over_a_picture,
    ),
    (
        "toast behavior > the action button and the card do nothing while a dialog is open, by mouse or keyboard, and work again once it closes",
        action_under_a_dialog,
    ),
    (
        "toast behavior > the X works over a dialog portaled to the body",
        over_a_dialog_of_the_settings,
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

/// Keeps what the page copies, and leaves the clipboard of the computer alone.
#[track_caller]
fn keep_copies(page: &Page) {
    page.evaluate(
        "() => {
          const copied = [];
          window.__copiedTexts = copied;
          Object.defineProperty(navigator, 'clipboard', {
            configurable: true, value: { writeText: async (text) => { copied.push(text); } },
          });
        }",
    );
}

#[track_caller]
fn copies(page: &Page) -> Vec<String> {
    page.read("() => window.__copiedTexts", ())
}

fn copy_button() {
    let page = launch_page();
    keep_copies(&page);
    let copied = || copies(&page);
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
        takes_clicks(&page, "toast-dismiss"),
        "nobody can click on the X over the settings"
    );

    page.press("Escape");
    expect(&page.locator(SETTINGS)).to_have_count(0);
    expect(&gate).to_have_attribute("data-toast-gate", "open");
    assert!(takes_clicks(&page, "toast-body"));
}

/// Clicks with the mouse, whatever lies on top there. `click` of a locator would wait for a part that is covered or off.
#[track_caller]
fn click_place_of(page: &Page, part: &Locator) {
    let (x, y) = middle_of(part);
    page.mouse_click(x, y);
}

/// Raises one that stays and does nothing.
#[track_caller]
fn raise_that_stays(page: &Page) -> Locator {
    raise(
        page,
        &json!({ "title": "Update ready", "message": "Version 9.9.9 is ready.", "persistent": true }),
    );
    let toast = toasts(page);
    expect(&toast).to_have_count(1);
    toast
}

/// Opens the form for a new task, with the keyboard in its title.
#[track_caller]
fn open_new_task(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    let title = page.locator(r#"input[placeholder="Task title"]"#);
    expect(&title).to_be_visible();
    title.click();
    title
}

/// The app with a project.
#[track_caller]
fn launch_with_project() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Toast {}", run_id()));
    page
}

const COMMAND_BACKDROP: &str = "command-window-backdrop";

/// Whether a press at this place lands on the backdrop itself: on what lies around the content or beside it, and on no part of the content.
#[track_caller]
fn is_backdrop_at(page: &Page, content: &str, (x, y): (f64, f64)) -> bool {
    page.read(
        r#"({ content, beside, x, y }) => {
          const inside = document.querySelector(`[data-testid="${content}"]`);
          const hit = document.elementFromPoint(x, y);
          if (!inside || !hit || inside.contains(hit)) return false;
          return hit.contains(inside) || hit.getAttribute('data-testid') === beside;
        }"#,
        json!({ "content": content, "beside": COMMAND_BACKDROP, "x": x, "y": y }),
    )
}

fn buttons_over_typed_text() {
    set_timeout(30_000);
    let page = launch_with_project();
    keep_copies(&page);
    let title = open_new_task(&page);
    page.type_text("Fix login");
    raise(
        &page,
        &json!({
            "title": "Update failed",
            "message": "The download stopped.",
            "variant": "error",
            "persistent": true,
        }),
    );
    let toast = toasts(&page);
    expect(&toast).to_have_count(1);

    click_place_of(&page, &toast.get_by_test_id("toast-copy"));
    poll(|| copies(&page)).to_be(vec!["Update failed\nThe download stopped."]);
    page.type_text(" redirect");

    // One that just misses the X lands on the backdrop, and the field keeps the keyboard.
    let missed = middle_of(&toast);
    assert!(is_backdrop_at(&page, "new-task-dialog", missed));
    page.mouse_click(missed.0, missed.1);
    expect(&title).to_be_focused();

    click_place_of(&page, &toast.get_by_test_id("toast-dismiss"));
    poll(|| toast_count_right_now(&page, "")).to_be(0);
    page.type_text(" loop");
    expect(&title).to_have_value("Fix login redirect loop");
    expect(&title).to_be_focused();
    expect(&page.get_by_text("Discard unsaved changes?")).to_have_count(0);
}

/// Each of these closes on a click on its own backdrop. The text of a notice lets the press through to that backdrop.
fn text_over_a_backdrop() {
    set_timeout(45_000);
    let page = launch_with_project();
    let toast = raise_that_stays(&page);
    let overlays: [(&str, &dyn Fn()); 4] = [
        ("new-task-dialog", &|| {
            open_new_task(&page);
        }),
        ("settings-panel", &|| open_settings(&page)),
        ("search-palette-card", &|| {
            page.get_by_test_id("open-search-button").click();
        }),
        ("command-terminal-panel", &|| page.press("Control+Shift+P")),
    ];
    for (content, open) in overlays {
        open();
        let overlay = page.get_by_test_id(content);
        expect(&overlay).to_be_visible();
        let on_toast = middle_of(&toast);
        // What covers the page while it fades in is not the backdrop yet.
        poll(|| is_backdrop_at(&page, content, on_toast)).to_be(true);
        page.mouse_click(on_toast.0, on_toast.1);
        settle_frames(&page, 2);
        let_any_close_finish(&page);
        assert!(
            overlay.is_visible(),
            "the click on the toast closed {content}"
        );

        // The same backdrop, clear of the notice.
        let beside = (on_toast.0, 90.0);
        assert!(is_backdrop_at(&page, content, beside), "{content}");
        page.mouse_click(beside.0, beside.1);
        expect(&overlay).to_have_count(0);
        assert_eq!(toast_count_right_now(&page, ""), 1, "{content}");
    }
}

/// Pastes a picture of one pixel into a description and opens it at full size.
#[track_caller]
fn open_picture(page: &Page, description: &str) -> Locator {
    page.get_by_test_id(description).evaluate(
        "(element) => {
          const picture = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
          const bytes = Uint8Array.from(atob(picture), (character) => character.charCodeAt(0));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([bytes], 'shot.png', { type: 'image/png' }));
          element.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }",
    );
    page.get_by_test_id("attachment-open").click();
    let picture = page.get_by_test_id("attachment-preview-overlay");
    expect(&picture).to_be_visible();
    picture
}

/// Every form that takes files shows a picture this way.
fn text_over_a_picture() {
    set_timeout(45_000);
    let page = launch_with_project();
    create_task(&page, "With a picture", "");
    // It tells that the task was made. That notice goes first, because one that goes later moves the others.
    toasts(&page).get_by_test_id("toast-dismiss").click();
    poll(|| toast_count_right_now(&page, "")).to_be(0);
    let toast = raise_that_stays(&page);
    let expect_kept = |description: &str| {
        let picture = open_picture(&page, description);
        let (x, y) = middle_of(&toast);
        page.mouse_click(x, y);
        // It closes without a motion, so two frames are enough to see that it did.
        settle_frames(&page, 2);
        assert!(picture.is_visible(), "a click on the toast closed it");

        // A press that begins on the notice and slips off it.
        page.mouse_move(x, y);
        page.mouse_down();
        page.mouse_move(x, 200.0);
        page.mouse_up();
        settle_frames(&page, 2);
        assert!(picture.is_visible(), "a press that slipped off closed it");

        page.mouse_click(x, 200.0);
        expect(&picture).to_have_count(0);
    };
    let discard = |dialog: &str| {
        page.press("Escape");
        page.locator("button").having_text("Discard").click();
        expect(&page.get_by_test_id(dialog)).to_have_count(0);
    };

    open_new_task(&page);
    expect_kept("task-description");
    discard("new-task-dialog");

    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("new-backlog-task-btn").click();
    expect_kept("backlog-task-description");
    discard("new-backlog-task-dialog");

    page.get_by_test_id("view-toggle-board").click();
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=With a picture")
        .click();
    let window = page.get_by_test_id("task-detail-dialog");
    expect(&window).to_be_visible();
    expect_kept("task-description");
    expect(&window).to_be_visible();
}

fn action_under_a_dialog() {
    set_timeout(30_000);
    let page = launch_with_project();
    page.evaluate(
        r#"() => {
          window.__zustandStores.toast.getState().addToast({
            title: 'Automation failed', message: '"Fix login redirect": "Notify the channel" failed on Code Review.',
            persistent: true, onOpen: () => { window.__opened = true; },
            action: { label: 'Run again', icon: 'retry', onClick: () => { window.__ranAgain = true; } },
          });
        }"#,
    );
    let action = page.get_by_test_id("toast-action");
    expect(&action).to_be_visible();
    let opacity = || {
        let opacity = action.evaluate("(element) => Number(getComputedStyle(element).opacity)");
        opacity.as_f64().expect("a number")
    };
    let takes_keyboard = || {
        action.evaluate(
            "(element) => {
              element.focus();
              return document.activeElement === element;
            }",
        )
    };
    assert!(opacity() >= 1.0, "it was grey before the dialog");
    assert_eq!(takes_keyboard(), true);

    let title = open_new_task(&page);
    click_place_of(&page, &action);
    click_place_of(&page, &page.get_by_test_id("toast-body"));
    expect(&title).to_be_visible();
    assert_eq!(takes_keyboard(), false, "the button took the keyboard");
    poll(opacity).until(|opacity| *opacity < 1.0);
    assert!(!is_set(&page, "__ranAgain"));
    assert!(!is_set(&page, "__opened"));

    page.press("Escape");
    expect(&title).to_have_count(0);
    page.get_by_test_id("toast-body").click();
    poll(|| is_set(&page, "__opened")).to_be(true);
    action.click();
    poll(|| is_set(&page, "__ranAgain")).to_be(true);
}

/// Such a dialog lies at the end of the page, after the notices. Where both are as high, its backdrop covers the X.
fn over_a_dialog_of_the_settings() {
    let page = launch_page();
    let toast = raise_that_stays(&page);
    open_settings(&page);
    page.get_by_test_id("settings-tab-workflows").click();
    page.get_by_test_id("workflow-agent-prompt-expand").click();
    let dialog = page.get_by_test_id("workflow-agent-prompt-dialog");
    expect(&dialog).to_be_visible();
    assert!(
        takes_clicks(&page, "toast-dismiss"),
        "the dialog's backdrop covers the X"
    );
    click_place_of(&page, &toast.get_by_test_id("toast-dismiss"));
    poll(|| toast_count_right_now(&page, "")).to_be(0);
    expect(&dialog).to_be_visible();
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
