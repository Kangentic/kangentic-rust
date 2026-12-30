//! The links and canvases of a task: the chip on its card, the field in its form, and the Artifacts view of its window.
//!
//! What a name is and what a save does to the list has tests of its own. These show what a click opens, what a name still shows when there
//! is no room for it, and that a link which was typed or pasted reaches the card.
use serde_json::Value;

use crate::app::{WINDOW, fill, open_app};
use crate::artifacts::card;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

mod in_form;
mod in_window;
mod on_card;

pub const FILE: File = File::free(&[
    (
        "Artifacts on a board card > one link fills the row, shows its name, carries no tip and a click opens it in the default browser",
        on_card::one_link,
    ),
    (
        "Artifacts on a board card > a card with three artifacts: the row fill, the stacked pill, the view a click opens, an unrecognised link and a link card opened both ways",
        on_card::three_links,
    ),
    (
        "Artifacts on a board card > the card menu lists each artifact newest first with its version and age, and a row opens its own artifact",
        on_card::menu,
    ),
    (
        "Artifacts on a board card > a card whose one link has a local copy opens the link, not the copy",
        on_card::link_with_copy,
    ),
    (
        "Artifacts on a board card > a card whose only artifact is a local one opens the Artifacts view on it, and describes the chip as showing artifacts",
        on_card::canvas_alone,
    ),
    (
        "Artifacts on a board card > with links set to open in the Kangentic browser, a card link still opens the default browser, and a canvas row opens the view",
        on_card::links_in_kangentic,
    ),
    (
        "Artifacts on a board card > beside a PR pill at narrow width, the stacked artifacts pill stays one line and the PR keeps its label",
        on_card::beside_pr_narrow,
    ),
    (
        "Artifacts on a board card > beside a PR pill at default width, the stacked artifacts pill stays one line and the PR keeps its label",
        on_card::beside_pr_default,
    ),
    (
        "Artifacts on a board card > a stacked artifacts pill whose first name is cut keeps its chevron whole and inside the pill (#1349)",
        on_card::cut_name,
    ),
    (
        "Artifacts on a board card > beside a PR pill at the Fill floor, the stacked artifacts pill keeps one line and the first name",
        on_card::beside_pr_at_floor,
    ),
    (
        "Artifacts on a board card > beside a PR pill, one artifact and the PR split the row in halves",
        on_card::halves,
    ),
    (
        "Artifacts on a board card > compact density hides the chip",
        on_card::compact,
    ),
    (
        "Editing artifacts > renaming, removing, pasting and saving in the edit form change the card",
        in_form::edit_and_save,
    ),
    (
        "Editing artifacts > text that is not a link shows the error and adds nothing",
        in_form::not_a_link,
    ),
    (
        "Editing artifacts > past To Do, Branch and Pull request share one row, and Branch shows the task branch as text",
        in_form::branch_and_pr,
    ),
    (
        "Artifacts edit form: the add field > a link pasted again can still be removed",
        in_form::same_link_again,
    ),
    (
        "Artifacts edit form: the add field > the 50 artifact limit says so, adds no row and keeps the text",
        in_form::limit,
    ),
    (
        "Artifacts edit form: the add field > Escape throws a typed link away and leaves the task window open",
        in_form::escape,
    ),
    (
        "Artifacts edit form: unsaved edits > an unsaved artifact edit raises the same discard prompt a title edit does",
        in_form::unsaved,
    ),
    (
        "Artifacts edit form: unsaved edits > Cancel discards an added artifact, so re-entering the form shows the saved list",
        in_form::cancel,
    ),
    (
        "Artifacts on the other surfaces > a completed task shows its artifacts as a count in the header strip, and the count opens the Artifacts view",
        in_window::completed_task,
    ),
    (
        "Artifacts on the other surfaces > at the narrowest window the actions menu opens the Artifacts view, which lists the links",
        in_window::narrowest,
    ),
    (
        "Artifacts published from two accounts > the menu names each account under its link, newer publish first, and the edit form puts the link on the second line",
        in_window::two_accounts,
    ),
    (
        "Artifacts published from two accounts > a removed account keeps its name, a link-only row keeps its account line, and the Artifacts view names the accounts",
        in_window::removed_account,
    ),
    (
        "Artifacts in the task window header > the header has one artifacts control, and its view lists the links and hands the body back",
        in_window::header,
    ),
]);

