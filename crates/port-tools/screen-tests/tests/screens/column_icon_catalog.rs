//! A column with an icon outside the usual few shows it on its first frame after a project switch, the icon picker finds and marks the
//! right icon, and the overview of the Board Manager does not hide a name that no icon has.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::app::{WINDOW, fill, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role, pattern};
use crate::page::{Open, Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "column icons outside the core set > an icon picked in the icon picker shows in the Icon field, and the picker opens again with its icons",
        picked_icon,
    ),
    (
        "column icons outside the core set > a project switch paints a non-core column icon on its first frame",
        first_frame_after_a_switch,
    ),
    (
        "icon picker selection > a search that hits no icon says so in place of an empty box",
        search_without_a_hit,
    ),
    (
        "icon picker selection > a column saved under a renamed icon opens the picker with its canonical tile selected, and no other",
        renamed_icon,
    ),
    (
        "icons outside the core set, on surfaces with their own seed > a shortcut pill with a non-core icon paints it on its first frame after a project switch",
        shortcut_pill,
    ),
    (
        "icons outside the core set, on surfaces with their own seed > the Board Manager overview draws a dot, not the role default, for an icon that does not resolve",
        overview_dot,
    ),
]);

/// The column that only the second project has.
const VERIFY: &str = "Verify";

/// Two projects with the usual columns, changed where `lanes` says so. Tells whether the page has asked for the file with all icons.
/// The Rust app has them in its program and never asks. When some requests were lost, this counts as asked.
#[track_caller]
fn launch(lanes: &Value) -> (Page, Arc<AtomicBool>) {
    launch_with(lanes, "")
}

/// The same with one more seed.
#[track_caller]
fn launch_with(lanes: &Value, more: &str) -> (Page, Arc<AtomicBool>) {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/column_icon_catalog.js"),
        &[("LANES", &lanes.to_string())],
    );
    let page = mock_page(&how, &[], &[&seed, more]);
    let is_asked = Arc::new(AtomicBool::new(false));
    let ear = Arc::clone(&is_asked);
    page.on_request(move |request| {
        if request.method.is_empty() || request.url.contains("/icon-catalog") {
            ear.store(true, Ordering::Relaxed);
        }
    });
    load_app(&page);
    page.locator(r#"[data-swimlane-name="Testing"]"#)
        .wait_visible(15_000);
    (page, is_asked)
}

