//! Without these a user can lose the color, the order or the collapsed state of a column, or the width of the project panel, or see
//! a board that was never stored.
use serde_json::{Value, json};

use crate::app::{fill, open_app, settle_frames};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::gestures::{settle_keyboard_drag, sidebar_style_width};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a color of its own survives a rename and Save, and a preset picked and saved is drawn on the header and the list",
        colors,
    ),
    (
        "dragging a header grip saves the new order, and To Do keeps the first place",
        drag_saves_order,
    ),
    (
        "Escape during a keyboard drag of a column saves nothing",
        escape_saves_nothing,
    ),
    (
        "a refused order is put back on the board and said in a notice",
        refused_order,
    ),
    (
        "a column collapsed in one project stays open in another and collapsed on the way back",
        collapsed_by_project,
    ),
    (
        "an applied personal board file is read again, and only for the open project",
        applied_file,
    ),
    (
        "a read of the board that answers after a project switch does not paint the other board",
        late_read,
    ),
    (
        "many columns scroll sideways and keep a readable width",
        many_columns,
    ),
    (
        "the app starts with the project panel at the saved width",
        saved_width,
    ),
    (
        "with no width ever saved the project panel still has one",
        no_saved_width,
    ),
    (
        "a panel saved as hidden is shown again at start, at the saved width",
        hidden_panel,
    ),
    (
        "a saved panel wider than the window leaves the board in view",
        panel_too_wide,
    ),
]);

const SIZE: (u32, u32) = (1600, 900);
/// What the settings of the mock have.
const SAVED_PANEL_WIDTH: f64 = 224.0;
/// The color that the seed gives to Testing, as a style has it. No preset has it.
const OWN_COLOR: &str = "rgb(18, 52, 86)";

/// Two projects with one board. The first is open. The project panel begins wider than the settings have it, so this waits until
/// the columns stand where they stay.
#[track_caller]
fn open() -> Page {
    let page = open_with(SIZE, 0, &json!({}));
    page.wait_for_function(
        "(width) => parseFloat(document.querySelector('[data-testid=\"sidebar-area\"]').style.width) === width",
        SAVED_PANEL_WIDTH,
        5_000,
    );
    settle_frames(&page, 2);
    let_any_close_finish(&page);
    page
}

#[track_caller]
fn open_with(size: (u32, u32), extra_columns: usize, config: &Value) -> Page {
    let how = Open {
        size: Some(size),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/board_gaps_columns.js"),
        &[
            ("EXTRA_COLUMNS", &extra_columns.to_string()),
            ("CONFIG", &config.to_string()),
        ],
    );
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect(&column(&page, "To Do")).to_be_visible();
    page
}

fn column(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        "[data-testid=\"swimlane\"][data-swimlane-name=\"{name}\"]"
    ))
}

fn header(page: &Page, name: &str) -> Locator {
    column(page, name).get_by_test_id("swimlane-header")
}

fn grip(page: &Page, name: &str) -> Locator {
    column(page, name).get_by_test_id("column-drag-handle")
}

fn project_row(page: &Page, id: &str) -> Locator {
    page.get_by_test_id(&format!("project-row-{id}"))
}

/// The names of the columns as the board draws them, from left to right.
#[track_caller]
fn drawn_order(page: &Page) -> Vec<String> {
    let names = page
        .get_by_test_id("swimlane")
        .evaluate_all("(all) => all.map((lane) => lane.getAttribute('data-swimlane-name') ?? '')");
    serde_json::from_value(names).expect("a list of names")
}

/// The names of the columns as they are stored.
#[track_caller]
fn stored_order(page: &Page) -> Vec<String> {
    page.read(
        "async () => (await window.electronAPI.swimlanes.list()).map((lane) => lane.name)",
        (),
    )
}

#[track_caller]
fn place_of(names: &[String], wanted: &str) -> usize {
    let place = names.iter().position(|name| name == wanted);
    place.expect("the board has the column")
}

/// Drags a column by its grip. The columns glide after a drop, so this first waits until they stand.
#[track_caller]
fn drag_column(page: &Page, name: &str, onto: &str) {
    let_any_close_finish(page);
    let from = grip(page, name).bounding_box();
    let to = column(page, onto).bounding_box();
    let (x, y) = from.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(from.x + 20.0, y, 4);
    page.mouse_move_in(to.middle().0, y, 12);
    // The board has to know which column lies under the last step of the mouse.
    settle_frames(page, 2);
    page.mouse_up();
}

