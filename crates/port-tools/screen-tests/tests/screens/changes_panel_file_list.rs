//! The list of files in the Changes panel, as a tree or flat and in each order. Without these a user cannot find a file among many
//! changed ones, or Escape over the menu of orders closes the whole task window.
use crate::app::{fill, launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel: extension sort > sorting by extension is case-insensitive, groups extensionless/dotfiles first, and uses only the last dot segment",
        sorts_by_extension,
    ),
    (
        "Changes panel: file-list controls > tree/flat toggle and sort reorder the files",
        tree_and_orders,
    ),
    (
        "Changes panel: file-list controls > Escape over the open sort menu closes only the menu, not the task window",
        escape_over_the_menu,
    ),
]);

/// One file of each status, with sizes that give a third order.
const EACH_STATUS: &str = "[
  { path: 'src/added.ts', status: 'A', insertions: 1, deletions: 0, original: '', modified: 'a', language: 'typescript' },
  { path: 'src/deleted.ts', status: 'D', insertions: 0, deletions: 5, original: 'd', modified: '', language: 'typescript' },
  { path: 'src/modified.ts', status: 'M', insertions: 10, deletions: 0, original: 'm', modified: 'mm', language: 'typescript' },
]";

/// Their order by extension is neither that of their names nor that of another case here. `zzz.test` is there for `widget.test.js`:
/// if the extension began at the first dot, it would be `test.js`, which comes after `test`.
const MANY_EXTENSIONS: &str = "[
  ['Makefile', 'plaintext'], ['.gitignore', 'plaintext'], ['widget.test.js', 'javascript'],
  ['zzz.test', 'plaintext'], ['apple.ts', 'typescript'], ['Banana.TS', 'typescript'],
].map(([path, language]) => ({
  path, status: 'M', insertions: 1, deletions: 0, original: 'a', modified: 'b', language,
}))";

/// The task window with these files in its Changes panel.
#[track_caller]
fn open_changes(files: &str) -> Page {
    let seed = fill(
        include_str!("seeds/changes_panel_file_list.js"),
        &[("FILES", files)],
    );
    let page = launch_seeded(&seed);
    let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    lane.wait_visible(10_000);
    lane.locator("text=FileList Task").first().click();
    dialog(&page).wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
    file_tree(&page).wait_visible(8_000);
    page
}

#[track_caller]
fn close_changes_and_window(page: &Page) {
    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog(page)).timeout(8_000).not().to_be_visible();
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn file_tree(page: &Page) -> Locator {
    page.get_by_test_id("changes-file-tree")
}

fn sort_button(page: &Page) -> Locator {
    file_tree(page).get_by_test_id("changes-sort")
}

fn sort_menu(page: &Page) -> Locator {
    page.get_by_test_id("changes-sort-menu")
}

/// One of `name`, `status`, `size` and `ext`.
fn sort_option(page: &Page, order: &str) -> Locator {
    sort_menu(page).get_by_test_id(&format!("changes-sort-option-{order}"))
}

/// The paths of the files, from top to bottom.
#[track_caller]
fn row_order(page: &Page) -> Vec<String> {
    page.read(
        r#"() => [...document.querySelectorAll('[data-testid="changes-file-row"]')]
          .map((row) => row.getAttribute('data-path'))"#,
        (),
    )
}

#[track_caller]
fn expect_order(page: &Page, paths: [&str; 3]) {
    poll(|| row_order(page)).to_be(paths);
}

/// Waits until what was just asked for is drawn, and no animation that has an end still runs.
#[track_caller]
fn let_it_settle(page: &Page) {
    settle_frames(page, 2);
    let running = || {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect?.getComputedTiming().iterations !== Infinity).length",
        )
    };
    poll(running).to_be(0);
    settle_frames(page, 2);
}

