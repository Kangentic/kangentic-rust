//! How many tasks are paused in each project of the sidebar. Without it, work that stands still in a project nobody looks at is forgotten.
//!
//! Which cards count is tested without a browser. This is what only a page shows: the pair on each row, its tip, that it hides in a narrow
//! list, a click on it, and a count that goes down by itself.
use serde_json::{Value, json};

use crate::app::{fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Sidebar paused count > counts each project's paused cards and lists them in the tip",
        counts_and_lists,
    ),
    (
        "Sidebar paused count > a click on the pair opens its project",
        click_opens,
    ),
    (
        "Sidebar paused count > the pair hides in a list narrower than 280px",
        hides_when_narrow,
    ),
    (
        "Sidebar paused count > three digit counts still leave room for a long project name",
        three_digits,
    ),
    (
        "Sidebar paused count > a resumed card leaves the count at once",
        resumed,
    ),
]);

const ALPHA: &str = "proj-paused-a";
const BETA: &str = "proj-paused-b";
/// Gives Beta a long name and a hundred more cards each that are paused, working and waiting.
const CROWDED_BETA: &str = include_str!("seeds/sidebar_paused_count_crowded.js");

#[track_caller]
fn open(sidebar_width: u32, more: &[&str]) -> Page {
    let how = Open {
        size: Some((1600, 900)),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/sidebar_paused_count.js"),
        &[("SIDEBAR_WIDTH", &sidebar_width.to_string())],
    );
    let mut scripts = vec![seed.as_str()];
    scripts.extend(more);
    let page = open_app(&how, &scripts);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn row(page: &Page, project: &str) -> Locator {
    page.get_by_test_id(&format!("project-row-{project}"))
}

fn paused(page: &Page, project: &str) -> Locator {
    row(page, project).get_by_test_id("sidebar-paused-count")
}

fn counts_and_lists() {
    let page = open(400, &[]);
    let alpha = paused(&page, ALPHA);
    let beta = paused(&page, BETA);

    // A card whose start was blocked and an archived one add nothing.
    expect(&alpha).to_be_visible();
    expect(&alpha).to_have_attribute("aria-label", "2 paused tasks");
    expect(&alpha).to_contain_text("2");
    expect(&beta).to_have_attribute("aria-label", "10 paused tasks");
    expect(&alpha.locator(r#"[data-mark="agent-paused"]"#)).to_have_count(1);

    // It comes after all that is live, right before the menu.
    let neighbours = alpha.evaluate(
        "(pair) => [
          pair.previousElementSibling?.getAttribute('data-testid') ?? null,
          pair.nextElementSibling?.getAttribute('aria-label') ?? null,
        ]",
    );
    assert_eq!(
        neighbours,
        json!([
            "project-terminals-proj-paused-a",
            "Open menu for Project Alpha"
        ])
    );

    // The tip has them in the order of the board.
    alpha.hover();
    let tip = page.get_by_test_id("sidebar-paused-tip");
    let titles = tip.get_by_test_id("sidebar-paused-tip-title");
    let more = page.get_by_test_id("sidebar-paused-tip-more");
    expect(&tip).to_be_visible();
    expect(&titles).to_have_texts(&["Paused while it sat idle", "Paused by hand"]);
    expect(&tip).to_contain_text("#12");
    expect(&tip).to_contain_text("Paused while idle");
    expect(&tip).to_contain_text("#11");
    // After the title come the column and then the state.
    let state_of = |title: &str| {
        titles
            .having_text(title)
            .locator("xpath=following-sibling::span[2]")
    };
    expect(&state_of("Paused while it sat idle")).to_have_text(pattern("^Paused while idle$", ""));
    expect(&state_of("Paused by hand")).to_have_text(pattern("^Paused$", ""));
    expect(&tip).not().to_contain_text("Never started");
    expect(&tip).not().to_contain_text("Archived while paused");
    expect(&more).to_have_count(0);

    // A long list stops after eight.
    page.mouse_move(0.0, 0.0);
    beta.hover();
    expect(&titles).to_have_count(8);
    expect(&more).to_have_text("and 2 more");
}

fn click_opens() {
    let page = open(400, &[]);
    paused(&page, BETA).click();
    expect(&page.get_by_text("Beta paused card 0").first()).to_be_visible();
    let open_project = || -> Value {
        page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
    };
    poll(open_project).to_be(BETA);
}

fn hides_when_narrow() {
    let page = open(200, &[]);
    expect(&paused(&page, ALPHA)).to_be_attached();
    expect(&paused(&page, ALPHA)).to_be_hidden();
}

/// Three digits must not push the name of the project out of its row.
fn three_digits() {
    let page = open(320, &[CROWDED_BETA]);
    let row = row(&page, BETA);
    let counts = row.get_by_test_id("sidebar-activity-counts");
    let paused = paused(&page, BETA);
    expect(&counts).to_have_attribute("aria-label", "100 idle, 100 thinking");
    expect(&paused).to_have_attribute("aria-label", "110 paused tasks");
    expect(&paused).to_be_visible();

    let row = row.bounding_box();
    let name = page
        .get_by_test_id(&format!("project-name-{BETA}"))
        .bounding_box();
    let counts = counts.bounding_box();
    let menu = page
        .get_by_test_id(&format!("project-menu-{BETA}"))
        .bounding_box();
    // Room for a few letters and the dots at the least.
    assert!(name.width > 40.0, "{name:?}");
    assert!(name.right() <= counts.x + 2.0, "{name:?} {counts:?}");
    assert!(menu.right() <= row.right() + 2.0, "{menu:?} {row:?}");
}

fn resumed() {
    let page = open(400, &[]);
    let alpha = paused(&page, ALPHA);
    expect(&alpha).to_have_attribute("aria-label", "2 paused tasks");
    page.evaluate(
        "() => {
          window.__mockFireStatus('sess-a-user', {
            id: 'sess-a-user', taskId: 'task-a-user', projectId: 'proj-paused-a', status: 'running', pid: 4242,
            shell: 'bash', cwd: '/mock/proj-paused-a', startedAt: '2026-12-01T11:00:00.000Z', exitCode: null,
          });
        }",
    );
    expect(&alpha).to_have_attribute("aria-label", "1 paused task");
}