/// Opens the Board Manager on a column by its name on the board.
#[track_caller]
fn open_board_manager(page: &Page, column: &str) {
    page.locator(&format!(r#"[data-swimlane-name="{column}"]"#))
        .locator(&format!("text={column}"))
        .click();
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();
}

fn first_frame_after_a_switch() {
    let lanes = json!([
        { "project": "proj-icons-b", "lane": "Testing", "patch": { "name": VERIFY, "icon": "rocket" } },
    ]);
    let (page, is_asked) = launch(&lanes);
    // With all icons there already, the switch would show nothing of how it waits for them.
    assert!(!is_asked.load(Ordering::Relaxed));
    let place = format!(r#"[data-swimlane-name="{VERIFY}"]"#);
    watch_icon(&page, &place);
    open_other_project(&page);
    expect(&page.locator(&place).locator("svg.lucide-rocket")).to_be_visible();
    assert_never_without_icon(&page);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

/// Writes down whether this place has its icon, at each change of the page from the moment it is there.
#[track_caller]
fn watch_icon(page: &Page, place: &str) {
    page.evaluate_with(
        "(place) => {
          window.iconStates = [];
          const look = () => {
            const element = document.querySelector(place);
            if (element) window.iconStates.push(element.querySelector('svg.lucide-rocket') !== null);
          };
          new MutationObserver(look).observe(document.body, { childList: true, subtree: true, attributes: true });
        }",
        place,
    );
}

#[track_caller]
fn assert_never_without_icon(page: &Page) {
    let states: Vec<bool> = page.read("() => window.iconStates", ());
    assert!(!states.is_empty(), "nobody saw it come");
    let without_icon = states.iter().filter(|has_icon| !**has_icon).count();
    assert_eq!(without_icon, 0, "it was there before its icon");
}

#[track_caller]
fn open_other_project(page: &Page) {
    page.evaluate("() => window.__zustandStores.project.getState().openProject('proj-icons-b')");
}

/// The other project is the first to need an icon outside the usual few, and needs it only for the button of its shortcut.
fn shortcut_pill() {
    let shortcut = include_str!("seeds/column_icon_catalog_shortcut.js");
    let (page, is_asked) = launch_with(&json!([]), shortcut);
    // With all icons there already, the switch would show nothing of how it waits for them.
    assert!(!is_asked.load(Ordering::Relaxed));
    open_other_project(&page);
    // The shortcuts come to the store with their icons.
    poll(|| page.evaluate("() => window.__zustandStores.board.getState().shortcuts.length"))
        .timeout(10_000)
        .to_be(1);
    let place = r#"[data-testid="shortcut-pill-launch-pad"]"#;
    watch_icon(&page, place);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Plan the launch")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    let pill = page.locator(place);
    expect(&pill).to_be_visible();
    expect(&pill.locator("svg.lucide-rocket")).to_be_visible();
    assert_never_without_icon(&page);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

fn picked_icon() {
    let (page, _) = launch(&json!([]));
    open_board_manager(&page, "Testing");
    let field = page.get_by_test_id("board-manager-icon");
    field.click();
    let rocket = page.get_by_role(&Role::exactly("button", "Rocket"));
    expect(&rocket).to_be_visible();

    rocket.click();
    expect(&field.locator("svg.lucide-rocket")).to_be_visible();
    expect(&rocket).to_be_hidden();
    // With the icons there already, the line that says they load never shows, not even for one frame.
    page.evaluate(
        "() => {
          window.sawLoading = false;
          new MutationObserver(() => {
            if (document.querySelector('[data-testid=\"icon-picker-loading\"]')) window.sawLoading = true;
          }).observe(document.body, { childList: true, subtree: true });
        }",
    );
    field.click();
    expect(&rocket).to_be_visible();
    assert_eq!(page.evaluate("() => window.sawLoading"), false);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

/// The board with an icon under the name it had in an older version, and the picker open on it.
#[track_caller]
fn open_picker_on_renamed_icon() -> Page {
    let lanes = json!([
        { "project": "proj-icons-a", "lane": "Testing", "patch": { "icon": "triangle-alert" } },
    ]);
    let (page, _) = launch(&lanes);
    open_board_manager(&page, "Testing");
    page.get_by_test_id("board-manager-icon").click();
    expect(&page.locator("button[aria-pressed]").first())
        .timeout(10_000)
        .to_be_visible();
    page
}

fn search_without_a_hit() {
    let page = open_picker_on_renamed_icon();
    let no_match = page.get_by_text("No icons match");
    expect(&no_match).to_have_count(0);
    page.get_by_placeholder("Search icons...")
        .fill("no such icon");
    expect(&no_match).to_be_visible();
    expect(&page.locator("button[aria-pressed]")).to_have_count(0);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

fn renamed_icon() {
    let page = open_picker_on_renamed_icon();
    let selected = page.locator(r#"button[aria-pressed="true"]"#);
    expect(&selected).to_have_count(1);
    expect(&selected).to_have_accessible_name(pattern("triangle exclamation point", "i"));
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

/// The board shows the usual icon of To Do for a name that no icon has. The overview shows a dot, so that a wrong name stands out.
fn overview_dot() {
    let lanes = json!([
        { "project": "proj-icons-a", "lane": "To Do", "patch": { "icon": "not-a-real-icon-xyz" } },
        { "project": "proj-icons-a", "lane": "Done", "patch": { "icon": null } },
    ]);
    let (page, _) = launch(&lanes);
    open_board_manager(&page, "Testing");
    page.get_by_test_id("board-manager-tab-all").click();
    let rows = page.get_by_test_id("board-manager-overview-row");
    expect(&rows.first()).to_be_visible();
    let name_cell = |column: &str| rows.having_text(column).first().locator("td").first();

    let todo = name_cell("To Do");
    expect(&todo).to_be_visible();
    expect(&todo.locator(r#"[class*="w-2.5"][class*="rounded-full"]"#)).to_have_count(1);
    let icons = todo.locator("svg").count();
    assert_eq!(
        icons, 0,
        "the usual icon was drawn over a name that is wrong"
    );

    // A column without an icon of its own has its usual one, so a row can show icons.
    expect(&name_cell("Done").locator("svg.lucide-circle-check-big")).to_be_visible();
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}
