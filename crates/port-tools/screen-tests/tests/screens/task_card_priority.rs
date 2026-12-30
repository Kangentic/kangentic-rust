//! The priority and the labels of a task on its card.
//!
//! The priority is a small meter in the row of the title, so that a card without labels needs no row for it. The lowest priority
//! draws nothing. The line above the foot of a card closes the row of labels, and is there only with such a row.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task card priority and labels > the meter is bare in the title row after #N, the label row holds labels only, and the footer rule closes that row alone",
        look_of_cards,
    ),
    (
        "Task card priority and labels > a running Browser pane puts the globe last, after the meter",
        globe,
    ),
    (
        "Task card priority and labels > hovering the title shows the whole title",
        whole_title,
    ),
    (
        "Task card priority and labels > the bare mark shows its level in the hover tip",
        level_in_tip,
    ),
    (
        "Task card priority and labels > the task detail header carries no priority badge",
        detail_header,
    ),
    (
        "Task card priority and labels > an agent update to priority repaints the card without a reload",
        update_by_agent,
    ),
    (
        "the Priority and Labels settings hide each on cards independently",
        settings,
    ),
]);

const PROJECT: &str = "proj-card-priority";
const LABELLED: &str = "task-priority-labelled";
const LABELLED_TITLE: &str =
    "Show failing checks on the card so a reviewer sees them before opening the pull request";
/// It has a label and the lowest priority.
const PLAIN: &str = "task-priority-none";
const PLAIN_TITLE: &str = "Rename the base picker local";
/// Its agent has said something. It has a priority and no label.
const TRAIL: &str = "task-priority-trail";
/// The same with a label and without a priority.
const LABELLED_TRAIL: &str = "task-labelled-trail";
const DONE: &str = "task-priority-done";

const NUMBER_THEN_METER: &str =
    r#"[data-testid="task-card-display-id"] + [data-testid="priority-pill"]"#;

