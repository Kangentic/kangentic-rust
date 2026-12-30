//! A page cannot start again, so another language of the display comes in place. Its texts are a file that only the switch loads.
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, assert_hashed, expect_no_errors};
use crate::locator::{Find, Locator};
use crate::runner::File;
use crate::scenes::{text, value};

pub const FILE: File = File::free(&[
    (
        "settings-language: a still holds the Switch to Deutsch? prompt and switches nothing",
        still_asks,
    ),
    (
        "settings-language: Restart now switches the whole frame to German in place, and back to English",
        there_and_back,
    ),
    (
        "settings-language: a switch that cannot load surfaces the restart failure toast and leaves the frame in English",
        cannot_load,
    ),
])
.lasting(Duration::from_secs(30));

const SCENE: &str = "settings-language";

fn prompt(demo: &Demo) -> Locator {
    demo.page.get_by_test_id("language-restart-confirm")
}

fn restart_now(demo: &Demo) -> Locator {
    demo.page.get_by_test_id("language-restart-confirm-confirm")
}

/// The languages that the app asked its core for.
#[track_caller]
fn asked_for(demo: &Demo) -> Value {
    demo.page
        .evaluate("() => window.__mockLanguageRestartRequests ?? []")
}

fn still_asks() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", SCENE), ("embed", "1"), ("still", "1")]);
    expect(&prompt(&demo).locator("h3")).to_have_text("Switch to Deutsch?");
    expect(&demo.root()).to_have_attribute("lang", "en");
    assert_eq!(asked_for(&demo), json!([]));
    expect_no_errors();
}

/// Texts on the screen that have a German one and are English. A part that was not drawn again would keep them. What agents write and the
/// names of the columns are English in each language, and a text with a value in it does not stand there as it is written.
const STILL_ENGLISH: &str = r#"(messages) => {
  const english = new Set(messages.filter((message) => !/[{}<>']/.test(message)));
  const lanes = new Set([...document.querySelectorAll('[data-swimlane-name]')].map((lane) => lane.getAttribute('data-swimlane-name')));
  const where = (element) => element.closest('[data-testid]')?.getAttribute('data-testid') ?? element.localName;
  const found = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const text = walker.currentNode.textContent.trim();
    const parent = walker.currentNode.parentElement;
    if (!parent || !english.has(text) || lanes.has(text) || parent.closest('.xterm, [data-task-id]')) continue;
    if (parent.checkVisibility({ opacityProperty: true, visibilityProperty: true })) found.push(`${text} in ${where(parent)}`);
  }
  for (const field of document.querySelectorAll('input[placeholder], textarea[placeholder]')) {
    if (english.has(field.placeholder) && field.checkVisibility()) found.push(`${field.placeholder} in the field ${where(field)}`);
  }
  return found;
}"#;

fn there_and_back() {
    let demo = Demo::open();
    let asked = demo.requests();
    let files = || asked.containing("/assets/texts-");
    let german = value("german").as_object().expect("the German texts");
    let messages: Vec<&String> = german.keys().collect();
    let still_english = || -> Vec<String> { demo.page.read(STILL_ENGLISH, &messages) };
    demo.goto_ready(&[("view", SCENE), ("embed", "1")]);
    let tab = demo.page.get_by_test_id("settings-tab-language");
    expect(&prompt(&demo)).to_be_visible();
    assert_eq!(files(), [""; 0], "a language came before anybody chose one");
    expect(&tab).to_contain_text("Language");
    // Finds the texts of the frame now, so it is no blind eye when it finds none later.
    let count = still_english().len();
    assert!(count > 20, "it found only {count} texts");

    restart_now(&demo).click();
    expect(&demo.root()).to_have_attribute("lang", "de");
    expect(&prompt(&demo)).to_have_count(0);
    expect(&tab).to_contain_text(text(&german["Language"]));
    poll(still_english).to_be([""; 0]);

    let toggle = demo.page.get_by_test_id("display-language-toggle");
    toggle.click();
    let english = demo.page.get_by_test_id("display-language-option-en");
    english.click();
    restart_now(&demo).click();
    expect(&demo.root()).to_have_attribute("lang", "en");
    expect(&prompt(&demo)).to_have_count(0);
    expect(&tab).to_contain_text("Language");
    assert_eq!(asked_for(&demo), json!(["de", "en"]));
    // English is in the program.
    let files = files();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_hashed(&files[0], "/assets/texts-de-", ".txt");
    expect_no_errors();
}

/// The core has saved the language before the switch fails. Without the toast the prompt would close on a frame that is still English.
fn cannot_load() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", SCENE), ("embed", "1")]);
    expect(&prompt(&demo)).to_be_visible();
    expect(&demo.root()).to_have_attribute("lang", "en");
    demo.page
        .evaluate("() => { delete window.__demoLoadLanguage; }");
    restart_now(&demo).click();
    let toast = demo
        .page
        .locator("[data-testid=\"toast\"][data-variant=\"error\"]");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't restart");
    expect(&prompt(&demo)).to_have_count(0);
    expect(&demo.root()).to_have_attribute("lang", "en");
    assert_eq!(asked_for(&demo), json!(["de"]));
    expect_no_errors();
}
