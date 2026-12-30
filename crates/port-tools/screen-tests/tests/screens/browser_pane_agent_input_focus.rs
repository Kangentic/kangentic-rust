//! Without these a user who types while an agent works in a page loses half a sentence to that page or to the wrong agent, and nothing
//! on the screen says why the page takes no click.
//!
//! An agent's click gives the page the keyboard. The core catches what the user types there, the app sends it to where the user was,
//! and gives the keyboard back when the agent has ended. The page here has no real `<webview>`, so a test gives the element the focus.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::board::open_also;
use crate::browser_pane::{
    GUEST, PROJECT, SESSION, TASK, TITLE, column, guest, open, pane, request_open, reset_with_url,
    style,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[
    (
        "agent input focus guard > restores the user's focus after the drive ends",
        gives_the_keyboard_back,
    ),
    (
        "agent input focus guard > ignores a signal for a different guest in the same window",
        other_guest_ends,
    ),
    (
        "agent input focus guard > leaves focus alone when it never entered the pane",
        keyboard_never_left,
    ),
    (
        "agent input focus guard > routes an intercepted keystroke to the terminal the user was in",
        key_to_the_terminal,
    ),
    (
        "agent input focus guard > routes to the terminal the user was in, NOT the driven pane's own session",
        key_to_the_other_terminal,
    ),
    (
        "agent input focus guard > restores focus to the pane's NOTE INPUT after the drive ends",
        gives_the_note_back,
    ),
    (
        "agent input focus guard > routes an intercepted keystroke into the pane's NOTE INPUT when that is where the user was",
        keys_to_the_note,
    ),
    (
        "agent input focus guard > an intercepted Backspace deletes in the note input, and Enter is still dropped",
        backspace_and_enter,
    ),
    (
        "agent input focus guard > the user pressing plain Enter in the note input DOES send",
        enter_sends,
    ),
    (
        "agent input focus guard > does not route a keystroke for a different guest",
        key_of_another_guest,
    ),
    (
        "an agent drive is visible > says why in one sentence, centred on the bar row and clear of the bar in either bottom corner",
        says_why,
    ),
    (
        "an agent drive is visible > marks the pane on the FIRST call, with no threshold to cross",
        marks_at_once,
    ),
    (
        "an agent drive is visible > stays up across the gap between calls, instead of blinking per call",
        stays_between_calls,
    ),
    (
        "an agent drive is visible > a run of calls produces exactly ONE on and ONE off, never a strobe",
        never_blinks,
    ),
    (
        "an agent drive is visible > releases immediately when the user interrupts the agent",
        interrupted,
    ),
    (
        "an agent drive is visible > a run that winds down on its own keeps the slow fade",
        fades_slowly,
    ),
    (
        "an agent drive is visible > a drive for a DIFFERENT guest never marks this pane",
        other_guest_marks_nothing,
    ),
    (
        "an agent drive marks the pane, not the terminal > accents the right-panel border while driving, then reverts",
        border,
    ),
    (
        "an agent drive marks the pane, not the terminal > a drive for a DIFFERENT guest never accents this task's border",
        border_of_another_guest,
    ),
]);

/// The task in whose terminal the user types, while the agent works in the pane of the first one.
const VICTIM_TITLE: &str = "Victim Task";
const VICTIM_SESSION: &str = "sess-victim";
/// A guest that no pane here has.
const OTHER_GUEST: u32 = GUEST + 1;
/// What the terminal gets for Backspace.
const BACKSPACE: &str = "\u{7f}";

/// Where the label of an agent's work is, and the bar with the note.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Places {
    layer_center: f64,
    label_center: f64,
    label_middle: f64,
    bar_middle: f64,
    intersects: bool,
    left_gap: f64,
    right_gap: f64,
    reserve: f64,
}

#[track_caller]
fn open_board() -> Page {
    let page = open(&[include_str!("seeds/browser_pane_agent_input_focus.js")]);
    reset_with_url(&page);
    page
}

/// The task is open as a user opens it, and its pane has a guest that can take the focus.
#[track_caller]
fn open_pane() -> Page {
    let page = open_board();
    open_also(&page, TASK);
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(10_000);
    let is_in_terminal = || -> Value {
        page.evaluate(
            "() => document.activeElement?.classList.contains('xterm-helper-textarea') ?? false",
        )
    };
    poll(is_in_terminal).timeout(10_000).to_be(true);
    let_agent_open_pane(&page);
    page
}

