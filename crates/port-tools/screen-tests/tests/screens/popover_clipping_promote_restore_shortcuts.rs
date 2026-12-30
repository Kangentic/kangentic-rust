//! Three menus that open out of a box that would cut them off: Move to Board, Restore to Board, and the presets of the prompts.
//!
//! So each is drawn outside of its box, and a click in it looks like a click elsewhere on the page. The menu has to know its own clicks. A
//! place on the screen says nothing here, because a menu that is cut off has one too.
use serde_json::{Value, json};

use crate::app::{launch_seeded, open_settings, settle_frames, wait_for_board};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "PromotePopover (backlog selection toolbar) > portal escapes the backlog view container",
        promote_is_outside,
    ),
    (
        "PromotePopover (backlog selection toolbar) > a click on the popover header does not count as outside and does not dismiss the menu",
        promote_stays,
    ),
    (
        "PromotePopover (backlog selection toolbar) > an OverlayPopover on its way out takes no pointer (the board Filter popover)",
        closing_takes_no_click,
    ),
    (
        "PromotePopover (backlog selection toolbar) > selecting a lane promotes the backlog item to the board",
        promote_moves,
    ),
    (
        "RestorePopover (completed tasks dialog row action) > portal escapes the completed-tasks dialog and its overflow-hidden row cell",
        restore_is_outside,
    ),
    (
        "RestorePopover (completed tasks dialog row action) > a click on the popover header does not count as outside and does not dismiss the menu",
        restore_stays,
    ),
    (
        "RestorePopover (completed tasks dialog row action) > selecting a lane restores the archived task to the board",
        restore_moves,
    ),
    (
        "Prompts Presets menu > portal escapes the settings panel scroller",
        presets_are_outside,
    ),
    (
        "Prompts Presets menu > a click on a starter already listed does not count as outside and does not dismiss the menu",
        presets_stay,
    ),
    (
        "Prompts Presets menu > selecting a removed starter puts it back on the list",
        presets_add,
    ),
]);

/// One task in the backlog and one that is done. What the page asks for them is kept in `__promoted` and `__restored`.
const SEED: &str = include_str!("seeds/popover_clipping_promote_restore_shortcuts.js");
const FILTER_MENU: &str = r#"[data-testid="board-filter-btn-popover"]"#;

/// Waits until what was just asked of the page is drawn, and nothing that ends is moving any more. A menu that closes is there until then.
#[track_caller]
fn settle(page: &Page) {
    settle_frames(page, 2);
    poll(|| {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect?.getComputedTiming().iterations !== Infinity).length",
        )
    })
    .to_be(0);
    settle_frames(page, 2);
}

/// Whether both are there, and the menu is no part of the box.
#[track_caller]
fn is_outside(page: &Page, menu: &str, container: &str) -> Value {
    page.evaluate_with(
        "([menu, container]) => {
          const find = (id) => document.querySelector(`[data-testid=\"${id}\"]`);
          return !!find(container) && !!find(menu) && !find(container).contains(find(menu));
        }",
        json!([menu, container]),
    )
}

/// What the page asked the core for, in one of the lists of the seed.
#[track_caller]
fn asked(page: &Page, list: &str) -> Vec<Value> {
    page.read("(list) => window[list]", list)
}