#[track_caller]
fn open_board() -> Page {
    let page = launch_seeded(&fill(
        include_str!("seeds/task_card_priority.js"),
        &[
            ("PROJECT", PROJECT),
            ("LABELLED", LABELLED),
            ("LABELLED_TITLE", LABELLED_TITLE),
            ("PLAIN", PLAIN),
            ("PLAIN_TITLE", PLAIN_TITLE),
            ("TRAIL", TRAIL),
            ("LABELLED_TRAIL", LABELLED_TRAIL),
            ("DONE", DONE),
        ],
    ));
    card(&page, LABELLED).wait_visible(15_000);
    page
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

fn title_row(page: &Page, task: &str) -> Locator {
    card(page, task).locator("[data-card-title-row]")
}

fn meter(page: &Page, task: &str) -> Locator {
    card(page, task).get_by_test_id("priority-pill")
}

/// The meter that lies in the row of the title itself.
fn meter_in_title_row(page: &Page, task: &str) -> Locator {
    card(page, task).locator(r#"[data-card-title-row] > [data-testid="priority-pill"]"#)
}

fn label_row(page: &Page, task: &str) -> Locator {
    card(page, task).get_by_test_id("task-pills")
}

/// Writes a setting the way its switch does.
#[track_caller]
fn configure(page: &Page, settings: &Value) {
    page.evaluate_with(
        "(settings) => window.__zustandStores.config.getState().updateConfig(settings)",
        settings,
    );
}

/// Whether the foot of a card has its line. Each element has a border in this app, and most are 0 pixels wide. The panel of the
/// terminals has the id of a task too, so this looks in the columns.
#[track_caller]
fn has_footer_line(page: &Page, task: &str) -> bool {
    let footer = page
        .locator(&format!(r#"[data-swimlane-name] [data-task-id="{task}"]"#))
        .locator(r#"[data-testid="usage-bar"], [data-testid="status-bar"]"#)
        .first();
    footer.wait_visible(5_000);
    footer.evaluate("(element) => parseFloat(getComputedStyle(element).borderTopWidth) > 0") == true
}

#[track_caller]
fn expect_footer_line(page: &Page, task: &str, is_there: bool) {
    poll(|| has_footer_line(page, task)).to_be(is_there);
}

fn look_of_cards() {
    let page = open_board();
    let mark = meter_in_title_row(&page, LABELLED);
    let bars = mark.get_by_test_id("priority-meter");
    expect(&mark).to_have_accessible_name("Priority: High");
    expect(&mark).to_have_attribute("data-variant", "inline");
    // Four levels lie above the lowest, and this is the third.
    expect(&bars.locator("> span")).to_have_count(4);
    expect(&bars.locator("[data-filled]")).to_have_count(3);
    expect(&card(&page, LABELLED).locator(NUMBER_THEN_METER)).to_have_count(1);

    let labels = label_row(&page, LABELLED);
    expect(&labels.locator("> *")).to_have_texts(&["ui", "git"]);
    expect(&labels.get_by_test_id("priority-pill")).to_have_count(0);

    meter_takes_no_room(&page);

    expect(&label_row(&page, PLAIN)).to_have_text("refactor");
    expect(&meter(&page, PLAIN)).to_have_count(0);

    // Without the words of the agent the line would be there for another reason.
    expect(&card(&page, TRAIL).get_by_test_id("task-card-trail")).to_be_visible();
    expect(&card(&page, LABELLED_TRAIL).get_by_test_id("task-card-trail")).to_be_visible();
    expect(&meter_in_title_row(&page, TRAIL)).to_have_accessible_name("Priority: Medium");
    expect(&label_row(&page, TRAIL)).to_have_count(0);
    expect_footer_line(&page, TRAIL, false);
    expect_footer_line(&page, LABELLED_TRAIL, true);

    let done = card(&page, DONE);
    let after_title = r#"[data-testid="compact-title"] ~ [data-testid="priority-pill"]"#;
    expect(&done.locator(after_title)).to_have_accessible_name("Priority: Urgent");
    expect(&done.locator(NUMBER_THEN_METER)).to_have_count(1);
    let in_label_row = r#"[data-testid="task-pills"] [data-testid="priority-pill"]"#;
    expect(&done.locator(in_label_row)).to_have_count(0);
}

/// The meter has no frame and no space of its own, and lies in the middle of its row.
#[track_caller]
fn meter_takes_no_room(page: &Page) {
    let mark = meter(page, LABELLED);
    let look = mark.evaluate(
        "(element) => {
          const style = getComputedStyle(element);
          return { background: style.backgroundColor, border: style.borderTopWidth, width: element.getBoundingClientRect().width };
        }",
    );
    assert_eq!(look["background"], "rgba(0, 0, 0, 0)");
    assert_eq!(look["border"], "0px");
    let width = look["width"].as_f64().expect("a number of pixels");
    assert!(width > 17.0, "{width}");
    assert!(width < 19.0, "{width}");

    let row = title_row(page, LABELLED).bounding_box();
    let row_without = title_row(page, PLAIN).bounding_box();
    let higher = (row.height - row_without.height).abs();
    assert!(higher <= 0.5, "{higher}");
    let bars = mark.get_by_test_id("priority-meter").bounding_box();
    assert!((bars.height - 10.0).abs() <= 0.5, "{}", bars.height);
    let middle = |area: Area| area.middle().1;
    let off = (middle(bars) - middle(row)).abs();
    assert!(off <= 1.0, "{off}");
}

/// Says which tasks have a page open in their Browser pane.
#[track_caller]
fn set_browser_tasks(page: &Page, tasks: &Value) {
    page.evaluate_with(
        "(tasks) => { window.__zustandStores.session.setState({ browserGuestTasks: new Map(tasks) }); }",
        tasks,
    );
}

fn globe() {
    let page = open_board();
    let row = title_row(&page, LABELLED);
    set_browser_tasks(&page, &json!([[LABELLED, 1]]));
    let in_order = format!(r#"{NUMBER_THEN_METER} + [data-testid="task-card-browser-alive"]"#);
    expect(&row.locator(&in_order)).to_have_count(1);
    set_browser_tasks(&page, &json!([]));
    expect(&row.get_by_test_id("task-card-browser-alive")).to_have_count(0);
}

fn whole_title() {
    let page = open_board();
    let title = card(&page, LABELLED).get_by_test_id("task-card-title");
    // Only the tip has all of it, because the card cuts it short.
    let is_cut = title.evaluate("(element) => element.scrollWidth > element.clientWidth");
    assert_eq!(is_cut, true);
    title.hover();
    let tip = page.locator("[data-tooltip]");
    expect(&tip).to_have_text(LABELLED_TITLE);
    page.mouse_move(2.0, 2.0);
    expect(&tip).to_have_count(0);
}

fn level_in_tip() {
    let page = open_board();
    meter(&page, LABELLED).hover();
    let tip = page.locator("[data-tooltip]");
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("role", "tooltip");
    expect(&tip).to_have_text("High");
    page.mouse_move(2.0, 2.0);
    expect(&tip).to_have_count(0);
}

fn detail_header() {
    let page = open_board();
    card(&page, TRAIL).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    expect(&dialog.get_by_test_id("task-display-id")).to_be_visible();
    expect(&dialog.get_by_test_id("priority-pill")).to_have_count(0);
    page.press("Escape");
    expect(&dialog).to_have_count(0);
}

fn update_by_agent() {
    let page = open_board();
    page.evaluate_with(
        "async ([id, title, project]) => {
          await window.electronAPI.tasks.update({ id, priority: 4 });
          window.__mockFireTaskUpdatedByAgent?.(id, title, project);
        }",
        [PLAIN, PLAIN_TITLE, PROJECT],
    );
    expect(&meter_in_title_row(&page, PLAIN)).to_have_accessible_name("Priority: Urgent");
}

fn settings() {
    set_timeout(60_000);
    let page = open_board();
    configure(&page, &json!({ "showTaskPriority": false }));
    expect(&meter(&page, LABELLED)).to_have_count(0);
    expect(&meter(&page, DONE)).to_have_count(0);
    expect(&label_row(&page, LABELLED).locator("> *")).to_have_texts(&["ui", "git"]);
    configure(&page, &json!({ "showTaskPriority": true }));
    expect(&meter(&page, LABELLED)).to_have_count(1);

    configure(&page, &json!({ "showTaskLabels": false }));
    expect(&label_row(&page, LABELLED)).to_have_count(0);
    expect(&meter_in_title_row(&page, LABELLED)).to_have_count(1);
    expect_footer_line(&page, LABELLED_TRAIL, false);
}