/// An agent opens the pane of the first task. Without a window of the task nobody sees that.
#[track_caller]
fn let_agent_open_pane(page: &Page) {
    request_open(page, [PROJECT, TASK]);
    pane(page).wait_attached(10_000);
    guest(page).evaluate_with(
        "(element, guest) => {
          element.getWebContentsId = () => guest;
          element.tabIndex = -1;
          element.dispatchEvent(new Event('dom-ready'));
        }",
        GUEST,
    );
}

/// A field outside of the pane that is a terminal to the app, with the keyboard in it.
#[track_caller]
fn type_elsewhere(page: &Page) {
    page.evaluate(
        "() => {
          const input = document.createElement('input');
          input.id = 'guard-victim';
          input.className = 'xterm-helper-textarea';
          document.body.appendChild(input);
          input.focus();
        }",
    );
}

/// The core says that an agent works in a guest, or has ended.
#[track_caller]
fn tell(page: &Page, guest: u32, is_active: bool, reason: Option<&str>) {
    page.evaluate_with(
        "([guest, isActive, reason]) => { window.__mockBrowser.emitAgentInput(guest, isActive, reason); }",
        json!([guest, is_active, reason]),
    );
}

#[track_caller]
fn drive(page: &Page) {
    tell(page, GUEST, true, None);
}

#[track_caller]
fn release(page: &Page) {
    tell(page, GUEST, false, None);
}

/// An agent begins to work in the guest, which takes the keyboard. Then the user types these keys, and the core sends each on with the
/// guest that it caught it at. All of it is one step for the page.
#[track_caller]
fn drive_and_type(page: &Page, keys: &[(u32, &str)]) {
    page.evaluate_with(
        r#"([guest, keys]) => {
          window.__mockBrowser.emitAgentInput(guest, true);
          document.querySelector('[data-testid="browser-webview"]').focus();
          for (const [owner, key] of keys) window.__mockBrowser.emitUserKeyDuringDrive(owner, key);
        }"#,
        json!([GUEST, keys]),
    );
}

/// One more key of the user.
#[track_caller]
fn type_on(page: &Page, key: &str) {
    page.evaluate_with(
        "([guest, key]) => { window.__mockBrowser.emitUserKeyDuringDrive(guest, key); }",
        json!([GUEST, key]),
    );
}

/// The id of the element with the keyboard, or its kind when it has none.
#[track_caller]
fn active_element(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const active = document.activeElement;
          return active ? active.id || active.tagName : null;
        }",
    )
}

/// All that went to a terminal: the session and the text.
#[track_caller]
fn writes(page: &Page) -> Vec<(String, String)> {
    page.read(
        "() => window.electronAPI.sessions.__writeCalls.map((call) => [call.sessionId, call.payload])",
        (),
    )
}

fn has_text(writes: &[(String, String)], text: &str) -> bool {
    writes.iter().any(|(_, written)| written == text)
}

/// The app looks at the focus once more 150 ms after an agent has ended. This goes on well after that, by the clock of the page.
#[track_caller]
fn pass_the_last_look(page: &Page) {
    let start = page.evaluate("() => performance.now()");
    page.wait_for_function("(start) => performance.now() - start >= 400", start, 5_000);
}

fn note(page: &Page) -> Locator {
    page.get_by_test_id("browser-note-input")
}

fn send(page: &Page) -> Locator {
    page.get_by_test_id("browser-send")
}

fn send_error(page: &Page) -> Locator {
    page.get_by_test_id("browser-send-error")
}

/// What lies over the page while an agent works in it. It is always there, and transparent when nobody does.
fn veil(page: &Page) -> Locator {
    page.get_by_test_id("browser-agent-driving")
}

#[track_caller]
fn expect_driving(page: &Page, is_driving: &str) {
    expect(&veil(page)).to_have_attribute("data-driving", is_driving);
}

/// The app takes the agent's work for over 5 s after its last call.
#[track_caller]
fn expect_end_of_run(page: &Page) {
    expect(&veil(page))
        .timeout(8_000)
        .to_have_attribute("data-driving", "false");
}

#[track_caller]
fn settle_idle(page: &Page) {
    release(page);
    if veil(page).count() > 0 {
        expect_end_of_run(page);
    }
}

#[track_caller]
fn open_idle_pane() -> Page {
    let page = open_pane();
    settle_idle(&page);
    page
}