#[track_caller]
fn background(target: &Locator) -> Value {
    target.evaluate("(node) => getComputedStyle(node).backgroundColor")
}

/// Whether anything in the element is filled or drawn with this color.
#[track_caller]
fn paints(target: &Locator, color: &str) -> Value {
    target.evaluate_with(
        "(root, wanted) => [root, ...root.querySelectorAll('*')].some((node) => {
          const style = getComputedStyle(node);
          return style.backgroundColor === wanted || style.color === wanted;
        })",
        color,
    )
}

#[track_caller]
fn saved_color(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "async (name) => (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === name)?.color",
        name,
    )
}

#[track_caller]
fn open_manager(page: &Page, name: &str) -> Locator {
    column(page, name).get_by_text_exactly(name).click();
    let dialog = page.get_by_test_id("board-manager-dialog");
    expect(&dialog).to_be_visible();
    dialog
}

#[track_caller]
fn save(page: &Page) {
    page.get_by_test_id("board-manager-save").click();
    expect(&page.get_by_test_id("board-manager-dialog")).to_have_count(0);
}

fn colors() {
    let page = open();

    // No preset is marked, the custom button has the color, and Save keeps it.
    let dialog = open_manager(&page, "Testing");
    let marked = Role::named("button", pattern(r"\(selected\)$", ""));
    expect(&dialog.get_by_role(&marked)).to_have_count(0);
    let custom = dialog.get_by_role(&Role::named("button", "Custom color"));
    poll(|| background(&custom)).to_be(OWN_COLOR);
    dialog.get_by_test_id("board-manager-name").fill("Checking");
    save(&page);
    poll(|| saved_color(&page, "Checking")).to_be("#123456");
    let header = header(&page, "Checking");
    poll(|| paints(&header, OWN_COLOR)).to_be(true);

    // A preset replaces it in the file, in the header and in the list of columns.
    open_manager(&page, "Checking");
    let preset = Role::named("button", pattern("^Color #[0-9a-f]{6}$", ""));
    let preset = dialog.get_by_role(&preset).first();
    let label = preset.get_attribute("aria-label").unwrap_or_default();
    let hex = label.replacen("Color ", "", 1);
    let painted = background(&preset);
    let painted = painted.as_str().expect("a style is a text");
    preset.click();
    let picked = Role::named("button", format!("Color {hex} (selected)"));
    expect(&dialog.get_by_role(&picked)).to_be_visible();
    let tab = page.locator(r#"[data-testid="board-manager-tab"][data-tab-name="Checking"]"#);
    poll(|| paints(&tab, painted)).to_be(true);
    save(&page);
    poll(|| saved_color(&page, "Checking")).to_be(hex);
    poll(|| paints(&header, painted)).to_be(true);
    poll(|| paints(&header, OWN_COLOR)).to_be(false);

    // So does a color typed below the picker.
    open_manager(&page, "Checking");
    custom.click();
    let current = saved_color(&page, "Checking");
    // The name is a text field too. The one for the color is there when one has the color.
    page.wait_for_function(
        r#"(color) => [...document.querySelectorAll('[data-testid="board-manager-dialog"] input[type="text"]')]
          .some((input) => input.value === color)"#,
        &current,
        5_000,
    );
    let inputs = dialog
        .locator(r#"input[type="text"]"#)
        .locator("visible=true");
    for index in 0..inputs.count() {
        let input = inputs.nth(index);
        if current == input.input_value() {
            input.fill("#654321");
            break;
        }
    }
    save(&page);
    poll(|| saved_color(&page, "Checking")).to_be("#654321");
    poll(|| paints(&header, "rgb(101, 67, 33)")).to_be(true);
}

fn drag_saves_order() {
    let page = open();
    let before = stored_order(&page);
    let planning = place_of(&before, "Planning");
    let mut expected = before.clone();
    expected.swap(planning, planning + 1);

    drag_column(&page, "Planning", &before[planning + 1]);
    poll(|| stored_order(&page)).to_be(expected.clone());
    poll(|| drawn_order(&page)).to_be(expected.clone());

    drag_column(&page, "Planning", "To Do");
    let refusal = page
        .get_by_test_id("toast")
        .having_text("To Do must stay the first column.");
    expect(&refusal).to_be_visible();
    assert_eq!(stored_order(&page), expected);
    assert_eq!(drawn_order(&page), expected);
}

fn escape_saves_nothing() {
    let page = open();
    let before = stored_order(&page);
    let planning = place_of(&before, "Planning");
    page.evaluate(
        "() => {
          window.__reorders = 0;
          const original = window.electronAPI.swimlanes.reorder;
          window.electronAPI.swimlanes.reorder = (ids, project) => {
            window.__reorders += 1;
            return original(ids, project);
          };
        }",
    );
    let reorders = || page.evaluate("() => window.__reorders");
    // Where each column stands before the lift, to know when they are all back.
    let lanes = page.get_by_test_id("swimlane");
    let places = || {
        lanes.evaluate_all("(all) => all.map((lane) => Math.round(lane.getBoundingClientRect().x))")
    };
    let resting = places();

    // A grip lifts its column only when Tab gave it the focus.
    let grip = grip(&page, "Planning");
    grip.focus();
    page.press("Shift+Tab");
    page.press("Tab");
    expect(&grip).to_be_focused();
    page.press("Space");
    expect(&grip).to_have_attribute("aria-pressed", "true");
    settle_keyboard_drag(&page);
    page.press("ArrowRight");
    // What a screen reader is told shows that the column is one place on, so a drop here would move it.
    let told = format!("position {} of", planning + 2);
    let status = page.get_by_role(&Role::of("status")).having_text(told);
    expect(&status).to_have_count(1);
    page.press("Escape");
    expect(&grip)
        .not()
        .to_have_attribute("aria-pressed", "true");
    assert_eq!(reorders(), 0, "Escape saved an order");
    assert_eq!(drawn_order(&page), before);
    expect(&page.locator(".drag-overlay")).to_have_count(0);
    // The arrow must not scroll the board as well. Such a scroll begins a few frames after the key.
    settle_frames(&page, 6);
    poll(places).to_be(resting);

    // A drag by the pointer is surely later, and is the only save.
    drag_column(&page, "Planning", &before[planning + 1]);
    poll(reorders).to_be(1);
}

fn refused_order() {
    let page = open();
    let before = stored_order(&page);
    let planning = place_of(&before, "Planning");
    page.evaluate(
        "() => {
          window.electronAPI.swimlanes.reorder = () => (
            Promise.reject(new Error('The board file is read only'))
          );
        }",
    );
    drag_column(&page, "Planning", &before[planning + 1]);
    let title = page.get_by_test_id("toast").get_by_test_id("toast-title");
    expect(&title).to_have_text("Couldn't reorder columns");
    poll(|| drawn_order(&page)).to_be(before);
}

