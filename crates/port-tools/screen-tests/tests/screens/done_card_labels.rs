//! A label that only cards in Done have is still offered: in the list of labels, for a new card and for the condition of an automation.
//!
//! The board holds only the newest 15 cards of Done, so one label is on such a card and one only on older cards.
use serde_json::{Value, json};

use crate::app::{fill, open_app};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a label only on Done cards stays listed until it is deleted",
        stays_until_deleted,
    ),
    (
        "Add Label stays in view under 200 labels",
        button_under_many_labels,
    ),
]);

const NEW: &str = "in-preview";
const OLD: &str = "older-only";
/// The color of a label for which nobody chose one, #6b7280.
const NO_COLOR: &str = "rgb(107, 114, 128)";
/// For a wait that may take all the time of the case.
const WHOLE_CASE: u64 = 15_000;

/// A board with 20 cards in Done, of which these have labels, by their place. The newest is the first.
#[track_caller]
fn open(labels: &Value) -> Page {
    let how = Open {
        size: Some((1600, 900)),
        ..Open::default()
    };
    let labels = labels.to_string();
    let seed = fill(
        include_str!("seeds/done_card_labels.js"),
        &[("LABELS", labels.as_str())],
    );
    let page = open_app(&how, &[&seed]);
    page.locator(r#"[data-swimlane-name="Done"]"#)
        .wait_visible(15_000);
    page
}

/// The row of a label in the list of all labels.
fn row(page: &Page, label: &str) -> Locator {
    let name = page.get_by_text_exactly(label);
    page.get_by_test_id("label-row").having(&name)
}

fn add_label(page: &Page) -> Locator {
    page.get_by_role(&Role::named("button", "Add Label"))
}

#[track_caller]
fn open_labels(page: &Page) {
    page.get_by_test_id("manage-labels-btn").click();
    expect(&add_label(page)).to_be_visible();
}

#[track_caller]
fn close_labels(page: &Page) {
    page.get_by_test_id("manage-labels-btn").click();
    expect(&add_label(page)).to_have_count(0);
}

/// The list that opens under this field has these labels and no others.
#[track_caller]
fn expect_suggestions(field: &Locator, labels: &[&str]) {
    let page = field.page();
    field.click();
    let list = page.get_by_test_id("label-suggestions");
    expect(&list.get_by_test_id("label-suggestion")).to_have_texts(labels);
    page.press("Escape");
    expect(&list).to_have_count(0);
}

#[track_caller]
fn expect_suggestions_for_a_card(page: &Page, labels: &[&str]) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    let dialog = page.locator(".fixed.inset-0");
    dialog
        .locator(r#"input[placeholder="Task title"]"#)
        .wait_visible(WHOLE_CASE);
    expect_suggestions(&dialog.get_by_test_id("task-labels"), labels);
    page.press("Escape");
    dialog.wait_hidden(WHOLE_CASE);
}

/// Starts an automation for cards with a label, and leaves it without saving.
#[track_caller]
fn expect_suggestions_for_an_automation(page: &Page, labels: &[&str]) {
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .locator("text=Planning")
        .first()
        .click();
    let manager = page.get_by_test_id("board-manager-dialog");
    manager
        .locator(r#"[data-testid="column-automation-add"][data-trigger="enter"]"#)
        .click();
    page.locator(r#"[data-testid="column-automation-picker-type"][data-type="notify"]"#)
        .click();
    let condition = page.get_by_test_id("edit-automation-card-condition");
    if condition.get_attribute("data-open").as_deref() != Some("true") {
        condition
            .get_by_test_id("edit-automation-card-condition-header")
            .click();
    }
    let switch = condition.get_by_test_id("edit-automation-card-condition-switch");
    if switch.get_attribute("aria-checked").as_deref() != Some("true") {
        switch.click();
    }
    condition
        .get_by_test_id("edit-automation-add-condition")
        .click();
    page.get_by_test_id("edit-automation-add-condition-labels")
        .click();
    expect_suggestions(
        &condition.get_by_test_id("edit-automation-condition-labels"),
        labels,
    );

    page.get_by_test_id("edit-automation-cancel").click();
    manager
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    manager.wait_detached(WHOLE_CASE);
}

#[track_caller]
fn go_to_project(page: &Page, name: &str) {
    page.locator(&format!("[role=\"button\"]:has-text(\"{name}\")"))
        .click();
}

fn stays_until_deleted() {
    let page = open(&json!({ "0": [NEW], "18": [OLD], "19": [OLD] }));
    open_labels(&page);
    for label in [NEW, OLD] {
        let name = row(&page, label).get_by_text_exactly(label);
        expect(&name).to_have_css("color", NO_COLOR);
    }
    close_labels(&page);

    expect_suggestions_for_a_card(&page, &[NEW, OLD]);
    expect_suggestions_for_an_automation(&page, &[NEW, OLD]);

    // The other project has none of them. On the way back they are there again.
    let done = page
        .locator(r#"[data-swimlane-name="Done"]"#)
        .get_by_test_id("compact-title");
    go_to_project(&page, "Project beta");
    expect(&done).to_have_count(0);
    open_labels(&page);
    expect(&page.get_by_text("No labels yet")).to_be_visible();
    close_labels(&page);
    go_to_project(&page, "Project alpha");
    expect(&done).to_have_count(15);
    open_labels(&page);
    expect(&row(&page, NEW)).to_be_visible();
    expect(&row(&page, OLD)).to_be_visible();

    // The question counts the cards in Done too.
    row(&page, OLD)
        .get_by_role(&Role::named("button", "Delete label"))
        .click();
    expect(&page.get_by_text("This will remove the label from 2 items.")).to_be_visible();
    page.get_by_role(&Role::exactly("button", "Delete")).click();
    // The answer is a click outside of the list, which closes it.
    expect(&add_label(&page)).to_have_count(0);
    open_labels(&page);
    expect(&row(&page, NEW)).to_be_visible();
    expect(&row(&page, OLD)).to_have_count(0);
    close_labels(&page);
    expect_suggestions_for_a_card(&page, &[NEW]);
}

fn button_under_many_labels() {
    let labels: Vec<String> = (0..200).map(|index| format!("label-{index:03}")).collect();
    let page = open(&json!({ "19": labels }));
    open_labels(&page);
    expect(&page.get_by_text_exactly("label-199")).to_be_attached();
    let footer = page.get_by_test_id("labels-popover-footer");
    expect(&footer).to_be_in_viewport_by(0.9);
    footer
        .get_by_role(&Role::named("button", "Add Label"))
        .click();
    expect(&footer.get_by_placeholder("Label name")).to_be_in_viewport_by(0.9);
}
