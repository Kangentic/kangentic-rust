//! The fields for a model, an effort and a permission: what typing does, and what an empty one says.
use serde_json::json;

use super::{
    EFFORT, MODEL, OPTION, assert_has, choose, choose_model, clear_button, confirm_discard,
    discard, field, launch, open, open_card, open_override, override_card, save, stored, title,
    window,
};
use crate::app::open_settings;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;

const DEFAULT_MODEL: &str = "project-default-model";
const DEFAULT_EFFORT: &str = "project-default-effort";

/// Nothing was picked.
#[track_caller]
fn expect_empty(input: &Locator) {
    expect(input).to_have_value("");
    expect(input).to_have_attribute("placeholder", "Agent default");
}

pub fn typed_text_is_no_value() {
    let page = open();
    open_override(&page);
    let effort = field(&page, EFFORT);
    effort.click();
    effort.fill("xh");
    let options = page.locator(OPTION);
    expect(&options).to_have_count(1);
    expect(&options.first()).to_have_text("xhigh");

    title(&page).click();
    expect_empty(&effort);
    discard(&page);
}

pub fn enter_in_the_field() {
    let page = open();
    open_override(&page);
    let effort = field(&page, EFFORT);
    effort.click();
    effort.fill("not-a-real-effort-level");
    effort.press("Enter");
    expect(&page.locator(OPTION)).to_have_count(0);
    expect_empty(&effort);
    discard(&page);
}

pub fn enter_on_an_option() {
    let page = open();
    open_override(&page);
    let effort = field(&page, EFFORT);
    effort.click();
    // Goes from the field to the first row.
    effort.press("ArrowDown");
    page.press("Enter");
    expect(&effort).to_have_value("low");
    expect(&page.locator(OPTION)).to_have_count(0);
    confirm_discard(&page);
}

#[track_caller]
fn open_agent_tab(page: &Page) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", "Agent")).click();
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

#[track_caller]
fn expect_placeholders(page: &Page, ids: [&str; 2], words: [&str; 2]) {
    for (id, words) in ids.into_iter().zip(words) {
        expect(&field(page, id)).to_have_attribute("placeholder", words);
    }
}

/// A value that comes from somewhere else is written in a weaker color than a picked one.
#[track_caller]
fn assert_muted(page: &Page, ids: [&str; 2]) {
    for id in ids {
        let class = field(page, id).get_attribute("class").unwrap_or_default();
        let is_muted = class
            .split_whitespace()
            .any(|name| name == "placeholder-fg-faint");
        assert!(is_muted, "{id} has the classes {class}");
    }
}

pub fn muted_without_defaults() {
    let page = open();
    open_agent_tab(&page);
    let defaults = [DEFAULT_MODEL, DEFAULT_EFFORT];
    expect_placeholders(&page, defaults, ["Agent default"; 2]);
    assert_muted(&page, defaults);
    close_settings(&page);

    open_override(&page);
    expect_placeholders(&page, [MODEL, EFFORT], ["Agent default"; 2]);
    assert_muted(&page, [MODEL, EFFORT]);
    discard(&page);
}

pub fn muted_with_defaults() {
    let page = open();
    open_agent_tab(&page);
    choose_model(&page, DEFAULT_MODEL, "opus");
    choose(&page, DEFAULT_EFFORT, "medium");
    close_settings(&page);

    open_override(&page);
    expect_placeholders(&page, [MODEL, EFFORT], ["opus", "medium"]);
    assert_muted(&page, [MODEL, EFFORT]);
    // Only a picked value has a button to clear it.
    expect(&clear_button(&page, EFFORT)).to_have_count(0);
    choose(&page, EFFORT, "high");
    expect(&field(&page, EFFORT)).to_have_value("high");
    expect(&clear_button(&page, EFFORT)).to_be_visible();
    confirm_discard(&page);

    // Without the defaults the settings go back to what the agent does by itself.
    page.evaluate(
        "async () => {
          const project = window.__zustandStores.project.getState();
          const { id } = project.currentProject;
          await window.electronAPI.projects.setDefaultModel(id, null);
          await window.electronAPI.projects.setDefaultEffort(id, null);
          await project.loadCurrent();
        }",
    );
    open_agent_tab(&page);
    expect_placeholders(&page, [DEFAULT_MODEL, DEFAULT_EFFORT], ["Agent default"; 2]);
    close_settings(&page);
}

pub fn own_column() {
    // The task had an agent once and went back to To Do. Another column than its own has a model, which it must not show.
    let task = "Past First Spawn In To Do";
    let page = launch(&OneAgent {
        project: json!({ "default_model": "opus", "default_effort": null }),
        task: json!({
            "title": task,
            "description": "Past its first spawn, sitting in To Do",
            "agent_override": "claude",
            "model_override": null,
            "effort_override": null,
            "permission_mode": null,
            "run_mode": "agent_override",
        }),
        without_session: true,
        after: "window.__mockPreConfigure((state) => {
          state.swimlanes.find((lane) => lane.name === 'Planning').model_override = 'fable-5';
        });"
        .to_owned(),
        ..OneAgent::default()
    });
    open_card(&page, task);
    let dialog = window(&page);
    expect(&override_card(&dialog)).to_be_checked();
    let model = field(&dialog, MODEL);
    expect(&model).to_have_attribute("placeholder", "opus");
    expect(&model).to_have_value("");

    // The shown model is not stored with the task until it leaves To Do.
    save(&page);
    assert_has(&stored(&page, task), &json!({ "model_override": null }));
}