/// One call of an agent, which is over when this returns.
#[track_caller]
fn one_call(page: &Page) {
    page.evaluate_with(
        "(guest) => new Promise((resolve) => {
          window.__mockBrowser.emitAgentInput(guest, true);
          setTimeout(() => {
            window.__mockBrowser.emitAgentInput(guest, false);
            resolve();
          }, 120);
        })",
        GUEST,
    );
}

/// How long the veil takes to come or go.
#[track_caller]
fn fade_time(page: &Page) -> f64 {
    let time = veil(page)
        .evaluate("(element) => parseFloat(getComputedStyle(element).transitionDuration) * 1000");
    time.as_f64().expect("a number of milliseconds")
}

fn gives_the_keyboard_back() {
    let page = open_pane();
    type_elsewhere(&page);

    drive_and_type(&page, &[]);
    assert_eq!(active_element(&page), "WEBVIEW");

    // While the agent works the page keeps the keyboard. Else what the agent types would land nowhere. The veil takes longer to come
    // than the app takes for its last look, so it would have taken the keyboard back by now.
    expect(&veil(&page)).to_have_css("opacity", "1");
    assert_eq!(active_element(&page), "WEBVIEW");

    release(&page);

    poll(|| active_element(&page)).to_be("guard-victim");
}

fn other_guest_ends() {
    let page = open_pane();
    type_elsewhere(&page);

    page.evaluate_with(
        r#"(other) => {
          window.__mockBrowser.emitAgentInput(other, true);
          document.querySelector('[data-testid="browser-webview"]').focus();
          window.__mockBrowser.emitAgentInput(other, false);
        }"#,
        OTHER_GUEST,
    );

    pass_the_last_look(&page);
    assert_eq!(active_element(&page), "WEBVIEW");
}

fn keyboard_never_left() {
    let page = open_pane();
    type_elsewhere(&page);

    page.evaluate_with(
        "(guest) => {
          window.__mockBrowser.emitAgentInput(guest, true);
          window.__mockBrowser.emitAgentInput(guest, false);
        }",
        GUEST,
    );

    pass_the_last_look(&page);
    assert_eq!(active_element(&page), "guard-victim");
}

fn key_to_the_terminal() {
    let page = open_pane();
    type_elsewhere(&page);

    drive_and_type(&page, &[(GUEST, "q")]);

    poll(|| writes(&page)).until(|writes| has_text(writes, "q"));
}

/// The user types in the terminal of one task while an agent works in the pane of another, which has a terminal of its own. Only with
/// two of them can a key go to the wrong one.
fn key_to_the_other_terminal() {
    let page = open_board();
    // A real terminal with the real focus. The app keeps where the user is only for one of those.
    column(&page)
        .locator(&format!("text={VICTIM_TITLE}"))
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .having_text(VICTIM_TITLE)
        .first()
        .wait_visible(10_000);
    let is_in_victim = || -> Value {
        page.evaluate_with(
            r#"(title) => {
              const active = document.activeElement;
              if (!active?.classList.contains('xterm-helper-textarea')) return false;
              const dialog = active.closest('[data-testid="task-detail-dialog"]');
              return dialog?.querySelector('[data-testid="task-detail-titlebar"]')?.textContent?.includes(title) ?? false;
            }"#,
            VICTIM_TITLE,
        )
    };
    poll(is_in_victim).timeout(10_000).to_be(true);

    let_agent_open_pane(&page);

    // The new terminal could still take the keyboard as it arrives, so this waits until none does any more.
    expect(&page.get_by_test_id("terminal-replay-veil")).to_have_count(0);
    settle_frames(&page, 2);
    assert_eq!(is_in_victim(), true);

    drive_and_type(&page, &[(GUEST, "q")]);

    let wanted = (VICTIM_SESSION.to_owned(), "q".to_owned());
    poll(|| writes(&page)).until(|writes| writes.contains(&wanted));
    let writes = writes(&page);
    assert!(
        !writes.iter().any(|(session, _)| session == SESSION),
        "the agent in the pane got what the user typed: {writes:?}"
    );
}

/// The note is inside the pane, and the user can lose the keyboard from there too.
fn gives_the_note_back() {
    let page = open_pane();
    note(&page).click();

    drive_and_type(&page, &[]);
    assert_eq!(active_element(&page), "WEBVIEW");

    release(&page);

    let test_id = || -> Value {
        page.evaluate("() => document.activeElement?.getAttribute('data-testid') ?? null")
    };
    poll(test_id).to_be("browser-note-input");
}