/// Opens another project and waits until it is the open one.
#[track_caller]
fn switch_to(page: &Page, project: &str) {
    let row = project_row(page, project);
    row.click();
    expect(&row).to_have_attribute("data-active", "true");
}

fn collapsed_by_project() {
    let page = open();
    let strip =
        page.locator(r#"[data-testid="swimlane"][data-swimlane-name="Planning"][data-collapsed]"#);
    column(&page, "Planning")
        .get_by_test_id("column-menu-btn")
        .click();
    page.get_by_test_id("column-menu-collapse").click();
    expect(&strip).to_have_count(1);
    switch_to(&page, "proj-beta");
    expect(&column(&page, "Planning")).to_be_visible();
    expect(&strip).to_have_count(0);
    switch_to(&page, "proj-alpha");
    expect(&strip).to_have_count(1);
}

/// Renames Testing in the mock, and says that the personal board file of a project was applied.
#[track_caller]
fn apply_file(page: &Page, name: &str, project: &str) {
    page.evaluate_with(
        "async ([name, project]) => {
          await window.electronAPI.swimlanes.update({ id: 'lane-Testing', name });
          window.__resetIpcCallCounts();
          for (const listener of window.__localApplied) listener(project);
        }",
        [name, project],
    );
}

fn applied_file() {
    let page = open();
    let reads = || -> u64 {
        page.read(
            "() => window.__getIpcCallCounts()['swimlanes.list'] ?? 0",
            (),
        )
    };
    apply_file(&page, "From the file", "proj-beta");
    // Two frames are surely later than a read that was queued.
    settle_frames(&page, 2);
    assert_eq!(reads(), 0, "the file of another project was read");
    expect(&column(&page, "Testing")).to_be_visible();
    apply_file(&page, "From my file", "proj-alpha");
    expect(&column(&page, "From my file")).to_be_visible();
    poll(reads).until(|count| *count > 0);
}