fn sorts_by_extension() {
    // None of these files is in a folder, so the tree has them all as rows of its first level.
    let page = open_changes(MANY_EXTENSIONS);
    sort_button(&page).click();
    expect(&sort_menu(&page)).to_be_visible();
    sort_option(&page, "ext").click();
    expect(&sort_menu(&page)).not().to_be_visible();

    poll(|| row_order(&page).len()).to_be(6);
    let order = row_order(&page);
    let sorted = |places: std::ops::Range<usize>| {
        let mut paths = order[places].to_vec();
        paths.sort();
        paths
    };
    // A name without a dot, and one whose only dot is its first letter, have no extension.
    assert_eq!(
        sorted(0..2),
        [".gitignore", "Makefile"],
        "files without an extension come first"
    );
    assert_eq!(order[2], "widget.test.js", "only what follows the last dot");
    assert_eq!(order[3], "zzz.test");
    assert_eq!(
        sorted(4..6),
        ["Banana.TS", "apple.ts"],
        "the case of an extension does not count"
    );

    sort_button(&page).click();
    expect(&sort_menu(&page)).to_be_visible();
    expect(&sort_option(&page, "ext")).to_have_attribute("aria-checked", "true");
}

fn tree_and_orders() {
    let page = open_changes(EACH_STATUS);
    let tree = file_tree(&page);
    let added = tree.locator(r#"[data-testid="changes-file-row"][data-path="src/added.ts"]"#);

    // A tree at first, where a row has only the name. The flat list has the path.
    expect(&added).to_contain_text("added.ts");
    expect(&added).not().to_contain_text("src/added.ts");
    tree.get_by_test_id("changes-tree-flat").click();
    expect(&added).to_contain_text("src/added.ts");

    expect_order(&page, ["src/added.ts", "src/deleted.ts", "src/modified.ts"]);
    sort_button(&page).click();
    expect(&sort_menu(&page)).to_be_visible();
    expect(&sort_option(&page, "name")).to_have_attribute("aria-checked", "true");

    // Working has a header of its own over the changes, so it gets none for each status.
    sort_option(&page, "status").click();
    expect(&sort_menu(&page)).not().to_be_visible();
    expect_order(&page, ["src/added.ts", "src/modified.ts", "src/deleted.ts"]);
    let groups = tree.get_by_test_id("changes-group-row");
    expect(&groups).to_have_count(0);

    // Branch is one list, with a header where the status changes.
    tree.get_by_test_id("changes-scope-branch").click();
    expect_order(&page, ["src/added.ts", "src/modified.ts", "src/deleted.ts"]);
    expect(&groups).to_have_count(3);
    expect(&groups.nth(0)).to_have_attribute("data-status", "A");
    expect(&groups.nth(0)).to_contain_text("Added");
    expect(&groups.nth(1)).to_have_attribute("data-status", "M");
    expect(&groups.nth(1)).to_contain_text("Modified");
    expect(&groups.nth(2)).to_have_attribute("data-status", "D");
    expect(&groups.nth(2)).to_contain_text("Deleted");
    expect(&groups.nth(0).get_by_test_id("changes-group-count")).to_have_text("1");

    // The file with the most changed lines first.
    sort_button(&page).click();
    sort_option(&page, "size").click();
    expect_order(&page, ["src/modified.ts", "src/deleted.ts", "src/added.ts"]);
    expect(&groups).to_have_count(0);

    close_changes_and_window(&page);
}

/// An Escape that reached the task window would close it, and the menu with it. So it is not enough that the menu is gone.
fn escape_over_the_menu() {
    let page = open_changes(EACH_STATUS);
    sort_button(&page).click();
    expect(&sort_menu(&page)).to_be_visible();

    page.press("Escape");
    expect(&sort_menu(&page)).not().to_be_visible();
    // A window that closes counts as visible until its animation is over.
    let_it_settle(&page);
    expect(&dialog(&page)).to_be_visible();

    close_changes_and_window(&page);
}
