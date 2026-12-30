//! The Artifacts view of a task's window, and the ways to it: the header, the menu for actions, and the count of a finished task.
use serde_json::{Value, json};

use super::{
    FIGMA, LONG_TITLE, MIRO, NARROW_WINDOW, WIKI, account_in, close_window, dialog, form_rows,
    link_card, link_cards, open_board, open_board_in, open_form, open_task, open_view_from_chip,
    press_escape_at_document,
};
use crate::expect::expect;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::steps::set_timeout;

const OLD_CANVAS: &str = "https://claude.ai/artifact/Old0canvasAaaaaaaaaaaa";
const NEW_CANVAS: &str = "https://claude.ai/artifact/New0canvasBbbbbbbbbbbb";
const OLDER: &str = "2026-11-29T17:08:20.000Z";
const NEWER: &str = "2026-11-29T17:12:16.000Z";

/// A canvas as an agent published it from an account. All of them have one name, so only the account tells them apart.
fn published(url: &str, account: &str, added_at: &str) -> Value {
    json!({
        "url": url, "name": "PR #965 review: slash opening slot and Script import source", "name_from": "publish",
        "source": "publish", "added_at": added_at, "account_id": account,
    })
}

fn accounts() -> Value {
    json!([
        { "id": "account-a", "email": "dev@example.com" },
        { "id": "account-b", "email": "dev.second@example.com" },
    ])
}

/// Opens the view by the menu for actions, which has it at every width.
#[track_caller]
fn open_view_from_actions(page: &Page) {
    dialog(page)
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    page.get_by_test_id("kebab-toggle-artifacts").click();
}

