//! Space and Enter lift a card, a column or a row only where Tab has put the focus. Without these tests a key after a click lifts a card
//! that nobody meant, and a card lifted by the keyboard hangs over the board while the user already types into a terminal.
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::gestures::{focus_by_keyboard, settle_keyboard_drag};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a card focused by a pointer drag does not pick up on Space or Enter",
        no_pickup_after_a_pointer_drag,
    ),
    (
        "a card focused by Tab picks up on Space, cancels on Escape, and drops on Space",
        pickup_after_tab,
    ),
    (
        "a pointer press anywhere cancels a keyboard drag",
        press_cancels,
    ),
    (
        "focus entering a terminal cancels a keyboard drag, and the terminal keeps its keys",
        terminal_focus_cancels,
    ),
    (
        "a focusable child of a card keeps its key: Space on the PR pill never lifts the card",
        pill_keeps_its_key,
    ),
    (
        "ArrowRight moves a keyboard drag into the next column, not onto the card below",
        arrow_to_the_next_column,
    ),
    (
        "a column grip lifts its column from Tab-placed focus only",
        column_grip,
    ),
    (
        "Escape cancels a lifted Board Manager row without closing the Board Manager",
        board_manager_row,
    ),
    (
        "a Board Manager automation row lifts from Tab-placed focus on the row, and Escape cancels it without closing the dialog",
        automation_row,
    ),
    (
        "Space on a pointer-focused card is swallowed rather than scrolling the lane",
        space_is_swallowed,
    ),
    (
        "a real click into a terminal cancels a keyboard drag and the terminal takes focus",
        terminal_click_cancels,
    ),
    (
        "the tracker survives the Board Manager closing",
        board_after_the_board_manager,
    ),
    (
        "a keyboard drag lifted in the Board Manager disposes cleanly when the dialog unmounts mid-drag",
        dialog_closes_in_a_drag,
    ),
    (
        "column wrappers are not Tab stops and only custom columns carry a grip",
        tab_stops_of_columns,
    ),
]);

const CARD_ID: &str = "task-card";
const CARD: &str = r#"[data-testid="swimlane"] [data-task-id="task-card"]"#;
const CARD_IN_TODO: &str = r#"[data-swimlane-name="To Do"] [data-task-id="task-card"]"#;
const PR_PILL: &str = r#"[data-task-id="task-pull-request"] [data-testid="task-card-pr-link"]"#;
/// The dragged card. A column and a row of the Board Manager have none.
const GHOST: &str = ".drag-overlay";
const COLUMN_GRIP: &str = r#"[data-swimlane-name="Planning"] [data-testid="column-drag-handle"]"#;
const RAIL_TAB: &str = r#"[data-testid="board-manager-tab"][data-tab-name="Executing"]"#;
/// What the row of Executing in the Board Manager is dragged by.
const RAIL_GRIP: &str = r#"div:has(> [data-testid="board-manager-tab"][data-tab-name="Executing"]) > [data-drag-handle]"#;
const CLOSE_BOARD_MANAGER: &str =
    r#"[data-testid="board-manager-dialog"] button[aria-label="Close"]"#;

/// A card in To Do and one with a pull request in Code Review. A live session adds a terminal in the bottom panel.
#[track_caller]
fn launch_with(live_session: bool) -> Page {
    let seed = fill(
        include_str!("seeds/board_keyboard_drag_intent.js"),
        &[("WITH_LIVE_SESSION", &live_session.to_string())],
    );
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[&seed]);
    page.locator(CARD).wait_visible(15_000);
    page
}

#[track_caller]
fn launch() -> Page {
    launch_with(false)
}

