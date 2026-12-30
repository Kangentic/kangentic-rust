//! The small label beside the branch in the Changes panel, which names what a task was cut from. Without these a user takes a task from
//! a release for one from the project's default branch, or reads a shortened name that no tag has.
use serde_json::json;

use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::in_order(&[
    (
        "Changes panel: base-branch divergence label > shows the bare branch name for a task cut from the project default base branch, with the full sentence on hover",
        default_base,
    ),
    (
        "Changes panel: base-branch divergence label > shows the bare branch name for a task cut from a custom base branch, with the full sentence on hover",
        custom_base,
    ),
    (
        "Changes panel: base-branch divergence label > marks a base that is a tag with the tag icon",
        tag_base,
    ),
    (
        "Changes panel: base-branch divergence label > shows a tag named with 14 hex characters whole, not cut to a short SHA",
        hex_tag_base,
    ),
]);

/// One project with four tasks, each cut from another base.
#[track_caller]
fn launch() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_panel_base_label.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// Runs a case with the Changes panel of a task open on the page they share, and closes both for the next one.
#[track_caller]
fn with_changes_of(title: &str, case: impl FnOnce(&Page, &Locator)) {
    let page = shared(launch);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator(&format!("text={title}"))
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    let toggle = page.get_by_test_id("changes-toggle");
    if !page.get_by_test_id("changes-file-tree").is_visible() {
        toggle.click();
    }

    case(&page, &page.get_by_test_id("changes-base-label"));

    toggle.click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}

fn default_base() {
    with_changes_of("Default Base Task", |_, badge| {
        expect(badge).timeout(8_000).to_be_visible();
        // Only the name of the branch, without "off" or "based on".
        expect(badge).to_have_text("main");
        expect(badge).to_have_accessible_description("Based on main, the project default");
        // The usual base has the quiet tone, as in the graph.
        expect(badge).to_have_class(pattern("border-edge-subtle", ""));
        expect(badge)
            .not()
            .to_have_class(pattern("border-accent", ""));
    });
}

fn custom_base() {
    with_changes_of("Custom Base Task", |_, badge| {
        expect(badge).timeout(8_000).to_be_visible();
        expect(badge).to_have_text("release/2.0");
        expect(badge)
            .to_have_accessible_description("Based on release/2.0, not the project default");
        // Another base is the surprise, so it has the tone that draws the eye.
        expect(badge).to_have_class(pattern("border-accent", ""));
        expect(badge)
            .not()
            .to_have_class(pattern("border-edge-subtle", ""));
        // A branch has no icon for its kind.
        expect(badge).to_have_attribute("data-base-kind", "branch");
        expect(&badge.locator("svg")).to_have_count(0);
    });
}

fn tag_base() {
    with_changes_of("Tag Base Task", |_, badge| {
        expect(badge).to_have_text("v2.4.0");
        expect(badge).to_have_attribute("data-base-kind", "tag");
        expect(&badge.locator("svg")).to_have_count(1);
        expect(badge).to_have_accessible_description("Based on v2.4.0, not the project default");
    });
}

fn hex_tag_base() {
    with_changes_of("Hex Tag Base Task", |page, badge| {
        expect(badge).to_have_attribute("data-base-kind", "tag");
        expect(badge).to_have_text("202401011200ab");

        // A label only reads, so it never asks the core to fetch a tag.
        let fetching = page.evaluate(
            "() => (window.__mockGitResolveRefCalls ?? []).filter((call) => call.fetchTag)",
        );
        assert_eq!(fetching, json!([]), "the label fetched a tag");
    });
}