/// Marks the task in the backlog and opens Move to Board.
#[track_caller]
fn open_promote(page: &Page) -> Locator {
    // The backlog shows nothing until it was read once.
    page.evaluate(
        "async () => { await window.__zustandStores?.backlog.getState().loadBacklog(); }",
    );
    page.locator(r#"[data-testid="view-toggle-backlog"]"#)
        .click();
    page.locator(r#"[data-testid="backlog-task-row"]"#)
        .wait_visible(10_000);
    page.locator(r#"[data-testid="backlog-task-checkbox"]"#)
        .first()
        .check();
    page.locator(r#"[data-testid="bulk-move-to-board-btn"]"#)
        .click();
    let menu = page.locator(r#"[data-testid="promote-popover"]"#);
    menu.wait_visible(3_000);
    menu
}

/// Opens the list of all done tasks, and Restore to Board in the row of the only one.
#[track_caller]
fn open_restore(page: &Page) -> Locator {
    let view_all = page.locator(r#"[data-testid="view-all-completed"]"#);
    view_all.wait_visible(10_000);
    view_all.click();
    page.locator(r#"[data-testid="completed-tasks-dialog"]"#)
        .wait_visible(5_000);
    page.locator(r#"[data-testid="completed-task-row"]"#)
        .first()
        .wait_visible(5_000);
    page.locator(r#"[data-testid="restore-task-btn"]"#).click();
    let menu = page.locator(r#"[data-testid="restore-popover"]"#);
    menu.wait_visible(3_000);
    menu
}

#[track_caller]
fn open_presets(page: &Page) -> Locator {
    wait_for_board(page);
    open_settings(page);
    page.locator(r#"[data-testid="settings-tab-boardPrompts"]"#)
        .click();
    page.locator(r#"[data-testid="board-prompt-new"]"#)
        .wait_visible(3_000);
    page.locator(r#"[data-testid="board-prompt-presets"]"#)
        .click();
    let menu = page.locator(r#"[data-testid="board-prompt-presets-menu"]"#);
    menu.wait_visible(3_000);
    menu
}

fn promote_is_outside() {
    let page = launch_seeded(SEED);
    open_promote(&page);
    assert_eq!(is_outside(&page, "promote-popover", "backlog-view"), true);
}

fn promote_stays() {
    let page = launch_seeded(SEED);
    let menu = open_promote(&page);
    // Words that do nothing when they are clicked. So only a menu that takes the click for one elsewhere would close.
    menu.get_by_text_exactly("Move to").click();
    settle(&page);
    expect(&menu).to_be_visible();
    expect(&menu.get_by_role(&Role::named("button", "Planning"))).to_be_visible();
}

fn closing_takes_no_click() {
    let page = launch_seeded(SEED);
    page.locator(r#"[data-testid="board-filter-btn"]"#).click();
    let menu = page.locator(FILTER_MENU);
    menu.wait_visible(3_000);

    // With such a long animation the menu goes only after its 300 ms. It is closed and looked at in one step, so it is still there.
    page.add_style_tag(&format!(
        "html body {FILTER_MENU} {{ animation-duration: 5s !important; }}"
    ));
    let takes = page.evaluate_with(
        r#"async (selector) => {
          const menu = document.querySelector(selector);
          const button = document.querySelector('[data-testid="board-filter-btn"]');
          if (!menu || !(button instanceof HTMLElement)) return { resting: 'missing', closing: 'missing' };
          const resting = getComputedStyle(menu).pointerEvents;
          button.click();
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
          const closing = document.querySelector(selector);
          return { resting, closing: closing ? getComputedStyle(closing).pointerEvents : 'unmounted' };
        }"#,
        FILTER_MENU,
    );
    assert_ne!(takes["resting"], "none");
    assert_eq!(takes["closing"], "none");
    expect(&menu).to_have_count(0);
}

fn promote_moves() {
    let page = launch_seeded(SEED);
    let menu = open_promote(&page);
    menu.get_by_role(&Role::named("button", "Planning")).click();

    let wanted =
        json!({ "backlogTaskIds": ["backlog-popover"], "targetSwimlaneId": "lane-planning" });
    poll(|| asked(&page, "__promoted")).until(|asked| asked.contains(&wanted));
    expect(&menu).not().to_be_visible();
    expect(&page.locator(r#"[data-testid="backlog-task-row"]"#)).to_have_count(0);
}

/// The hardest box of all: a single cell of a table.
fn restore_is_outside() {
    let page = launch_seeded(SEED);
    open_restore(&page);
    assert_eq!(
        is_outside(&page, "restore-popover", "completed-tasks-dialog"),
        true
    );
}

fn restore_stays() {
    let page = launch_seeded(SEED);
    let menu = open_restore(&page);
    menu.get_by_text_exactly("Restore to").click();
    settle(&page);
    expect(&menu).to_be_visible();
    expect(&menu.get_by_role(&Role::named("button", "To Do"))).to_be_visible();
}

fn restore_moves() {
    let page = launch_seeded(SEED);
    let menu = open_restore(&page);
    menu.get_by_role(&Role::named("button", "To Do")).click();

    let wanted = json!({ "id": "task-popover", "targetSwimlaneId": "lane-to-do" });
    poll(|| asked(&page, "__restored")).until(|asked| asked.contains(&wanted));
    expect(&menu).not().to_be_visible();
}

fn presets_are_outside() {
    let page = launch_seeded(SEED);
    open_presets(&page);
    assert_eq!(
        is_outside(&page, "board-prompt-presets-menu", "settings-panel"),
        true
    );
}

fn presets_stay() {
    let page = launch_seeded(SEED);
    let menu = open_presets(&page);
    // One that is in the list already does nothing. It is marked as disabled, and a usual click would wait for it.
    menu.get_by_test_id("board-prompt-preset-review-board")
        .click_with(Click {
            force: true,
            ..Click::default()
        });
    settle(&page);
    expect(&menu).to_be_visible();
    expect(&menu.get_by_text_exactly("Right-size models")).to_be_visible();
}

fn presets_add() {
    let page = launch_seeded(SEED);
    wait_for_board(&page);
    page.evaluate(
        "async () => {
          await window.electronAPI.boardConfig.applyPromptChange('/mock/popover-clip', {
            kind: 'delete', id: 'starter:right-size-models',
          });
        }",
    );
    let menu = open_presets(&page);
    menu.locator(r#"[data-testid="board-prompt-preset-right-size-models"]"#)
        .click();

    poll(|| {
        page.evaluate(
            "() => (window.__mockPromptChanges ?? []).some((entry) => entry.change.kind === 'add-starter'
              && entry.change.starterId === 'right-size-models')",
        )
    })
    .to_be(true);
    expect(&menu).not().to_be_visible();
    expect(&page.locator(r#"[data-testid="board-prompt-row-starter:right-size-models"]"#))
        .to_be_visible();
}