fn keys_to_the_note() {
    let page = open_pane();
    let note = note(&page);
    note.click();
    note.fill("fix ");

    drive_and_type(
        &page,
        &[(GUEST, "t"), (GUEST, "h"), (GUEST, "i"), (GUEST, "s")],
    );

    expect(&note).to_have_value("fix this");
    // Words for a note must never run in a terminal.
    let writes = writes(&page);
    assert!(!has_text(&writes, "t"), "{writes:?}");
}

/// Enter in the note sends it with a picture of the page. A user who meant the page would send half a note, and cannot take it back.
fn backspace_and_enter() {
    let page = open_pane();
    let note = note(&page);
    note.click();
    note.fill("typo!");

    drive_and_type(&page, &[(GUEST, BACKSPACE)]);
    expect(&note).to_have_value("typo");

    type_on(&page, "\r");

    // Once this later key has arrived, the Enter has too. Had it sent the note, the button would be disabled now or an error shown.
    type_on(&page, "q");
    expect(&note).to_have_value("typoq");
    settle_frames(&page, 2);
    expect(&send(&page)).to_be_enabled();
    expect(&send_error(&page)).not().to_be_visible();
    expect(&note).to_have_value("typoq");
}

/// Dictation ends a note with a plain Enter, and the tip of the button promises it.
fn enter_sends() {
    let page = open_pane();
    let note = note(&page);
    note.click();
    note.fill("send me");
    expect(&send(&page)).to_have_accessible_description(pattern(
        r"^Send to agent\s+Enter in the note also sends$",
        "",
    ));

    page.press("Enter");

    // There is no real page to take a picture of, so the error shows that it was sent.
    expect(&send_error(&page)).to_be_visible();
}

fn key_of_another_guest() {
    let page = open_pane();
    type_elsewhere(&page);

    drive_and_type(&page, &[(OTHER_GUEST, "z")]);

    // This one goes the same way and is later. Once it has arrived, the other one would have too.
    type_on(&page, "y");
    poll(|| writes(&page)).until(|writes| has_text(writes, "y"));
    let writes = writes(&page);
    assert!(!has_text(&writes, "z"), "{writes:?}");
}

/// The bar with the note, which knows the corner it is in.
fn bar(page: &Page) -> Locator {
    page.locator("[data-corner]")
}

/// Drags the bar by its grip into a corner, as a user does.
#[track_caller]
fn drag_bar_to(page: &Page, corner: &str) {
    let grip = page.get_by_test_id("annotation-bar-grip").bounding_box();
    let bounds = page.locator("[data-annotation-bar-bounds]").bounding_box();
    let across = if corner == "bottom-left" { 0.1 } else { 0.9 };
    let down = if corner == "top-right" { 0.1 } else { 0.9 };
    let (x, y) = grip.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(
        bounds.x + bounds.width * across,
        bounds.y + bounds.height * down,
        8,
    );
    page.mouse_up();
    expect(&bar(page)).to_have_attribute("data-corner", corner);
}

/// All read at once, so that they belong to one frame.
#[track_caller]
fn places(page: &Page) -> Places {
    page.read(
        r#"() => {
          const box = (selector) => document.querySelector(selector).getBoundingClientRect();
          const layer = box('[data-testid="browser-agent-driving"]');
          const label = box('[data-testid="browser-agent-driving-label"]');
          const bar = box('[data-corner]');
          const overlapWidth = Math.min(label.right, bar.right) - Math.max(label.left, bar.left);
          const overlapHeight = Math.min(label.bottom, bar.bottom) - Math.max(label.top, bar.top);
          return {
            layerCenter: layer.left + layer.width / 2,
            labelCenter: label.left + label.width / 2,
            labelMiddle: label.top + label.height / 2,
            barMiddle: bar.top + bar.height / 2,
            intersects: overlapWidth > 0 && overlapHeight > 0,
            leftGap: label.left - layer.left,
            rightGap: layer.right - label.right,
            reserve: bar.width + 8,
          };
        }"#,
        (),
    )
}

#[track_caller]
fn assert_centered(places: &Places) {
    let apart = (places.label_center - places.layer_center).abs();
    assert!(apart < 2.0, "{places:?}");
}

#[track_caller]
fn assert_clear_of_bar(places: &Places) {
    assert!(!places.intersects, "{places:?}");
}

