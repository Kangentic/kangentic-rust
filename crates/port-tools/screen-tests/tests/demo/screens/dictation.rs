//! A held key plays the recorded utterance into the search of the Settings.
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::expect::{expect, poll};
use crate::frame::{Demo, expect_no_errors};
use crate::locator::{Find, Locator};
use crate::runner::File;
use crate::scenes::fixture;

pub const FILE: File = File::free(&[
    (
        "a still holds push-to-talk over the empty Settings search box, and a release there lands no text",
        still,
    ),
    (
        "the held key types the recorded utterance into the Settings search, and the release lands its refined final",
        whole_utterance,
    ),
    (
        "letting go after the first partial commits what the live model had heard, never the refined final",
        after_the_first_words,
    ),
    (
        "letting go before the first partial commits nothing, and the replay ends with the key",
        before_the_first_words,
    ),
    (
        "Clear on the live chip cancels the dictation: the typed text goes and the replay ends",
        cleared,
    ),
])
.lasting(Duration::from_secs(60));

/// What the live model heard at a moment of the recording.
#[derive(Deserialize)]
struct Heard {
    t: f64,
    text: String,
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

#[derive(Deserialize)]
struct Utterance {
    partials: Vec<Heard>,
    r#final: Text,
}

impl Utterance {
    fn read() -> Self {
        let recording = fixture("dictation/settings-search.json");
        serde_json::from_value(recording).expect("a recorded utterance")
    }

    fn last(&self) -> &Heard {
        self.partials.last().expect("some words")
    }
}

/// Lets go as a visitor's mouse does, with the button that the scene holds.
#[track_caller]
fn release(demo: &Demo) {
    demo.page.evaluate(
        "() => { document.dispatchEvent(new PointerEvent('pointerup', {
          button: 3, buttons: 0, bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse', isPrimary: true,
        })); }",
    );
}

fn search(demo: &Demo) -> Locator {
    demo.page.get_by_test_id("settings-search")
}

/// The chip goes away when the release is through: the recording has stopped, and its text is where it belongs.
#[track_caller]
fn is_over(demo: &Demo) {
    expect(&demo.page.get_by_test_id("dictation-live-chip")).to_have_count(0);
}

/// A still has no timer, so its key hears nothing.
fn still() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "dictation-field"), ("embed", "1"), ("still", "1")]);
    expect(&search(&demo)).to_have_value("");
    release(&demo);
    is_over(&demo);
    expect(&search(&demo)).to_have_value("");
    expect_no_errors();
}

