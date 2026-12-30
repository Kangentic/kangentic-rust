//! The field for artifacts in the form of a task. A new link is typed or pasted into a field that opens from a row below the others.
use serde_json::json;

use super::{
    FIGMA, MIRO, PASTED, WIKI, chip, dialog, form_rows, link_cards, open_board, open_form,
    open_task, open_view_from_chip, press_escape_at_document,
};
use crate::board::let_any_close_finish;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::steps::set_timeout;

fn add_input(page: &Page) -> Locator {
    page.get_by_test_id("artifact-add-input")
}

#[track_caller]
fn open_add_field(page: &Page) -> Locator {
    page.get_by_test_id("artifact-add").click();
    let input = add_input(page);
    expect(&input).to_be_focused();
    input
}

#[track_caller]
fn paste(input: &Locator, text: &str) {
    input.evaluate_with(
        "(element, text) => {
          const clipboardData = new DataTransfer();
          clipboardData.setData('text', text);
          element.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
        }",
        text,
    );
}

pub fn edit_and_save() {
    let page = open_board(&json!({ "tasks": [
        { "id": "task-edit", "title": "Edit links", "artifacts": [FIGMA, MIRO, WIKI] },
    ] }));
    open_form(&page, "task-edit", "Edit links");
    let rows = form_rows(&page);
    let (first, second, third) = (rows.nth(0), rows.nth(1), rows.nth(2));
    let name = first.get_by_test_id("artifact-name");
    let name_input = first.get_by_test_id("artifact-name-input");
    expect(&rows).to_have_count(3);
    // A row is text and no field. A link without a name shows itself once.
    expect(&name).to_have_text("My File");
    expect(&name_input).to_have_count(0);
    expect(&third.get_by_test_id("artifact-name")).to_have_count(0);
    expect(&third.get_by_test_id("artifact-link")).to_contain_text("wiki.example.com");

    // The space between two words was once lost while somebody typed.
    first.get_by_test_id("artifact-rename").click();
    expect(&name_input).to_be_focused();
    name_input.press_sequentially("Filter chips");
    expect(&name_input).to_have_value("Filter chips");
    name_input.press("Enter");
    expect(&name).to_have_text("Filter chips");
    expect(&dialog(&page)).to_be_visible();

    // Escape closes the field and not the window.
    first.get_by_test_id("artifact-rename").click();
    name_input.press_sequentially(" v2");
    name_input.press("Escape");
    expect(&name).to_have_text("Filter chips");
    let_any_close_finish(&page);
    expect(&dialog(&page)).to_be_visible();

    third.get_by_test_id("artifact-remove").click();
    second.get_by_test_id("artifact-remove").click();
    expect(&rows).to_have_count(1);
    let input = open_add_field(&page);
    paste(&input, PASTED);
    expect(&rows).to_have_count(2);
    expect(&input).to_have_value("");

    dialog(&page)
        .get_by_role(&Role::named("button", "Save"))
        .click();
    let saved = chip(&page, "task-edit");
    expect(&saved).to_have_text("Filter chips");
    expect(&saved).to_have_attribute("data-artifact-count", "2");
    dialog(&page).wait_hidden(5_000);
    open_view_from_chip(&page, "task-edit");
    let links = link_cards(&page);
    expect(&links).to_have_count(2);
    expect(&links.nth(0)).to_contain_text("Filter chips");
    expect(&links.nth(1)).to_have_attribute("data-artifact-url", PASTED);
}

pub fn not_a_link() {
    let page = open_board(&json!({ "tasks": [
        { "id": "task-bad", "title": "Bad link", "artifacts": [FIGMA, MIRO] },
    ] }));
    open_form(&page, "task-bad", "Bad link");
    let input = open_add_field(&page);
    input.press_sequentially("the spec is in the wiki");
    input.press("Enter");
    let refusal = "That is not a link. Paste one that starts with http or https.";
    expect(&dialog(&page).get_by_text(refusal)).to_be_visible();
    expect(&form_rows(&page)).to_have_count(2);
}

/// The branch of a task that was started is fixed, so it is text, with the choice of its base beside it.
pub fn branch_and_pr() {
    let page = open_board(&json!({ "tasks": [{
        "id": "task-git", "title": "Git row", "lane": "Code Review", "artifacts": [FIGMA],
        "pr": 1071, "branch": "git-row-ab12cd34",
    }] }));
    open_task(&page, "task-git", "Git row");
    let row = dialog(&page).get_by_test_id("task-git-row");
    expect(&row.get_by_test_id("task-branch-name")).to_have_text("git-row-ab12cd34");
    expect(&row.get_by_test_id("custom-branch-name-input")).to_have_count(0);
    let base = row
        .get_by_test_id("task-branch-shell")
        .get_by_role(&Role::of("button"));
    expect(&base).to_be_visible();
    expect(&row.get_by_test_id("pr-url-input"))
        .to_have_value("https://github.com/owner/repo/pull/1071");

    let places = row.evaluate(
        r#"(row) => {
          const shell = row.querySelector('[data-testid="task-branch-shell"]').getBoundingClientRect();
          const pullRequest = row.querySelector('[data-testid="pr-url-input"]').getBoundingClientRect();
          const artifacts = document.querySelector('[data-testid="artifacts-field"]').getBoundingClientRect();
          return [
            [shell.top, shell.right], [pullRequest.top, pullRequest.left], [row.getBoundingClientRect().bottom, artifacts.top],
          ];
        }"#,
    );
    let [branch, pull_request, below]: [[f64; 2]; 3] =
        serde_json::from_value(places).expect("six places");
    assert!((branch[0] - pull_request[0]).abs() < 3.0);
    assert!(branch[1] < pull_request[1], "Branch does not come first");
    assert!(below[1] >= below[0] - 1.0, "Artifacts begins in the row");
}

