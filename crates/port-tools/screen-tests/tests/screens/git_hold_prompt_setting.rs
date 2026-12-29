//! The switch Hold prompt for script in Settings, Git. It decides whether an agent gets its first prompt only when the script of its
//! work tree is done, so without a script it means nothing and is not there.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Git tab: Hold prompt for script switch > is absent while no Post-worktree script is set, though the Worktrees card is open",
        no_script,
    ),
    (
        "Git tab: Hold prompt for script switch > appears, on by default, once a script is committed, and hides again when the script is cleared",
        comes_and_goes,
    ),
    (
        "Git tab: Hold prompt for script switch > stays hidden for a whitespace-only script, which is no script",
        only_spaces,
    ),
    (
        "Git tab: Hold prompt for script switch > toggling it writes holdPromptForInitScript through the project override and keeps the script",
        writes,
    ),
    (
        "Git tab: Hold prompt for script switch > keeps the off choice and the script after the settings panel is closed and reopened",
        survives_a_close,
    ),
]);

const SCRIPT: &str = "npm install";

#[track_caller]
fn project_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("git-hold-prompt-{}", run_id()));
    open_git_tab(&page);
    page
}

#[track_caller]
fn open_git_tab(page: &Page) {
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-panel").wait_visible(5_000);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Git"))
        .click();
    expect(&page.get_by_test_id("setting-row-git.initScript")).to_be_visible();
}

fn hold(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-git.holdPromptForInitScript")
}

fn script_input(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-git.initScript")
        .locator("input")
}

/// Enter takes the focus away from the field, and that saves it.
#[track_caller]
fn set_script(page: &Page, script: &str) {
    script_input(page).fill(script);
    script_input(page).press("Enter");
}

/// Keeps what the page writes for the project from now on. Only once the page is quiet, or an earlier write is taken for one of
/// the switch.
#[track_caller]
fn watch_writes(page: &Page) {
    page.evaluate(
        "() => {
          const config = window.electronAPI.config;
          const original = config.setProjectOverridesByPath.bind(config);
          window.__projectOverrideWriteCalls = [];
          config.setProjectOverridesByPath = async (...given) => {
            window.__projectOverrideWriteCalls.push(given);
            return original(...given);
          };
        }",
    );
}

/// What the last write said about git: whether to hold the prompt, and the script.
#[track_caller]
fn last_write(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const git = (window.__projectOverrideWriteCalls ?? []).at(-1)?.[1].git;
          return git ? [git.holdPromptForInitScript, git.initScript] : null;
        }",
    )
}

fn no_script() {
    let page = project_page();
    expect(&script_input(&page)).to_have_value("");
    // Another row of the card is there, so it is the missing script that hides the switch, and no closed card.
    expect(&page.get_by_test_id("setting-row-git.linkNodeModules")).to_be_visible();
    expect(&hold(&page)).to_have_count(0);
}

fn comes_and_goes() {
    let page = project_page();
    expect(&hold(&page)).to_have_count(0);
    set_script(&page, SCRIPT);
    expect(&hold(&page)).to_be_visible();
    expect(&hold(&page)).to_have_attribute("aria-checked", "true");
    set_script(&page, "");
    expect(&hold(&page)).to_have_count(0);
}

/// The switch is there first, so that it has to go.
fn only_spaces() {
    let page = project_page();
    set_script(&page, SCRIPT);
    expect(&hold(&page)).to_be_visible();
    set_script(&page, "   ");
    expect(&hold(&page)).to_have_count(0);
}

fn writes() {
    let page = project_page();
    set_script(&page, SCRIPT);
    expect(&hold(&page)).to_have_attribute("aria-checked", "true");
    watch_writes(&page);

    hold(&page).click();
    expect(&hold(&page)).to_have_attribute("aria-checked", "false");
    poll(|| last_write(&page)).to_be(json!([false, SCRIPT]));

    // The default is written too, or the old choice of the project would stay.
    hold(&page).click();
    expect(&hold(&page)).to_have_attribute("aria-checked", "true");
    poll(|| last_write(&page)).to_be(json!([true, SCRIPT]));
}

fn survives_a_close() {
    let page = project_page();
    set_script(&page, SCRIPT);
    watch_writes(&page);
    hold(&page).click();
    expect(&hold(&page)).to_have_attribute("aria-checked", "false");
    // What is read after the close is what was saved before it.
    poll(|| last_write(&page)[0].clone()).to_be(false);

    page.press("Escape");
    page.get_by_test_id("settings-panel").wait_hidden(5_000);
    open_git_tab(&page);
    expect(&script_input(&page)).to_have_value(SCRIPT);
    expect(&hold(&page)).to_have_attribute("aria-checked", "false");
}