fn terminal(page: &Page) -> Locator {
    page.locator(r#"[data-testid="terminal-session-pane"] .xterm-helper-textarea"#)
        .first()
}

/// Waits until the element has the focus.
#[track_caller]
fn expect_active(element: &Locator) {
    poll(|| element.evaluate("(element) => element === document.activeElement")).to_be(true);
}

#[track_caller]
fn focused_task(page: &Page) -> Value {
    page.evaluate("() => document.activeElement?.getAttribute('data-task-id') ?? null")
}

#[track_caller]
fn expect_card_focused(page: &Page) {
    poll(|| focused_task(page)).to_be(CARD_ID);
}

#[track_caller]
fn focus_card_by_keyboard(page: &Page) {
    focus_by_keyboard(page, CARD);
    expect_card_focused(page);
}

#[track_caller]
fn expect_ghost(page: &Page) {
    expect(&page.locator(GHOST)).timeout(3_000).to_be_visible();
}

#[track_caller]
fn expect_ghost_gone(page: &Page) {
    expect(&page.locator(GHOST)).timeout(3_000).to_have_count(0);
}

/// Drags the card a little and back to where it was. The press gives it the focus, and after a drag there is no click that would open
/// the task.
#[track_caller]
fn focus_card_by_pointer_drag(page: &Page) {
    let (x, y) = page.locator(CARD).bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 12.0, y, 4);
    expect_ghost(page);
    page.mouse_move_in(x, y, 4);
    page.mouse_up();
    expect_ghost_gone(page);
    // Without the focus on the card, the keys after this would show nothing.
    expect_card_focused(page);
}

#[track_caller]
fn pick_up_with_space(page: &Page) {
    page.press("Space");
    expect_ghost(page);
    settle_keyboard_drag(page);
}

/// Lifts a column or a row by the grip that has the focus.
#[track_caller]
fn lift_with_space(page: &Page, grip: &Locator) {
    page.press("Space");
    expect(grip)
        .timeout(3_000)
        .to_have_attribute("aria-pressed", "true");
    settle_keyboard_drag(page);
}

#[track_caller]
fn expect_let_go(grip: &Locator) {
    expect(grip)
        .not()
        .timeout(3_000)
        .to_have_attribute("aria-pressed", "true");
}

#[track_caller]
fn expect_no_pickup(page: &Page) {
    // A lifted card is drawn as the key is handled, so it would be there after two frames.
    settle_frames(page, 2);
    expect(&page.locator(GHOST)).to_have_count(0);
}

/// Gives a grip the focus by a click. Enter must not lift what it belongs to.
#[track_caller]
fn expect_no_lift_after_click(page: &Page, grip: &Locator) {
    grip.click();
    expect_active(grip);
    page.press("Enter");
    // The same as for a card.
    settle_frames(page, 2);
    expect(grip).not().to_have_attribute("aria-pressed", "true");
}

/// Opens the Board Manager on a column, and gives back Executing's tab in it.
#[track_caller]
fn open_board_manager(page: &Page, column: &str) -> Locator {
    page.locator(&format!(
        r#"[data-swimlane-name="{column}"] [data-testid="swimlane-header"]"#
    ))
    .click();
    let tab = page.locator(RAIL_TAB);
    tab.wait_visible(10_000);
    tab
}

fn no_pickup_after_a_pointer_drag() {
    let page = launch();
    focus_card_by_pointer_drag(&page);
    page.press("Space");
    expect_no_pickup(&page);
    page.press("Enter");
    expect_no_pickup(&page);
    assert_eq!(focused_task(&page), CARD_ID);
    expect(&page.locator(CARD_IN_TODO)).to_be_visible();
}

fn pickup_after_tab() {
    let page = launch();
    focus_card_by_keyboard(&page);
    pick_up_with_space(&page);
    page.press("Escape");
    expect_ghost_gone(&page);

    // The focus stays on the card, so it can be lifted again, and Space also puts it down.
    expect_card_focused(&page);
    pick_up_with_space(&page);
    page.press("Space");
    expect_ghost_gone(&page);
}