/// Each run of the agent ends only 5 s after its last call, and this has five of them.
fn says_why() {
    set_timeout(90_000);
    let page = open_idle_pane();
    let label = page.get_by_test_id("browser-agent-driving-label");

    for corner in ["bottom-right", "bottom-left"] {
        drag_bar_to(&page, corner);

        tell(&page, GUEST, true, Some("measuring canvas board heights"));
        expect_driving(&page, "true");
        expect(&label).to_have_text("Agent is measuring canvas board heights");
        expect(&bar(&page)).to_have_attribute("data-corner", corner);
        let seen = places(&page);
        assert_centered(&seen);
        let apart = (seen.label_middle - seen.bar_middle).abs();
        assert!(apart < 2.0, "{seen:?}");
        assert_clear_of_bar(&seen);

        // A reason too long for the place is cut, and never lies under the bar.
        settle_idle(&page);
        tell(&page, GUEST, true, Some("checking ".repeat(30).trim()));
        expect_driving(&page, "true");
        let seen = places(&page);
        assert!(seen.left_gap >= seen.reserve - 1.0, "{seen:?}");
        assert!(seen.right_gap >= seen.reserve - 1.0, "{seen:?}");
        assert_centered(&seen);
        assert_clear_of_bar(&seen);

        settle_idle(&page);
    }

    settle_idle(&page);
    drive(&page);
    expect_driving(&page, "true");
    expect(&label).to_have_text("Agent is driving");

    settle_idle(&page);
    drag_bar_to(&page, "top-right");
}

/// The page takes no click from the first call on, so the mark that says why has to come with that call too.
fn marks_at_once() {
    set_timeout(30_000);
    let page = open_idle_pane();
    let guest = guest(&page);
    let veil = veil(&page);
    let block = page.get_by_test_id("browser-agent-blocking");
    let pointer = |element: &Locator| style(element, "pointerEvents");
    assert_eq!(pointer(&guest), "auto");

    drive(&page);

    expect_driving(&page, "true");
    expect(&veil).to_be_visible();
    // A color alone looks like a page that loads, and not everybody sees it.
    expect(&veil).to_contain_text("Agent is driving");

    // On a white page the veil is hard to see, and the ring that moves is not.
    let motion = veil.evaluate(
        "(element) => {
          const ring = element.querySelector('.kng-drive-pulse');
          if (!ring) return null;
          const style = getComputedStyle(ring);
          return {
            name: style.animationName,
            duration: Math.round(parseFloat(style.animationDuration) * 1000),
            count: style.animationIterationCount,
          };
        }",
    );
    assert!(!motion.is_null(), "the veil has no ring");
    assert_ne!(motion["name"], "none");
    assert_eq!(motion["count"], "infinite");
    // In step with all other marks of work.
    assert_eq!(motion["duration"], 1_400);

    expect(&block).to_have_attribute("data-blocking", "true");
    assert_eq!(pointer(&guest), "none");

    // A click into the page would give it the keyboard, and what the user types next would be lost. The guest itself has to let go of
    // the pointer too, because it does not always heed what lies over it. The veil never takes it, because it is there a while longer.
    assert_eq!(pointer(&block), "auto");
    assert_eq!(pointer(&veil), "none");
    assert_eq!(pointer(&guest), "none");

    // The agent thinks for about a second before its next call, and all of it has to stay meanwhile.
    release(&page);
    pause(900);
    expect(&block).to_have_attribute("data-blocking", "true");
    expect_driving(&page, "true");
    assert_eq!(pointer(&guest), "none");

    expect_end_of_run(&page);

    // The browser goes on drawing a motion that is transparent, and each open pane would have one.
    let rings = veil.evaluate("(element) => element.querySelectorAll('.kng-drive-pulse').length");
    assert_eq!(rings, 0);
    assert_eq!(pointer(&guest), "auto");
    assert_eq!(pointer(&block), "none");
}

fn stays_between_calls() {
    let page = open_idle_pane();
    one_call(&page);
    one_call(&page);
    expect_driving(&page, "true");

    // An agent thinks for a second or more between two calls.
    let went_away = page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="browser-agent-driving"]');
          if (!element) throw new Error('there is no veil');
          return new Promise((resolve) => {
            let isGone = false;
            const observer = new MutationObserver(() => {
              if (element.getAttribute('data-driving') === 'false') isGone = true;
            });
            observer.observe(element, { attributes: true, attributeFilter: ['data-driving'] });
            setTimeout(() => { observer.disconnect(); resolve(isGone); }, 1800);
          });
        }"#,
    );

    assert_eq!(went_away, false);
    expect_driving(&page, "true");
}