/// The release also presses Enter in the box, which does nothing there.
fn whole_utterance() {
    let utterance = Utterance::read();
    let demo = Demo::open();
    demo.goto_ready(&[("view", "dictation-field"), ("embed", "1")]);
    expect(&search(&demo))
        .timeout(10_000)
        .to_have_value(utterance.last().text.as_str());
    let part = |id: &str| demo.page.get_by_test_id(id);
    expect(&part("dictation-live-chip")).to_be_visible();
    release(&demo);
    is_over(&demo);
    expect(&search(&demo)).to_have_value(utterance.r#final.text.as_str());
    // The words name one card and not the other. A full stop that broke the search would hide both.
    expect(&part("dictation-release-buffer")).to_be_visible();
    expect(&part("dictation-model-lines")).to_be_hidden();
    expect(&part("settings-panel")).to_be_visible();
    expect_no_errors();
}

#[derive(Deserialize)]
struct Push {
    /// On the page's own clock.
    at: f64,
    text: String,
}

/// What the recording pushed, whoever listened, and each text that the box had.
///
/// The box alone cannot tell a recording that ended from one that goes on, because the app stops listening when the key goes up.
#[derive(Deserialize)]
struct Tap {
    partials: Vec<Push>,
    finals: Vec<Push>,
    values: Vec<String>,
}

impl Tap {
    #[track_caller]
    fn read(demo: &Demo) -> Self {
        demo.page.read("() => window.__dictationTap", Value::Null)
    }

    fn texts(pushes: &[Push]) -> Vec<&str> {
        pushes.iter().map(|push| push.text.as_str()).collect()
    }
}

/// Opens the scene with the recording at this part of its speed, and hears all that it pushes.
#[track_caller]
fn slowed(rate: f64) -> Demo {
    let demo = Demo::open();
    demo.page.add_init_script(&format!(
        "window.__demoChoreographyRate = {rate};
        const tap = {{ partials: [], finals: [], values: [] }};
        window.__dictationTap = tap;
        window.__mockDictationPartialListeners = [(_session, text) => {{ tap.partials.push({{ at: performance.now(), text }}); }}];
        window.__mockDictationFinalListeners = [(_session, text) => {{ tap.finals.push({{ at: performance.now(), text }}); }}];
        document.addEventListener('input', ({{ target }}) => {{
          if (target instanceof HTMLInputElement && target.getAttribute('data-testid') === 'settings-search') tap.values.push(target.value);
        }}, true);"
    ));
    demo.goto_ready(&[("view", "dictation-field"), ("embed", "1")]);
    demo
}

/// Waits on the page's own clock, so that a slow computer cannot make it shorter.
#[track_caller]
fn wait_until(demo: &Demo, moment: f64) {
    demo.page
        .wait_for_function("(moment) => performance.now() >= moment", moment, 30_000);
}

/// Looks often, because the usual pauses would use up the time until the next words.
#[track_caller]
fn hears(demo: &Demo, words: &str) {
    poll(|| search(demo).input_value())
        .pauses(&[50])
        .timeout(20_000)
        .to_be(words);
}

const QUARTER: f64 = 0.25;

/// Waits past the moment of the second words, and gives back what came until then: the first words and nothing after them.
#[track_caller]
fn only_the_first_words(demo: &Demo, utterance: &Utterance) -> Tap {
    let [heard, not_yet_heard] = &utterance.partials[..] else {
        panic!("the recording has two stretches of words");
    };
    let tap = Tap::read(demo);
    let first = tap.partials.first().expect("the first words were pushed");
    let gap = (not_yet_heard.t - heard.t) / QUARTER;
    wait_until(demo, first.at + gap + 500.0);
    let tap = Tap::read(demo);
    assert_eq!(Tap::texts(&tap.partials), [heard.text.as_str()]);
    for later in [&not_yet_heard.text, &utterance.r#final.text] {
        assert!(!tap.values.contains(later), "the box had {later}");
    }
    tap
}

/// The model that hears the whole once more has nothing to say here.
fn after_the_first_words() {
    let utterance = Utterance::read();
    let first = utterance.partials[0].text.as_str();
    let demo = slowed(QUARTER);
    hears(&demo, first);
    release(&demo);
    is_over(&demo);
    expect(&search(&demo)).to_have_value(first);
    let tap = only_the_first_words(&demo, &utterance);
    assert_eq!(Tap::texts(&tap.finals), [first]);
    expect(&search(&demo)).to_have_value(first);
    expect(&demo.page.get_by_test_id("settings-panel")).to_be_visible();
    expect_no_errors();
}

fn before_the_first_words() {
    let utterance = Utterance::read();
    let rate = 0.5;
    let demo = slowed(rate);
    let released: f64 = demo.page.read("() => performance.now()", Value::Null);
    expect(&search(&demo)).to_have_value("");
    release(&demo);
    is_over(&demo);
    // The recording began when the frame was shown, and that was before the release.
    wait_until(&demo, released + utterance.last().t / rate + 500.0);
    let tap = Tap::read(&demo);
    assert!(tap.partials.is_empty(), "{:?}", Tap::texts(&tap.partials));
    assert_eq!(Tap::texts(&tap.finals), [""]);
    assert!(
        tap.values.iter().all(String::is_empty),
        "the box had {:?}",
        tap.values
    );
    expect(&search(&demo)).to_have_value("");
    expect_no_errors();
}

fn cleared() {
    let utterance = Utterance::read();
    let demo = slowed(QUARTER);
    hears(&demo, &utterance.partials[0].text);
    demo.page.get_by_test_id("dictation-live-clear").click();
    is_over(&demo);
    expect(&search(&demo)).to_have_value("");
    poll(|| {
        demo.page
            .evaluate("() => window.electronAPI.dictation.__cancelCalls.length")
    })
    .to_be(1);
    // A recording that ends in the usual way pushes a last text. None came, so this one was broken off.
    let tap = only_the_first_words(&demo, &utterance);
    assert!(tap.finals.is_empty(), "{:?}", Tap::texts(&tap.finals));
    expect(&search(&demo)).to_have_value("");
    expect(&demo.page.get_by_test_id("settings-panel")).to_be_visible();
    expect_no_errors();
}