pub fn completed_task() {
    let page = open_board(&json!({ "tasks": [
        { "id": "task-done", "title": "Finished links", "lane": "Done", "artifacts": [FIGMA, MIRO, WIKI], "done": true },
    ] }));
    page.locator(r#"[data-swimlane-name="Done"]"#)
        .wait_visible(10_000);
    page.get_by_text("Finished links").first().click();
    let report = page.get_by_test_id("completed-task-view");
    expect(&report).to_be_visible();
    let count = page.get_by_test_id("completed-artifacts");
    expect(&count).to_be_visible();
    expect(&count).to_have_text("3");
    expect(&count).to_have_accessible_name("Artifacts");
    count.click();
    expect(&link_cards(&page)).to_have_count(3);

    // The view covers the count, so the way back is in the header.
    dialog(&page)
        .get_by_test_id("artifacts-view-toggle")
        .click();
    expect(&page.get_by_test_id("artifacts-view")).to_have_count(0);
    expect(&report).to_be_visible();
    open_view_from_actions(&page);
    expect(&link_cards(&page)).to_have_count(3);
}

pub fn narrowest() {
    let page = open_board_in(
        NARROW_WINDOW,
        &json!({ "tasks": [{
            "id": "task-fold", "title": LONG_TITLE, "lane": "Code Review", "artifacts": [FIGMA, MIRO, WIKI], "running": true,
        }] }),
    );
    open_task(&page, "task-fold", LONG_TITLE);
    open_view_from_actions(&page);
    expect(&link_cards(&page)).to_have_count(3);
    expect(&link_card(&page, WIKI)).to_be_visible();
}

/// A task that went on with another account published its canvas again under the same name. The list then had two equal rows, the old one
/// first, and a user opened the one that their account could not read.
pub fn two_accounts() {
    set_timeout(45_000);
    let page = open_board(&json!({
        "accounts": accounts(),
        "tasks": [
            {
                "id": "task-moved", "title": "Moved mid-work",
                "artifacts": [
                    published(OLD_CANVAS, "account-a", OLDER),
                    { "url": FIGMA, "added_at": "2026-11-29T17:10:00.000Z" },
                    published(NEW_CANVAS, "account-b", NEWER),
                ],
            },
            {
                "id": "task-one-account", "title": "One account",
                "artifacts": [published(OLD_CANVAS, "account-a", OLDER), published(NEW_CANVAS, "account-a", NEWER)],
            },
        ],
    }));
    let overview = page.get_by_test_id("artifacts-view-overview");
    let links = link_cards(&page);
    open_view_from_chip(&page, "task-moved");
    expect(&overview).to_be_visible();
    expect(&links).to_have_count(3);
    expect(&links.nth(0)).to_have_attribute("data-artifact-url", NEW_CANVAS);
    expect(&links.nth(1)).to_have_attribute("data-artifact-url", OLD_CANVAS);
    expect(&account_in(&links.nth(0))).to_contain_text("dev.second@example.com");
    expect(&account_in(&links.nth(1))).to_contain_text("dev@example.com");
    // Nobody published that one.
    expect(&account_in(&links.nth(2))).to_have_count(0);
    for place in 0..3 {
        expect(&links.nth(place)).not().to_contain_text("Claude");
        expect(&links.nth(place)).not().to_contain_text("(2)");
    }
    close_window(&page);

    // With one account for all there is nothing to tell apart.
    open_view_from_chip(&page, "task-one-account");
    expect(&links).to_have_count(2);
    expect(&account_in(&overview)).to_have_count(0);
    close_window(&page);

    open_form(&page, "task-moved", "Moved mid-work");
    let rows = form_rows(&page);
    let first = rows.nth(0);
    expect(&rows).to_have_count(3);
    expect(&first).to_have_attribute("data-artifact-url", NEW_CANVAS);
    expect(&account_in(&first)).to_contain_text("dev.second@example.com");
    let name = first.get_by_test_id("artifact-name").bounding_box();
    let link = first.get_by_test_id("artifact-link").bounding_box();
    assert!(
        link.y > name.middle().1,
        "the link is not below the name: {link:?} and {name:?}"
    );
}

pub fn removed_account() {
    set_timeout(45_000);
    let page = open_board(&json!({
        "accounts": accounts(),
        "removedNames": { "account-gone": "former@example.com" },
        "tasks": [
            {
                "id": "task-removed", "title": "Account removed",
                "artifacts": [published(OLD_CANVAS, "account-gone", OLDER), published(NEW_CANVAS, "account-b", NEWER)],
            },
            {
                "id": "task-link-only", "title": "Link only",
                "artifacts": [
                    published(OLD_CANVAS, "account-a", OLDER),
                    { "url": NEW_CANVAS, "source": "publish", "added_at": NEWER, "account_id": "account-b" },
                ],
            },
            {
                "id": "task-flyout", "title": LONG_TITLE, "lane": "Code Review", "running": true,
                "artifacts": [published(OLD_CANVAS, "account-a", OLDER), published(NEW_CANVAS, "account-b", NEWER)],
            },
        ],
    }));
    let links = link_cards(&page);
    open_view_from_chip(&page, "task-removed");
    expect(&page.get_by_test_id("artifacts-view-overview")).to_be_visible();
    expect(&links).to_have_count(2);
    expect(&links.nth(0)).to_have_attribute("data-artifact-url", NEW_CANVAS);
    expect(&account_in(&links.nth(0))).to_contain_text("dev.second@example.com");
    expect(&account_in(&links.nth(1))).to_contain_text("former@example.com");
    close_window(&page);

    // A row without a name is its link, and has the account all the same.
    open_form(&page, "task-link-only", "Link only");
    expect(&form_rows(&page)).to_have_count(2);
    let row = page.locator(&format!(
        r#"[data-testid="artifact-row"][data-artifact-url="{NEW_CANVAS}"]"#
    ));
    expect(&row.get_by_test_id("artifact-name")).to_have_count(0);
    expect(&row.get_by_test_id("artifact-link")).to_be_visible();
    expect(&account_in(&row)).to_contain_text("dev.second@example.com");
    press_escape_at_document(&page);
    dialog(&page).wait_hidden(3_000);

    open_task(&page, "task-flyout", LONG_TITLE);
    dialog(&page)
        .get_by_test_id("artifacts-view-toggle")
        .click();
    expect(&links).to_have_count(2);
    expect(&links.nth(0)).to_have_attribute("data-artifact-url", NEW_CANVAS);
    expect(&account_in(&links.nth(0))).to_contain_text("dev.second@example.com");
    expect(&account_in(&links.nth(1))).to_contain_text("dev@example.com");
}

pub fn header() {
    let page = open_board(&json!({ "tasks": [{
        "id": "task-header", "title": "Header links", "lane": "Code Review", "artifacts": [FIGMA, MIRO, WIKI], "running": true,
    }] }));
    open_task(&page, "task-header", "Header links");
    // The menu of links that was here is gone.
    expect(&dialog(&page).get_by_test_id("artifacts-button")).to_have_count(0);
    let view = dialog(&page).get_by_test_id("artifacts-view-toggle");
    expect(&view).to_have_accessible_name("Toggle artifacts");
    view.click();
    let links = link_cards(&page);
    expect(&links).to_have_count(3);
    expect(&links.nth(0)).to_have_attribute("data-artifact-url", FIGMA);
    view.click();
    expect(&page.get_by_test_id("artifacts-view")).to_have_count(0);
    expect(&dialog(&page)).to_be_visible();
}