fn late_read() {
    let page = open();
    // The next read of the columns answers only when the test lets it.
    page.evaluate(
        "() => {
          const original = window.electronAPI.swimlanes.list;
          let isHolding = true;
          window.electronAPI.swimlanes.list = (project) => {
            const answer = original(project);
            if (!isHolding) return answer;
            isHolding = false;
            return answer.then((lanes) => {
              const snapshot = lanes.map((lane) => ({ ...lane }));
              window.__held = true;
              return new Promise((resolve) => { window.__release = () => resolve(snapshot); });
            });
          };
        }",
    );
    apply_file(&page, "From my file", "proj-alpha");
    poll(|| page.evaluate("() => window.__held === true")).to_be(true);
    page.evaluate(
        "async () => {
          await window.electronAPI.swimlanes.update({ id: 'lane-Testing', name: 'Testing' });
        }",
    );
    switch_to(&page, "proj-beta");
    expect(&column(&page, "Testing")).to_be_visible();
    // The read of the board just opened has landed, so it cannot cover what the old answer paints.
    settle_frames(&page, 2);
    page.evaluate("() => window.__release()");
    settle_frames(&page, 2);
    expect(&column(&page, "From my file")).to_have_count(0);
    expect(&column(&page, "Testing")).to_be_visible();
    // A later read for the project now open shows that the old answer has been handled.
    apply_file(&page, "Read after", "proj-beta");
    expect(&column(&page, "Read after")).to_be_visible();
    expect(&column(&page, "From my file")).to_have_count(0);
}

fn many_columns() {
    let page = open_with(SIZE, 6, &json!({}));
    expect(&column(&page, "Extra 5")).to_have_count(1);
    let measured = column(&page, "To Do").evaluate(
        r#"(lane) => {
          let scroller = lane.parentElement;
          while (scroller && !['auto', 'scroll'].includes(getComputedStyle(scroller).overflowX)) {
            scroller = scroller.parentElement;
          }
          const widths = [...document.querySelectorAll('[data-testid="swimlane"]')].map((node) => node.offsetWidth);
          return [
            widths.length,
            scroller !== null && scroller.scrollWidth > scroller.clientWidth,
            Math.min(...widths),
          ];
        }"#,
    );
    let (count, is_scrolling, narrowest): (u64, bool, u64) =
        serde_json::from_value(measured).expect("the three values");
    assert!(count >= 12, "only {count} columns");
    assert!(is_scrolling, "the columns do not scroll sideways");
    assert!(narrowest > 180, "a column is only {narrowest} pixels wide");
}

fn sidebar(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-area")
}

/// Waits until the project panel has this width. The handle beside it may add a few pixels.
#[track_caller]
fn expect_sidebar_width(page: &Page, wanted: f64) {
    let width = || {
        sidebar(page)
            .try_bounding_box()
            .map_or(-1.0, |area| area.width)
    };
    poll(width).until(|width| (width - wanted).abs() < 10.0);
}

/// The width that the project panel was given once the saved settings are in. The hidden status bar, which each caller saves too,
/// shows that they are. The width before that is 400 as well.
#[track_caller]
fn width_after_config(page: &Page) -> f64 {
    expect(&page.get_by_test_id("app-status-bar")).to_have_count(0);
    settle_frames(page, 2);
    sidebar_style_width(page)
}

fn saved_width() {
    let config = json!({ "sidebarVisible": true, "sidebar": { "width": 300 } });
    let page = open_with(SIZE, 0, &config);
    expect_sidebar_width(&page, 300.0);
}

fn no_saved_width() {
    let config = json!({ "sidebarVisible": true, "sidebar": {}, "statusBarVisible": false });
    let page = open_with(SIZE, 0, &config);
    let width = width_after_config(&page);
    assert!((width - 400.0).abs() < 10.0, "it is {width} pixels wide");
}

/// 0.74.0 reads whether the panel is shown from its first settings, before the saved ones are there.
fn hidden_panel() {
    let config = json!({ "sidebarVisible": false, "sidebar": { "width": 300 } });
    let page = open_with(SIZE, 0, &config);
    expect_sidebar_width(&page, 300.0);
    expect(&sidebar(&page)).to_have_attribute("data-open", "true");
}

fn panel_too_wide() {
    let config = json!({
        "sidebarVisible": true, "sidebar": { "width": 3000 }, "statusBarVisible": false,
    });
    let page = open_with((1000, 700), 0, &config);
    // A saved width out of range is not taken.
    let width = width_after_config(&page);
    assert!((width - 400.0).abs() < 10.0, "it is {width} pixels wide");
    expect(&column(&page, "To Do")).to_be_in_viewport();
}