const FIGMA: &str = "https://www.figma.com/design/AbC123xyz/My-File";
const MIRO: &str = "https://miro.com/app/board/uXjVabc123=/";
/// A place that the app has no name for.
const WIKI: &str = "https://wiki.example.com/spec";
const PASTED: &str = "https://docs.google.com/document/d/1AbCdEfGhIjKlMnOp/edit";
const NARROW_WINDOW: (u32, u32) = (900, 700);
/// It would fill the header of a window by itself.
const LONG_TITLE: &str =
    "A task whose title is long enough to claim the header at the narrowest window the app allows";

/// The board with these tasks, in a window that is wide enough for all.
#[track_caller]
fn open_board(seed: &Value) -> Page {
    open_board_in(WINDOW, seed)
}

#[track_caller]
fn open_board_in(size: (u32, u32), seed: &Value) -> Page {
    let how = Open {
        size: Some(size),
        ..Open::default()
    };
    let script = include_str!("seeds/task_artifacts.js");
    let page = open_app(&how, &[&fill(script, &[("SEED", &seed.to_string())])]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

fn chip(page: &Page, task: &str) -> Locator {
    card(page, task).get_by_test_id("task-card-artifacts")
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// The links in the Artifacts view.
fn link_cards(page: &Page) -> Locator {
    page.get_by_test_id("artifacts-view-link-card")
}

fn link_card(page: &Page, url: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="artifacts-view-link-card"][data-artifact-url="{url}"]"#
    ))
}

/// The artifacts in the form.
fn form_rows(page: &Page) -> Locator {
    page.get_by_test_id("artifact-row")
}

fn account_in(row: &Locator) -> Locator {
    row.get_by_test_id("artifact-row-account")
}

/// Clicks the title of a card, and waits for the window of the task.
#[track_caller]
fn open_task(page: &Page, task: &str, title: &str) {
    card(page, task).get_by_text(title).first().click();
    dialog(page).wait_visible(5_000);
}

/// Opens a task in To Do, whose window opens on its form.
#[track_caller]
fn open_form(page: &Page, task: &str, title: &str) {
    open_task(page, task, title);
    expect(&page.get_by_test_id("artifacts-field")).to_be_visible();
}

/// Opens the Artifacts view by the last entry in the menu of a chip.
#[track_caller]
fn open_view_from_chip(page: &Page, task: &str) {
    chip(page, task).click();
    page.get_by_test_id("task-card-artifacts-menu-edit").click();
}

/// Escape does not close a window that shows the Artifacts view.
#[track_caller]
fn close_window(page: &Page) {
    dialog(page).get_by_test_id("task-detail-close").click();
    dialog(page).wait_hidden(5_000);
}

/// Escape for the page itself, which no terminal in the window can take.
#[track_caller]
fn press_escape_at_document(page: &Page) {
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
}

/// From now on keeps what the app opens in the default browser, beginning with nothing.
#[track_caller]
fn track_opened(page: &Page) {
    page.evaluate(
        "() => {
          window.__openedUrls = [];
          window.electronAPI.shell.openExternal = async (url) => { window.__openedUrls.push(url); };
        }",
    );
}

#[track_caller]
fn opened(page: &Page) -> Vec<String> {
    page.read("() => window.__openedUrls", Value::Null)
}

#[track_caller]
fn expect_opened(page: &Page, urls: &[&str]) {
    poll(|| opened(page)).until(|seen| seen == urls);
}
