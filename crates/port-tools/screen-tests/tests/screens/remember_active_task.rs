//! Each project remembers which tab of its terminal panel was the last one, and shows it again when it is opened. When that task has no
//! agent any more, the panel chooses a tab itself. Only a click is saved.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Remember Active Task Tab > clicking a tab persists the choice via config.set",
        click_is_saved,
    ),
    (
        "Remember Active Task Tab > on project switch, remembered tab with running session restores after switching away and back",
        tab_comes_back,
    ),
    (
        "Remember Active Task Tab > when remembered task has no running session the fallback auto-select takes over",
        task_is_gone,
    ),
    (
        "Remember Active Task Tab > no remembered entry for new project -- does not set any session as active via restore",
        nothing_remembered,
    ),
]);

const PROJECT: &str = "project-alpha";
const TASK_ONE: &str = "alpha-one";
const TASK_TWO: &str = "alpha-two";

/// The class of the tab that shows. Any other tab has the same name behind `hover:`.
const ACTIVE_TAB: &str = "(^| )bg-surface-raised( |$)";

/// The board of Project Alpha, with this task as the one it remembers.
#[track_caller]
fn launch(remembered: Option<&str>) -> Page {
    let seed = fill(
        include_str!("seeds/remember_active_task.js"),
        &[("REMEMBERED", &json!(remembered).to_string())],
    );
    let page = launch_seeded(&seed);
    wait_for_lanes(&page);
    page
}

#[track_caller]
fn wait_for_lanes(page: &Page) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
}

#[track_caller]
fn switch_to(page: &Page, project: &str) {
    page.locator(&format!(r#"[role="button"]:has-text("{project}")"#))
        .click();
    wait_for_lanes(page);
}

/// The tab of a task in the terminal panel.
fn tab(page: &Page, name: &str) -> Locator {
    page.locator(&format!(r#"button:has-text("{name}")"#))
}

#[track_caller]
fn is_active(tab: &Locator) -> bool {
    tab.evaluate("(tab) => tab.classList.contains('bg-surface-raised')") == true
}

/// The second tab shows, and the first one does not.
#[track_caller]
fn expect_second_tab(one: &Locator, two: &Locator) {
    poll(|| is_active(two)).to_be(true);
    poll(|| is_active(one)).timeout(2_000).to_be(false);
}

fn click_is_saved() {
    let page = launch(None);
    let (one, two) = (tab(&page, "alpha-task-one"), tab(&page, "alpha-task-two"));
    expect(&one).to_be_visible();
    expect(&two).to_be_visible();

    expect(&two).not().to_have_class(pattern(ACTIVE_TAB, ""));
    two.click();
    expect(&two).to_have_class(pattern(ACTIVE_TAB, ""));
    expect(&one).not().to_have_class(pattern(ACTIVE_TAB, ""));

    poll(|| page.evaluate("() => window.electronAPI.config.get()"))
        .timeout(3_000)
        .until(|config| config["lastActiveTaskByProject"][PROJECT] == TASK_TWO);
}

fn tab_comes_back() {
    let page = launch(Some(TASK_TWO));
    let (one, two) = (tab(&page, "alpha-task-one"), tab(&page, "alpha-task-two"));
    expect(&one).to_be_visible();
    expect(&two).to_be_visible();
    // The project has just been opened, so it shows the tab already.
    expect_second_tab(&one, &two);

    switch_to(&page, "Project Beta");
    expect(&tab(&page, "beta-task")).to_be_visible();
    expect(&one).not().to_be_visible();

    switch_to(&page, "Project Alpha");
    expect(&two).to_be_visible();
    expect_second_tab(&one, &two);
}

fn task_is_gone() {
    let page = launch(Some("task-does-not-exist"));
    let (one, two) = (tab(&page, "alpha-task-one"), tab(&page, "alpha-task-two"));
    expect(&one).to_be_visible();
    expect(&two).to_be_visible();
    // Which of the two it chooses does not matter.
    poll(|| u8::from(is_active(&one)) + u8::from(is_active(&two))).to_be(1_u8);
}

/// The save of the click comes after all that the start does, and it has to be the only one.
fn nothing_remembered() {
    let page = launch(None);
    let (one, two) = (tab(&page, "alpha-task-one"), tab(&page, "alpha-task-two"));
    let active = page.locator(r#"button.bg-surface-raised:has-text("alpha-task-")"#);
    expect(&active).to_have_count(1);
    let (clicked, task) = if is_active(&one) {
        (&two, TASK_TWO)
    } else {
        (&one, TASK_ONE)
    };
    clicked.click();
    expect(clicked).to_have_class(pattern(ACTIVE_TAB, ""));

    let saves = || -> Vec<Value> { page.read("() => window.__tabSaves", Value::Null) };
    poll(|| saves().len()).until(|count| *count > 0);
    assert_eq!(saves(), [json!({ (PROJECT): task })]);
}
