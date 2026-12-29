//! A search in the settings for something on the Dictation tab, with dictation off and on.
//!
//! The Transcription card is there only while dictation is on, and the search knows its rows all the same. With dictation off the
//! search has to land on the switch that turns them on, or the tab comes up blank. With it on the card answers for itself, and the
//! switch has nothing to do with the search.
use serde_json::json;

use crate::app::{create_project, launch_page, launch_with, open_settings, run_id};
use crate::expect::expect;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a search for the Language row finds the Dictation switch while dictation is off",
        language_while_off,
    ),
    (
        "a search for the Language row finds the Transcription card, not the Voice dictation card, while dictation is on",
        language_while_on,
    ),
    (
        "a search for the Cloud endpoint row finds the Dictation switch while dictation is off",
        endpoint_while_off,
    ),
    (
        "a search for the Cloud endpoint row finds the Transcription card, not the Voice dictation card, while dictation is on",
        endpoint_while_on,
    ),
]);

/// Words that only this one row has, so nothing else can be what is found.
const LANGUAGE: &str = "multilingual";
const ENDPOINT: &str = "openai";

#[track_caller]
fn search(page: &Page, words: &str) {
    create_project(page, &format!("Dictation Search Test {}", run_id()));
    open_settings(page);
    page.get_by_test_id("settings-search").fill(words);
}

#[track_caller]
fn finds_the_switch(words: &str) {
    let page = launch_page();
    search(&page, words);
    expect(&page.get_by_test_id("settings-card-dictation.enabled")).to_be_visible();
    expect(&page.get_by_role(&Role::named("switch", "Voice dictation")))
        .to_have_attribute("aria-checked", "false");
    expect(&page.get_by_test_id("dictation-language-select")).to_have_count(0);
    expect(&page.get_by_text("No settings found")).to_have_count(0);
}

#[track_caller]
fn finds_the_card(words: &str) {
    let page = launch_with(
        "__mockConfigOverrides",
        &json!({ "dictation": { "enabled": true } }),
    );
    search(&page, words);
    // It is there only while dictation is on, so this also shows that it is.
    expect(&page.get_by_role(&Role::named("region", "Transcription"))).to_be_visible();
    expect(&page.get_by_test_id("settings-card-dictation.enabled")).to_have_count(0);
    expect(&page.get_by_role(&Role::named("switch", "Voice dictation"))).to_have_count(0);
    expect(&page.get_by_text("No settings found")).to_have_count(0);
}

fn language_while_off() {
    finds_the_switch(LANGUAGE);
}

fn language_while_on() {
    finds_the_card(LANGUAGE);
}

fn endpoint_while_off() {
    finds_the_switch(ENDPOINT);
}

fn endpoint_while_on() {
    finds_the_card(ENDPOINT);
}
