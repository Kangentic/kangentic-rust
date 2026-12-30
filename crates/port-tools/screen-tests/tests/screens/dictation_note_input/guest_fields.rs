//! Talking into a field of the page in the Browser pane. The app asks that page by a script what has the focus, and writes by another.
use serde_json::{Value, json};

use super::talk::{BY_KEY, FINAL, HEARD, NOTHING, SHOWN, Talk};
use super::{App, SENDING};
use crate::expect::{expect, poll};
use crate::locator::Find;

/// What the page says of a field for a password.
pub(super) fn password_field() -> Value {
    json!({
        "eligible": false,
        "reason": "password",
        "rect": { "left": 40, "top": 40, "width": 200, "height": 24 },
    })
}

/// The pane with the cursor in a field of its page.
#[track_caller]
pub(super) fn in_a_field(talk: Talk, field: &Value) -> App {
    let app = App::with_pane(talk);
    app.set_guest(&json!({ "probe": field }));
    app.focus_guest();
    app
}

fn empty_field() -> Value {
    json!({
        "eligible": true,
        "reason": "ok",
        "value": "",
        "selectionStart": 0,
        "selectionEnd": 0,
        "richText": false,
        "rect": { "left": 40, "top": 40, "width": 200, "height": 24 },
    })
}

/// The scripts that write, without the one that only asks.
#[track_caller]
fn writes(app: &App) -> Vec<String> {
    let scripts = app.guest_scripts().into_iter();
    scripts
        .filter(|script| script.contains("value, caret, previousLength"))
        .collect()
}

pub fn writes_the_words() {
    let app = in_a_field(BY_KEY, &empty_field());
    app.hold();
    // For the chip it is a field like any other.
    assert_eq!(app.target(), "input");

    app.hears(HEARD);
    let written = poll(|| writes(&app)).until(|written| written.len() == 1);
    assert!(written[0].contains(&json!(SHOWN).to_string()));
    assert_eq!(app.typed_in_terminals(), NOTHING);

    app.let_go();
    let written = poll(|| writes(&app)).until(|written| written.len() == 2);
    assert!(written[1].contains(&json!(FINAL).to_string()));
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

/// An engine on the web gets the sound itself, so nobody may say a password into a page, and still less into a terminal.
pub fn password() {
    let app = in_a_field(BY_KEY, &password_field());
    app.hold();
    assert_eq!(app.target(), Value::Null);
    let chip = app.chip();
    expect(&chip).to_be_visible();
    expect(&chip.get_by_text_exactly("Dictation is off in password fields")).to_be_visible();

    app.hears(HEARD);
    // Whatever the hold would write is written once it is over.
    app.let_go();
    app.expect_status("idle");
    assert_eq!(writes(&app), NOTHING);
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

/// Enter in a page that is not ours would send a form that we know nothing of.
pub fn never_submits() {
    let app = in_a_field(SENDING, &empty_field());
    app.hold();
    assert_eq!(app.target(), "input");
    let chip = app.chip();
    expect(&chip.get_by_text_exactly("Release to insert")).to_be_visible();
    expect(&chip.get_by_text_exactly("Release to send")).to_have_count(0);

    // The one that asks and the one that writes.
    app.hears(HEARD);
    poll(|| app.guest_scripts()).until(|scripts| scripts.len() == 2);
    // One more that writes. A key would be a fourth.
    app.let_go();
    let scripts = poll(|| app.guest_scripts()).until(|scripts| scripts.len() == 3);
    assert!(scripts[2].contains(&json!(FINAL).to_string()));
    assert_eq!(app.typed_in_terminals(), NOTHING);
    assert_eq!(app.sent(), NOTHING);
}
