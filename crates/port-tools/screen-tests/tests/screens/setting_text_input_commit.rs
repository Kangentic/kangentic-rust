//! A text field in Settings saves when it loses the focus, on Enter, and when the panel closes around it. It never saves while
//! somebody types.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "SettingTextInput commit boundary > an edit that is never blurred still persists when the panel closes via Escape, alongside an earlier unrelated override",
        closed_by_escape,
    ),
    (
        "SettingTextInput commit boundary > an edit that is never blurred still persists when the panel closes via the settings.toggle shortcut, alongside an earlier unrelated override",
        closed_by_shortcut,
    ),
    (
        "SettingTextInput commit boundary > Enter commits the edit without an explicit blur",
        enter_saves,
    ),
    (
        "SettingTextInput commit boundary > a blur with no edit writes nothing",
        nothing_typed,
    ),
    (
        "SettingTextInput commit boundary > an external config change while the field is UNFOCUSED resyncs the draft, and a subsequent blur with no further edit writes nothing",
        changed_elsewhere,
    ),
    (
        "SettingTextInput commit boundary > an external config change mid-edit does not clobber the draft, and the users edit still wins on blur",
        changed_elsewhere_while_typing,
    ),
]);

#[track_caller]
fn open_git_settings(page: &Page) {
    open_settings(page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Git"))
        .click();
}

/// The tab Git in the settings of a new project.
#[track_caller]
fn git_settings() -> Page {
    let page = launch_page();
    create_project(&page, &format!("setting-text-{}", run_id()));
    open_git_settings(&page);
    page
}

/// The same, and the page writes down what it saves for the project from now on.
#[track_caller]
fn watched_git_settings() -> Page {
    let page = git_settings();
    page.evaluate(
        "() => {
          const { config } = window.electronAPI;
          const save = config.setProjectOverridesByPath.bind(config);
          window.__projectOverrideWriteCalls = [];
          config.setProjectOverridesByPath = async (...values) => {
            window.__projectOverrideWriteCalls.push(values);
            return save(...values);
          };
        }",
    );
    page
}

/// Each write: the path of the project, and its settings.
#[track_caller]
fn writes(page: &Page) -> Vec<Value> {
    page.read("() => window.__projectOverrideWriteCalls", ())
}

#[track_caller]
fn last_saved_script(page: &Page) -> Value {
    let writes = writes(page);
    let last = writes.last().expect("a write");
    last[1]["git"]["initScript"].clone()
}

fn init_script(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-git.initScript")
        .locator("input")
}

/// Changes the setting in the page's own store, as a write of another window does.
#[track_caller]
fn change_elsewhere(page: &Page, value: &str) {
    page.evaluate_with(
        "(initScript) => {
          const { config } = window.__zustandStores;
          const current = config.getState().projectOverrides || {};
          config.setState({ projectOverrides: { ...current, git: { ...(current.git || {}), initScript } } });
        }",
        value,
    );
}

/// A write replaces all settings of the project. So the switch that was saved before shows whether the text was added to them.
#[track_caller]
fn check_kept_after_closing(keys: &str, text: &str) {
    let page = git_settings();
    let auto_fetch = page.get_by_test_id("setting-row-git.autoFetch");
    auto_fetch.click();
    expect(&auto_fetch).to_have_attribute("aria-checked", "false");

    // The field still has the focus as the panel goes, and a field that goes away never says that it lost it.
    init_script(&page).click();
    init_script(&page).press_sequentially(text);
    page.press(keys);
    page.get_by_test_id("settings-panel").wait_hidden(5_000);

    open_git_settings(&page);
    expect(&init_script(&page)).to_have_value(text);
    expect(&auto_fetch).to_have_attribute("aria-checked", "false");
}

/// The panel goes away at the end of its animation.
fn closed_by_escape() {
    check_kept_after_closing("Escape", "npm run build");
}

/// The panel goes away at once.
fn closed_by_shortcut() {
    check_kept_after_closing("Control+Shift+S", "npm run lint");
}

fn enter_saves() {
    let page = watched_git_settings();
    let field = init_script(&page);
    field.click();
    field.press_sequentially("npm ci");
    field.press("Enter");
    poll(|| writes(&page).len()).until(|count| *count > 0);
    assert_eq!(last_saved_script(&page), "npm ci");
}

/// Edits the field for real. A write that came from the blur before would stand ahead of this one.
#[track_caller]
fn expect_only_a_later_edit(page: &Page) {
    let field = init_script(page);
    field.fill("a later edit");
    field.blur();
    poll(|| json!(writes(page)).to_string()).until(|seen| seen.contains("a later edit"));
    assert_eq!(writes(page).len(), 1);
}

fn nothing_typed() {
    let page = watched_git_settings();
    init_script(&page).click();
    init_script(&page).blur();
    expect_only_a_later_edit(&page);
}

/// The field takes the new value as its own, so to leave it is no edit.
fn changed_elsewhere() {
    let page = watched_git_settings();
    change_elsewhere(&page, "external-unfocused-change");
    expect(&init_script(&page)).to_have_value("external-unfocused-change");
    init_script(&page).click();
    init_script(&page).blur();
    expect_only_a_later_edit(&page);
}

fn changed_elsewhere_while_typing() {
    let page = watched_git_settings();
    let field = init_script(&page);
    field.click();
    field.fill("user-typed-value");
    change_elsewhere(&page, "external-change");
    expect(&field).to_have_value("user-typed-value");

    field.blur();
    poll(|| writes(&page).len()).until(|count| *count > 0);
    assert_eq!(last_saved_script(&page), "user-typed-value");
}