fn press_cancels() {
    let page = launch();
    focus_card_by_keyboard(&page);
    pick_up_with_space(&page);

    // Near the bottom of another column there is nothing that a click opens.
    let lane = page
        .locator(r#"[data-swimlane-name="Planning"]"#)
        .bounding_box();
    page.mouse_click(lane.middle().0, lane.bottom() - 40.0);
    expect_ghost_gone(&page);
    // It is a cancel and no drop.
    expect(&page.locator(CARD_IN_TODO)).to_be_visible();
    expect(&page.locator(r#"[data-swimlane-name="Planning"] [data-task-id="task-card"]"#))
        .to_have_count(0);
}

fn terminal_focus_cancels() {
    let page = launch_with(true);
    let terminal = terminal(&page);
    terminal.wait_attached(10_000);
    focus_card_by_keyboard(&page);
    pick_up_with_space(&page);

    // By a script, as a terminal takes the focus when it arrives. No pointer has a part in it.
    terminal.evaluate("(element) => element.focus()");
    expect_ghost_gone(&page);

    // The terminal keeps its keys to itself, so a drag that still went on could not be ended by them.
    page.press("Escape");
    page.press("Enter");
    expect_no_pickup(&page);
    expect(&page.locator(CARD_IN_TODO)).to_be_visible();
}

fn pill_keeps_its_key() {
    let page = launch();
    page.locator(PR_PILL).wait_visible(10_000);
    focus_by_keyboard(&page, PR_PILL);
    page.press("Space");
    let opened = || -> Vec<String> { page.read("() => window.__openedExternalUrls ?? []", ()) };
    poll(opened).until(|urls| {
        urls.iter()
            .any(|url| url == "https://github.com/example/kangentic/pull/12")
    });
    expect_no_pickup(&page);
}

/// The card under the pointer is tilted a little. Measured with the tilt it reaches further to the left, and then a card of the same
/// column counts as one to the right of it.
fn arrow_to_the_next_column() {
    let page = launch();
    focus_card_by_keyboard(&page);
    pick_up_with_space(&page);
    page.press("ArrowRight");
    expect(&page.locator(r#"[data-swimlane-name="Planning"].drop-highlight"#))
        .timeout(3_000)
        .to_have_count(1);
    expect(&page.locator(r#"[data-swimlane-name="To Do"].drop-highlight"#)).to_have_count(0);
    // The place where it would land is shown as in a drag with the pointer.
    expect(&page.locator(r#"[data-swimlane-name="Planning"] [data-drop-slot][data-visible]"#))
        .timeout(3_000)
        .to_have_count(1);
    page.press("Escape");
    expect_ghost_gone(&page);
}

fn column_grip() {
    let page = launch();
    let grip = page.locator(COLUMN_GRIP);
    grip.wait_visible(10_000);
    expect_no_lift_after_click(&page, &grip);

    // The focus by Tab opens the tip of the grip, and the Space that lifts the column closes it. A tip that stayed would take the
    // Escape, and the column would stay lifted.
    focus_by_keyboard(&page, COLUMN_GRIP);
    // Focus may scroll the board, and a scroll closes a tip that has just come.
    settle_frames(&page, 2);
    let tip = page.locator("[data-tooltip]");
    expect(&tip).to_have_text("Drag to reorder");
    lift_with_space(&page, &grip);
    expect(&tip).to_have_count(0);
    page.press("Escape");
    expect_let_go(&grip);
    let first_columns = page.get_by_test_id("swimlane").evaluate_all(
        "(lanes) => lanes.slice(0, 3).map((lane) => lane.getAttribute('data-swimlane-name'))",
    );
    assert_eq!(first_columns, json!(["To Do", "Planning", "Executing"]));
}

fn board_manager_row() {
    let page = launch();
    let tab = open_board_manager(&page, "Planning");
    let grip = page.locator(RAIL_GRIP);
    expect_no_lift_after_click(&page, &grip);

    // The first Escape only ends the drag, and must not reach the dialog.
    focus_by_keyboard(&page, RAIL_GRIP);
    lift_with_space(&page, &grip);
    page.press("Escape");
    expect_let_go(&grip);
    expect(&tab).to_be_visible();

    // With nothing lifted, the next one is the dialog's.
    page.press("Escape");
    expect(&tab).timeout(3_000).to_be_hidden();
}

/// These rows have no grip. The row itself takes the focus.
fn automation_row() {
    let page = launch();
    page.evaluate(
        "async () => {
          const lanes = await window.electronAPI.swimlanes.list();
          const executing = lanes.find((lane) => lane.name === 'Executing');
          const row = (name) => ({
            name, type: 'run_script', trigger: 'enter', enabled: true, config: { script: `echo ${name}` },
            condition: null, final_line: null, max_runs: null,
          });
          await window.electronAPI.automations
            .replaceForColumn(executing.id, [row('First'), row('Second')], executing.id);
        }",
    );
    let tab = open_board_manager(&page, "Executing");
    let selector = r#"[data-testid="column-automation-row"][data-name="First"]"#;
    let row = page.locator(selector);
    expect(&row).to_have_attribute("aria-roledescription", "sortable");

    focus_by_keyboard(&page, selector);
    lift_with_space(&page, &row);
    page.press("Escape");
    expect_let_go(&row);
    expect(&tab).to_be_visible();

    page.press("Escape");
    expect(&tab).timeout(3_000).to_be_hidden();
}

/// Keeps in `window.__isKeyTaken` whether the app took this key from the browser. It stays `null` while the key does not come through.
#[track_caller]
fn watch_key(page: &Page, code: &str) {
    page.evaluate_with(
        "(code) => {
          window.__isKeyTaken = null;
          document.addEventListener('keydown', (event) => {
            if (event.code === code) window.__isKeyTaken = event.defaultPrevented;
          });
        }",
        code,
    );
}

#[track_caller]
fn expect_key_taken(page: &Page, is_taken: bool) {
    poll(|| page.evaluate("() => window.__isKeyTaken")).to_be(is_taken);
}

fn space_is_swallowed() {
    let page = launch();
    focus_card_by_pointer_drag(&page);
    watch_key(&page, "Space");
    page.press("Space");
    expect_key_taken(&page, true);
    expect_no_pickup(&page);
}

fn terminal_click_cancels() {
    let page = launch_with(true);
    let terminal = terminal(&page);
    terminal.wait_attached(10_000);
    // Until the agent has said something, a cover lies over the terminal and would take the click.
    page.evaluate("() => { window.__mockFireFirstOutput?.('sess-live'); }");
    let pane = page.get_by_test_id("terminal-session-pane").first();
    pane.get_by_test_id("launch-overlay").wait_hidden(5_000);
    // The terminal takes the focus a moment later. Before that, it could take it from the card.
    expect_active(&terminal);

    focus_card_by_keyboard(&page);
    pick_up_with_space(&page);

    // The cancel must leave the press to the browser. Else the terminal under the pointer does not get the focus.
    let (x, y) = pane.locator(".xterm-screen").bounding_box().middle();
    page.mouse_click(x, y);
    expect_ghost_gone(&page);
    expect_active(&terminal);
}

/// The Board Manager has drags of its own. What remembers how the focus came is shared, and must stay for the board.
fn board_after_the_board_manager() {
    let page = launch();
    let tab = open_board_manager(&page, "Planning");
    page.locator(CLOSE_BOARD_MANAGER).click();
    tab.wait_hidden(5_000);

    focus_card_by_keyboard(&page);
    pick_up_with_space(&page);
    page.press("Escape");
    expect_ghost_gone(&page);
}

/// A drag whose dialog is gone must not take the next Escape on the board.
fn dialog_closes_in_a_drag() {
    let page = launch();
    let tab = open_board_manager(&page, "Planning");
    focus_by_keyboard(&page, RAIL_GRIP);
    lift_with_space(&page, &page.locator(RAIL_GRIP));

    // By a script, because the press of a real click would already cancel the drag.
    page.locator(CLOSE_BOARD_MANAGER)
        .evaluate("(element) => element.click()");
    tab.wait_hidden(5_000);

    // The drag could take a key only while nothing has the focus, and the dialog gives the focus back as it closes.
    page.evaluate("() => { document.activeElement?.blur(); }");
    poll(|| page.evaluate("() => document.activeElement === document.body")).to_be(true);
    watch_key(&page, "Escape");
    page.press("Escape");
    expect_key_taken(&page, false);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

fn tab_stops_of_columns() {
    let page = launch();
    let lanes = page.get_by_test_id("swimlane");
    let count = lanes.count();
    assert!(count > 0, "the board has no columns");

    let attributes = lanes.evaluate_all(
        "(lanes) => lanes.map((lane) => [lane, lane.parentElement]
          .flatMap((element) => ['tabindex', 'role'].map((name) => element?.getAttribute(name) ?? null)))",
    );
    let attributes: Vec<[Option<String>; 4]> =
        serde_json::from_value(attributes).expect("four attributes for each column");
    for [lane_stop, lane_role, parent_stop, parent_role] in attributes {
        assert_eq!(lane_stop, None, "Tab stops at a column");
        assert_eq!(lane_role, None, "a column has a role");
        assert_eq!(parent_stop, None, "Tab stops at the box of a column");
        assert_eq!(parent_role, None, "the box of a column has a role");
    }

    // To Do and Done are the app's own and cannot be moved.
    let grip_of = |column: &str| {
        page.locator(&format!(r#"[data-swimlane-name="{column}"]"#))
            .get_by_test_id("column-drag-handle")
    };
    expect(&grip_of("To Do")).to_have_count(0);
    expect(&grip_of("Done")).to_have_count(0);
    let grips = page.get_by_test_id("column-drag-handle").count();
    assert_eq!(grips, count - 2);
}