/// Six calls with a pause after each, as an agent makes them. The page keeps each change, because a veil that blinks looks at the end
/// like one that stayed.
fn never_blinks() {
    let page = open_idle_pane();

    page.evaluate_with(
        r#"(guest) => {
          const element = document.querySelector('[data-testid="browser-agent-driving"]');
          if (!element) throw new Error('there is no veil');
          const seen = [];
          const observer = new MutationObserver(() => {
            const now = element.getAttribute('data-driving') ?? '';
            if (seen[seen.length - 1] !== now) seen.push(now);
          });
          observer.observe(element, { attributes: true, attributeFilter: ['data-driving'] });
          let calls = 0;
          const call = () => {
            window.__mockBrowser.emitAgentInput(guest, true);
            setTimeout(() => window.__mockBrowser.emitAgentInput(guest, false), 120);
            calls += 1;
            if (calls < 6) setTimeout(call, 700);
          };
          call();
          setTimeout(() => { observer.disconnect(); window.__veilChanges = seen; }, 5200);
        }"#,
        GUEST,
    );
    page.wait_for_function("() => window.__veilChanges !== undefined", (), 8_000);

    let changes: Vec<String> = page.read("() => window.__veilChanges", ());
    assert_eq!(changes, ["true"]);
}

/// An agent that the user has stopped makes no next call, so nothing is left to wait for.
fn interrupted() {
    let page = open_idle_pane();
    one_call(&page);
    one_call(&page);
    expect_driving(&page, "true");

    let time: f64 = page.read(
        r#"(session) => {
          const element = document.querySelector('[data-testid="browser-agent-driving"]');
          if (!element) throw new Error('there is no veil');
          const start = performance.now();
          return new Promise((resolve) => {
            const end = () => { observer.disconnect(); resolve(performance.now() - start); };
            const observer = new MutationObserver(() => {
              if (element.getAttribute('data-driving') === 'false') end();
            });
            observer.observe(element, { attributes: true, attributeFilter: ['data-driving'] });
            setTimeout(end, 3000);
            window.__mockFireActivity(session, 'idle', null);
          });
        }"#,
        SESSION,
    );

    assert!(time < 600.0, "the veil went away after {time} ms");
    assert_eq!(style(&guest(&page), "pointerEvents"), "auto");
    // A veil that goes slowly would still tell the user to keep off a page that takes clicks again.
    let fade = fade_time(&page);
    assert!(fade <= 150.0, "it takes {fade} ms to go");
}

/// Nobody stopped anything here, so the veil ends gently.
fn fades_slowly() {
    let page = open_idle_pane();
    one_call(&page);
    one_call(&page);
    expect_driving(&page, "true");

    release(&page);
    expect_end_of_run(&page);

    assert_eq!(fade_time(&page), 500.0);
}

fn other_guest_marks_nothing() {
    let page = open_idle_pane();

    tell(&page, OTHER_GUEST, true, None);

    // A veil would come at once and stay.
    settle_frames(&page, 2);
    expect_driving(&page, "false");
}

/// The window of the first task.
fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
        .having_text(TITLE)
        .first()
}

fn border() {
    let page = open_pane();
    release(&page);
    let panel = dialog(&page).get_by_test_id("task-detail-right-panel");
    // The terminal gets what the user types all the while, so it must never look as if it did not.
    let terminal = dialog(&page).get_by_test_id("task-detail-terminal-dim");
    expect(&panel)
        .timeout(8_000)
        .to_have_class(pattern("border-edge", ""));
    assert_eq!(style(&terminal, "opacity"), "1");

    drive(&page);
    expect(&panel)
        .timeout(4_000)
        .to_have_class(pattern("border-accent", ""));
    assert_eq!(style(&terminal, "opacity"), "1");

    release(&page);
    expect(&panel)
        .timeout(8_000)
        .to_have_class(pattern("border-edge", ""));
}

fn border_of_another_guest() {
    let page = open_pane();

    tell(&page, OTHER_GUEST, true, None);

    settle_frames(&page, 2);
    expect(&dialog(&page).get_by_test_id("task-detail-right-panel"))
        .to_have_class(pattern("border-edge", ""));
}