pub fn same_link_again() {
    let page = open_board(&json!({ "tasks": [
        { "id": "task-dup", "title": "Dup link", "artifacts": [FIGMA] },
    ] }));
    open_form(&page, "task-dup", "Dup link");
    let rows = form_rows(&page);
    expect(&rows).to_have_count(1);
    let input = open_add_field(&page);
    input.press_sequentially(FIGMA);
    input.press("Enter");
    expect(&rows).to_have_count(1);
    rows.nth(0).get_by_test_id("artifact-remove").click();
    expect(&rows).to_have_count(0);
}

pub fn limit() {
    set_timeout(30_000);
    let almost_all: Vec<String> = (0..49)
        .map(|number| format!("https://wiki.example.com/spec/{number}"))
        .collect();
    let page = open_board(&json!({ "tasks": [
        { "id": "task-full", "title": "Full list", "artifacts": almost_all },
    ] }));
    open_form(&page, "task-full", "Full list");
    let rows = form_rows(&page);
    expect(&rows).to_have_count(49);
    let input = open_add_field(&page);
    // After the 50th the field stays open for one more.
    paste(&input, WIKI);
    expect(&rows).to_have_count(50);
    input.press_sequentially(PASTED);
    input.press("Enter");
    let refusal = pattern("A task keeps at most 50 artifacts", "");
    expect(&dialog(&page).get_by_text(refusal)).to_be_visible();
    expect(&rows).to_have_count(50);
    expect(&input).to_have_value(PASTED);

    input.fill("");
    input.press("Escape");
    expect(&input).to_have_count(0);
    expect(&page.get_by_test_id("artifact-add")).to_be_disabled();
}

pub fn escape() {
    let page = open_board(&json!({ "tasks": [
        { "id": "task-esc", "title": "Escape link", "artifacts": [FIGMA] },
    ] }));
    open_form(&page, "task-esc", "Escape link");
    let input = open_add_field(&page);
    input.press_sequentially(PASTED);
    input.press("Escape");
    expect(&input).to_have_count(0);
    let_any_close_finish(&page);
    expect(&dialog(&page)).to_be_visible();
    // The field loses the keyboard as it goes, which must not add what was in it.
    expect(&page.get_by_test_id("artifact-add")).to_be_visible();
    expect(&form_rows(&page)).to_have_count(1);
}

pub fn unsaved() {
    let page = open_board(&json!({ "tasks": [
        { "id": "task-dirty", "title": "Dirty links", "artifacts": [FIGMA] },
    ] }));
    open_form(&page, "task-dirty", "Dirty links");
    let rows = form_rows(&page);
    paste(&open_add_field(&page), PASTED);
    expect(&rows).to_have_count(2);

    press_escape_at_document(&page);
    let question = page.get_by_test_id("task-detail-unsaved-confirm");
    expect(&question).to_be_visible();
    expect(&question.locator("h3")).to_have_text("Save changes before closing?");
    question
        .get_by_role(&Role::named("button", "Keep editing"))
        .click();
    expect(&question).to_be_hidden();
    expect(&rows).to_have_count(2);

    press_escape_at_document(&page);
    question
        .get_by_role(&Role::exactly("button", "Discard"))
        .click();
    expect(&dialog(&page)).timeout(8_000).to_have_count(0);
    expect(&chip(&page, "task-dirty")).to_be_visible();
}

/// A task that runs opens on its terminal, so Cancel goes back there and the form can be opened again in the same window.
pub fn cancel() {
    let page = open_board(&json!({ "tasks": [{
        "id": "task-cancel", "title": "Cancel links", "lane": "Code Review", "artifacts": [FIGMA, MIRO], "running": true,
    }] }));
    open_task(&page, "task-cancel", "Cancel links");
    let view = dialog(&page).get_by_test_id("artifacts-view-toggle");
    let field = page.get_by_test_id("artifacts-field");
    let rows = form_rows(&page);
    let edit = || {
        dialog(&page)
            .get_by_role(&Role::exactly("button", "Actions"))
            .click();
        page.get_by_role(&Role::of("menu"))
            .get_by_role(&Role::named("button", "Edit"))
            .click();
        expect(&field).to_be_visible();
    };
    view.click();
    edit();
    expect(&rows).to_have_count(2);
    paste(&open_add_field(&page), PASTED);
    expect(&rows).to_have_count(3);

    dialog(&page)
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    expect(&field).to_have_count(0);
    expect(&dialog(&page)).to_be_visible();
    // The view was open before the form, so it is there again.
    expect(&link_cards(&page)).to_have_count(2);

    edit();
    view.click();
    expect(&link_cards(&page)).to_have_count(2);
    view.click();
    expect(&rows).to_have_count(2);
}
