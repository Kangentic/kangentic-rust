//! Talking into the fields of the app and into the terminal: what is typed there while somebody talks, what is left at the end, and
//! where the chip is meanwhile.
use serde_json::{Value, json};

use super::talk::{
    BY_KEY, CODE_REVIEW, FINAL, HEARD, NOTHING, SHOWN, Talk, board_search, known, steer,
};
use super::{App, LONG_CASE, SENDING, WAIT};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::steps::set_timeout;
use crate::values::assert_matches;

const CHIP: &str = r#"[data-testid="dictation-live-chip"]"#;
const PANE: &str = r#"[data-testid="browser-pane"]"#;

/// The place is taken once, as the key goes down. Each new version of a sentence is written over the last one.
pub fn partials_replace() {
    let app = App::with_pane(BY_KEY);
    let note = app.note();
    note.click();
    note.fill("note: ");

    app.hold();
    for (heard, shown) in [
        ("FIX", "note: Fix"),
        ("FIX THE", "note: Fix the"),
        (HEARD, "note: Fix the spacing"),
    ] {
        app.hears(heard);
        expect(&note).to_have_value(shown);
    }
    app.let_go();
    expect(&note).to_have_value(format!("note: {FINAL}"));
}

pub fn inserts_and_does_not_send() {
    set_timeout(LONG_CASE);
    let app = App::with_pane(BY_KEY);
    let note = app.note();
    note.click();
    app.hold();

    // The note is the last row of its pane, so the chip has no room below it.
    expect(&app.chip()).to_be_visible();
    expect(&app.chip()).to_have_attribute("data-placement", "above");
    let [chip, field, pane] = app.edges([CHIP, r#"[data-testid="browser-note-input"]"#, PANE]);
    assert!(
        chip.bottom <= field.top,
        "it covers the note: {chip:?} {field:?}"
    );
    assert!(chip.left >= pane.left - 1.0, "{chip:?} {pane:?}");
    assert!(chip.right <= pane.right + 1.0, "{chip:?} {pane:?}");

    assert_eq!(app.target(), "input");
    app.hears(HEARD);
    expect(&note).to_have_value(SHOWN);
    assert_eq!(app.typed_in_terminals(), NOTHING);
    // The same words once more change nothing.
    app.hears(HEARD);
    expect(&note).to_have_value(SHOWN);

    app.let_go();
    expect(&note).to_have_value(FINAL);
    // Then the user sends it. If letting go had sent it too, that would be there before this one or beside it.
    settle_frames(&app.page, 2);
    assert_eq!(app.sent(), NOTHING);
    expect(&note).to_have_value(FINAL);
    note.press("Enter");
    poll(|| app.sent().len()).to_be(1);
    expect(&note).to_have_value("");
    assert_eq!(app.sent().len(), 1);
    expect(&app.page.get_by_test_id("browser-send-error"))
        .not()
        .to_be_visible();
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

pub fn sends() {
    set_timeout(LONG_CASE);
    let app = App::with_pane(SENDING);
    let note = app.note();
    note.click();
    app.hold();

    // The chip says the same for a terminal, so only the kind tells that the note was taken.
    assert_eq!(app.target(), "input");
    let chip = app.chip();
    expect(&chip.get_by_text_exactly("Listening")).to_be_visible();
    expect(&chip.get_by_text_exactly("Release to send")).to_be_visible();
    expect(&chip.get_by_test_id("dictation-recording-dot"))
        .to_have_attribute("data-tone", "active");

    app.hears(HEARD);
    app.let_go();
    // What the agent gets counts, and not what the field shows. Enter comes right after the text, and a note that was sent too early
    // would be the one from before.
    let sent = poll(|| app.sent()).until(|sent| sent.len() == 1);
    assert_eq!(sent[0], FINAL);
    expect(&note).to_have_value("");
    expect(&app.page.get_by_test_id("browser-send-error"))
        .not()
        .to_be_visible();
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

/// A change that never types into a terminal would pass all that look at a field.
pub fn goes_to_the_terminal() {
    let app = App::with_pane(BY_KEY);
    app.focus_terminal();
    app.hold();
    assert_eq!(app.target(), "terminal");
    app.hears(HEARD);
    poll(|| app.typed_in_terminals()).until(|typed| typed.iter().any(|text| text == SHOWN));
    expect(&app.note()).to_have_value("");
    app.let_go();
}

/// The middle of the window is the line between terminal and pane, so a chip in the middle would cover the controls of the pane.
pub fn chip_in_the_terminal() {
    let app = App::with_pane(BY_KEY);
    app.focus_terminal();
    app.hold();
    assert_eq!(app.target(), "terminal");
    expect(&app.chip()).to_be_visible();

    let terminal = r#"[data-testid="task-detail-dialog"] .xterm"#;
    let [chip, terminal, pane] = app.edges([CHIP, terminal, PANE]);
    assert!(chip.left >= terminal.left - 1.0, "{chip:?} {terminal:?}");
    assert!(chip.right <= terminal.right + 1.0, "{chip:?} {terminal:?}");
    assert!(chip.right <= pane.left + 1.0, "{chip:?} {pane:?}");
    app.let_go();
}

/// The hidden field of a terminal is at its cursor, but only while the cursor shows. An agent hides it, and then the field jumps as soon
/// as something is typed. A chip that followed it would slide over the pane at the start of each sentence.
pub fn chip_stays() {
    let app = App::with_pane(BY_KEY);
    app.focus_terminal();
    app.hold();
    assert_eq!(app.target(), "terminal");
    let chip = app.chip();
    expect(&chip).to_be_visible();
    let before = chip.try_bounding_box();

    let hidden_field = app
        .page
        .locator(r#"[data-testid="task-detail-dialog"] .xterm-helper-textarea"#)
        .first();
    // It gets a size too, because a place without one is no place to follow. All in one turn, before the terminal moves it again.
    let moved = hidden_field.evaluate(
        "(field) => {
          const was = field.getBoundingClientRect();
          Object.assign(field.style, { top: '4px', left: '4px', width: '7px', height: '17px' });
          const now = field.getBoundingClientRect();
          return [was.top, now.top, now.width, now.height];
        }",
    );
    let [was_top, top, width, height]: [f64; 4] =
        serde_json::from_value(moved).expect("four numbers");
    assert_ne!(top, was_top);
    assert!(width > 0.0);
    assert!(height > 0.0);

    settle_frames(&app.page, 2);
    assert_eq!(chip.try_bounding_box(), before);
    app.let_go();
}

/// A sentence for the terminal is on its way there and does not arrive before `__releaseSubmit`. A real terminal takes up to some
/// seconds for it, and a second text in the middle would tear the first one apart.
#[track_caller]
fn with_a_paste_on_its_way() -> App {
    let app = App::with_pane(SENDING);
    steer(&app.page, "__blockSubmit", &json!([]));
    app.focus_terminal();
    app.hold();
    app.let_go();
    poll(|| app.asked("__submits").len()).timeout(WAIT).to_be(1);
    app
}

pub fn paste_blocks_nothing_else() {
    let app = with_a_paste_on_its_way();
    app.note().click();
    app.hold();
    assert_eq!(app.target(), "input");
    app.let_go();
    steer(&app.page, "__releaseSubmit", &json!([]));
}

pub fn refused_in_words() {
    let app = with_a_paste_on_its_way();
    app.focus_terminal();
    app.press_keys();
    app.expect_status("busy");
    expect(&app.chip()).to_be_visible();
    expect(&app.chip()).to_contain_text("Still sending the last one");
    // Only the first press began to record.
    assert_eq!(app.asked("__startCalls").len(), 1);
    app.let_go();

    // It goes away by itself, because no key ends what never began.
    app.expect_status("idle");
    steer(&app.page, "__releaseSubmit", &json!([]));
}

/// Nobody told this field that it can be talked into. It takes words because it takes keys.
pub fn board_search_field() {
    let app = App::open(BY_KEY);
    let search = board_search(&app.page);
    search.click();
    app.hold();
    assert_eq!(app.target(), "input");
    app.hears(HEARD);
    expect(&search).to_have_value(SHOWN);
    app.let_go();
    expect(&search).to_have_value(FINAL);
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

/// The board with the cursor in its search, and an engine that ends each sentence with these words. One of the models knows only capitals,
/// and then the core asks for them to be written as a sentence.
#[track_caller]
fn with_engine(knows_only_capitals: bool, words: &str) -> (App, Locator) {
    let app = App::open(BY_KEY);
    app.page.evaluate_with(
        "([knowsOnlyCapitals, words]) => {
          window.__mockDictationSentenceCaseFinal = knowsOnlyCapitals;
          window.__mockDictationStopText = words;
        }",
        json!([knows_only_capitals, words]),
    );
    let search = board_search(&app.page);
    search.click();
    (app, search)
}

/// Nothing comes while the key is held. Such words are always written as a sentence, so the field would be right before the end.
#[track_caller]
fn final_is_typed(knows_only_capitals: bool, words: &str, typed: &str) {
    let (app, search) = with_engine(knows_only_capitals, words);
    app.hold();
    assert_eq!(app.target(), "input");
    app.let_go();
    app.expect_status("idle");
    expect(&search).to_have_value(typed);
}

pub fn final_in_capitals() {
    final_is_typed(true, HEARD, SHOWN);
}

pub fn final_acronym() {
    final_is_typed(false, "GPU", "GPU");
}

/// The core can also send the last words while the key is still held. The app keeps them for its Send button.
#[track_caller]
fn pushed_final_is_kept(knows_only_capitals: bool, words: &str, kept: &str) {
    let (app, _) = with_engine(knows_only_capitals, words);
    app.hold();
    app.page.evaluate_with(
        "(words) => { window.__emitDictationFinal('mock-dictation-1', words); }",
        words,
    );
    poll(|| known(&app.page, "finalText")).to_be(kept);
    app.let_go();
}

pub fn pushed_in_capitals() {
    pushed_final_is_kept(true, HEARD, SHOWN);
}

pub fn pushed_acronym() {
    pushed_final_is_kept(false, "GPU", "GPU");
}

/// The core takes the models from the mode. Without it, it would take those that suit the computer.
pub fn saved_mode() {
    let app = App::open(Talk {
        mode: Some("balanced"),
        ..BY_KEY
    });
    let search = board_search(&app.page);
    search.click();
    app.hold();
    poll(|| app.asked("__startCalls").len()).to_be(1);
    assert_matches(
        &app.asked("__startCalls")[0],
        &json!({ "mode": "balanced", "engineMode": "auto", "language": "en" }),
    );
    app.let_go();
    expect(&search).to_have_value(FINAL);
}

/// Enter in a form is for all of its fields. A title that somebody says would make the task before the rest is filled in.
pub fn form_with_more_fields() {
    let app = App::open(SENDING);
    app.page.locator(CODE_REVIEW).wait_visible(WAIT);
    app.page.get_by_test_id("swimlane-add-task").first().click();
    let dialog = app.page.get_by_test_id("new-task-dialog");
    dialog.wait_visible(WAIT);
    let title = dialog.locator(r#"input[type="text"]"#).first();
    title.click();

    app.hold();
    assert_eq!(app.target(), "input");
    let chip = app.chip();
    expect(&chip.get_by_text_exactly("Release to insert")).to_be_visible();
    expect(&chip.get_by_text_exactly("Release to send")).to_have_count(0);
    app.hears(HEARD);
    expect(&title).to_have_value(SHOWN);
    app.let_go();

    expect(&title).to_have_value(FINAL);
    // A form that was sent is gone once all has been played that the page had begun.
    settle_frames(&app.page, 2);
    app.page.evaluate(
        "async () => {
          const ending = document.getAnimations().filter((one) => (
            one.playState === 'running' && Number.isFinite(Number(one.effect?.getComputedTiming().endTime))
          ));
          await Promise.all(ending.map((one) => one.finished.catch(() => undefined)));
        }",
    );
    settle_frames(&app.page, 2);
    expect(&dialog).to_be_visible();
}

/// The key comes up while the engine still starts, and goes down again. The first start then finds a hold that is not its own.
pub fn overtaken_start() {
    let app = App::with_pane(BY_KEY);
    app.note().click();
    steer(&app.page, "__holdStarts", &json!([]));
    let waiting = || {
        app.page
            .evaluate("() => window.electronAPI.dictation.__heldStarts.length")
    };

    app.press_keys();
    poll(waiting).timeout(WAIT).to_be(1);
    app.let_go();
    app.press_keys();
    poll(waiting).timeout(WAIT).to_be(2);

    steer(&app.page, "__releaseStart", &json!([0, "first-start"]));
    poll(|| app.asked("__cancelCalls"))
        .timeout(WAIT)
        .to_be(["first-start"]);
    assert_ne!(app.status(), "recording");

    steer(&app.page, "__releaseStart", &json!([1, "second-start"]));
    app.expect_status("recording");
    assert_eq!(known(&app.page, "dictationSessionId"), "second-start");
    assert_eq!(app.asked("__cancelCalls"), ["first-start"]);
    app.let_go();
    app.expect_status("idle");
}

/// Such a field has no value to set. The words go in as typed ones do, so that the editor of a page hears of them and can take them
/// back. The app has no such field, so the test makes one.
pub fn rich_text() {
    let app = App::open(SENDING);
    app.page.evaluate(
        "() => {
          const editor = document.createElement('div');
          editor.id = 'rich-text';
          editor.contentEditable = 'true';
          editor.style.cssText = 'position:fixed;top:200px;left:200px;width:400px;height:80px;border:1px solid #444';
          document.body.appendChild(editor);
          editor.focus();
          getSelection().selectAllChildren(editor);
          getSelection().collapseToEnd();
        }",
    );
    app.hold();
    assert_eq!(app.target(), "input");

    let text = || -> Value {
        app.page
            .evaluate("() => document.getElementById('rich-text').textContent")
    };
    app.hears("FIX");
    poll(text).to_be("Fix");
    app.hears(HEARD);
    poll(text).to_be(SHOWN);
    app.let_go();
    poll(text).to_be(FINAL);
    // Enter would only be a new line here, so nothing presses it, although letting go sends.
    assert_eq!(text(), FINAL);
}
