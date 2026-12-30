//! The Changes panel of a task window. Without these a key can move the diff of a window the user is not in, the find box of a file
//! can stop working, or one odd file can take the window down.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded, mark_first_output, settle_frames};
use crate::board::open_also;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the Changes key opens and closes the panel, and two quick presses leave it as it was",
        changes_key,
    ),
    (
        "the file keys step the Changes panel of the front window only",
        front_window_only,
    ),
    (
        "with no changed files the file and change keys do nothing and the window stays usable",
        no_changed_files,
    ),
    (
        "a binary file says it cannot be shown in place of its bytes",
        binary_file,
    ),
    (
        "a file of 12,000 lines opens and the window still takes typing and keys",
        huge_file,
    ),
    (
        "the find key in a diff finds in that file, also an unfinished pattern and a word outside ASCII",
        find_in_a_file,
    ),
    (
        "the line that opens a block stays at the top while its body scrolls past",
        sticky_line,
    ),
    (
        "a file that cannot be read leaves the window working and the next file still opens",
        unreadable_file,
    ),
]);

const FIRST: &str = "First diff task";
const SECOND: &str = "Second diff task";

fn file(path: &str, original: &str, modified: &str) -> Value {
    json!({
        "path": path, "status": "M", "insertions": 1, "deletions": 1, "binary": false,
        "original": original, "modified": modified, "language": "typescript",
    })
}

fn two_files() -> [Value; 2] {
    [
        file("src/a.ts", "old line a\n", "new line a\n"),
        file("src/b.ts", "old line b\n", "new line b\n"),
    ]
}

/// A long function, so that its first line has somewhere to stick while the file scrolls.
fn long_function(changed: &str) -> String {
    let body = (0..200).map(|index| {
        if index == 150 {
            format!("  const changed = '{changed}';\n")
        } else {
            format!("  const value{index} = {index};\n")
        }
    });
    let body: String = body.collect();
    format!("export function enclosingBlock() {{\n{body}}}\n")
}

/// Two tasks with an agent, and these files changed in both.
#[track_caller]
fn open(files: &[Value]) -> Page {
    let diff = json!({
        "files": files, "totalInsertions": files.len(), "totalDeletions": files.len(),
    });
    let seed = fill(
        include_str!("seeds/changes_gaps.js"),
        &[("DIFF", &diff.to_string())],
    );
    let page = launch_seeded(&seed);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(15_000);
    page
}

fn window_of(page: &Page, title: &str) -> Locator {
    page.get_by_test_id("task-detail-dialog").having_text(title)
}

#[track_caller]
fn open_window(page: &Page) -> Locator {
    page.locator(r#"[data-task-id="task-changes-gaps-1"]"#)
        .click();
    let dialog = window_of(page, FIRST);
    expect(&dialog.get_by_test_id("changes-toggle")).to_be_visible();
    mark_first_output(page, "sess-changes-gaps-1");
    dialog
}

#[track_caller]
fn open_changes(page: &Page) -> Locator {
    let dialog = open_window(page);
    dialog.get_by_test_id("changes-toggle").click();
    expect(&dialog.get_by_test_id("changes-file-tree")).to_be_visible();
    dialog
}

fn row(dialog: &Locator, path: &str) -> Locator {
    dialog.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"]"#
    ))
}

fn diff_area(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("diff-editor-area")
}

fn changes_key() {
    let page = open(&two_files());
    let dialog = open_window(&page);
    let tree = dialog.get_by_test_id("changes-file-tree");
    page.press("ControlOrMeta+Shift+G");
    expect(&tree).to_be_visible();
    row(&dialog, "src/a.ts").click();
    let area = diff_area(&dialog);
    expect(&area).to_contain_text("new line a");
    let width = || {
        area.try_bounding_box()
            .map_or(0.0, |area| area.width.round())
    };
    let open_width = width();
    page.press("ControlOrMeta+Shift+G");
    expect(&tree).to_have_count(0);
    page.press("ControlOrMeta+Shift+G");
    expect(&tree).to_be_visible();
    poll(width).to_be(open_width);

    // The description of the button says Hide while the panel is open. Each change of that is counted, so that a press that is
    // ignored is seen.
    let toggle = dialog.get_by_test_id("changes-toggle");
    expect(&toggle).to_have_accessible_description(pattern("^Hide changes", ""));
    toggle.evaluate(
        "(button) => {
          const isOpen = (description) => description?.startsWith('Hide') ?? false;
          const states = [isOpen(button.getAttribute('aria-description'))];
          window.__changesStates = states;
          new MutationObserver((records) => {
            for (const record of records) states.push(isOpen(record.oldValue));
            states.push(isOpen(button.getAttribute('aria-description')));
          }).observe(button, { attributes: true, attributeFilter: ['aria-description'], attributeOldValue: true });
        }",
    );
    let toggles = || {
        page.evaluate(
            "() => window.__changesStates
              .filter((state, index, states) => index > 0 && state !== states[index - 1]).length",
        )
    };
    page.press("ControlOrMeta+Shift+G");
    page.press("ControlOrMeta+Shift+G");
    poll(toggles).to_be(2);
    settle_frames(&page, 2);
    assert_eq!(toggles(), 2, "a press came later than the two");
    expect(&tree).to_be_visible();
    poll(width).to_be(open_width);
}

fn front_window_only() {
    let page = open(&two_files());
    let first = open_changes(&page);
    row(&first, "src/a.ts").click();
    open_also(&page, "task-changes-gaps-2");
    let second = window_of(&page, SECOND);
    second.get_by_test_id("changes-toggle").click();
    row(&second, "src/a.ts").click();
    expect(&row(&second, "src/a.ts")).to_have_attribute("data-selected", "true");
    page.press("Alt+Shift+ArrowDown");
    expect(&row(&second, "src/b.ts")).to_have_attribute("data-selected", "true");
    expect(&row(&first, "src/a.ts")).to_have_attribute("data-selected", "true");
    expect(&row(&first, "src/b.ts"))
        .not()
        .to_have_attribute("data-selected", "true");
}

fn no_changed_files() {
    let page = open(&[]);
    let dialog = open_window(&page);
    dialog.get_by_test_id("changes-toggle").click();
    expect(&dialog.get_by_test_id("diff-no-changes")).to_be_visible();
    expect(&dialog.get_by_test_id("changes-file-row")).to_have_count(0);
    for keys in [
        "Alt+Shift+ArrowDown",
        "Alt+Shift+ArrowUp",
        "Alt+ArrowDown",
        "Alt+ArrowUp",
    ] {
        page.press(keys);
    }
    page.press("ControlOrMeta+Shift+G");
    expect(&dialog.get_by_test_id("changes-toggle")).to_be_visible();
    expect(&dialog.locator(".xterm-screen").first()).to_be_visible();
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

fn binary_file() {
    let mut binary = file("data/model.bin", "SEEDEDBYTESBEFORE", "SEEDEDBYTESAFTER");
    binary["binary"] = json!(true);
    let page = open(&[binary]);
    let dialog = open_changes(&page);
    row(&dialog, "data/model.bin").click();
    expect(&dialog.get_by_text("Binary file - cannot display diff")).to_be_visible();
    expect(&dialog.get_by_text("SEEDEDBYTES")).to_have_count(0);
}

fn huge_file() {
    let lines: Vec<String> = (0..12_000)
        .map(|index| format!("const row{index} = {index};"))
        .collect();
    let mut changed = lines.clone();
    for line in changed.iter_mut().step_by(100) {
        line.push_str(" // changed");
    }
    let huge = file("src/huge.ts", &lines.join("\n"), &changed.join("\n"));
    let [first, second] = two_files();
    let page = open(&[huge, first, second]);
    let dialog = open_changes(&page);
    row(&dialog, "src/huge.ts").click();
    let area = diff_area(&dialog);
    expect(&area).to_contain_text("const row0 = 0; // changed");
    area.locator(".view-lines").last().click();
    page.press("ControlOrMeta+F");
    let find = dialog.locator(".find-widget textarea").first();
    find.press_sequentially("row11999");
    expect(&find).to_have_value("row11999");
    expect(&area).to_contain_text("const row11999 = 11999;");
    row(&dialog, "src/a.ts").click();
    expect(&area).to_contain_text("new line a");
}

fn find_in_a_file() {
    let page = open(&[file(
        "src/words.ts",
        "const before = 1;\n",
        "const before = 1;\nconst greeting = 'grüße (';\n",
    )]);
    let dialog = open_changes(&page);
    row(&dialog, "src/words.ts").click();
    let area = diff_area(&dialog);
    expect(&area).to_contain_text("greeting");
    area.locator(".view-lines").last().click();
    page.press("ControlOrMeta+F");
    let widget = area.locator(".find-widget").last();
    let find = widget.locator("textarea").first();
    let matches = widget.locator(".matchesCount");
    expect(&find).to_be_focused();
    expect(&page.get_by_test_id("search-palette-input")).to_have_count(0);
    find.fill("grüße");
    expect(&matches).to_have_text("1 of 1");
    // From here the words are a pattern.
    find.press("Alt+R");
    find.fill("grüße (");
    expect(&matches).to_have_text("No results");
    find.fill("grüße");
    expect(&matches).to_have_text("1 of 1");
}

fn sticky_line() {
    let page = open(&[file(
        "src/long.ts",
        &long_function("before"),
        &long_function("after"),
    )]);
    let dialog = open_changes(&page);
    row(&dialog, "src/long.ts").click();
    let area = diff_area(&dialog);
    expect(&area).to_contain_text("after");
    // The diff opens at its first change, inside the block, so go to the top before the scroll.
    let lines = area.locator(".view-lines").last();
    let stuck = area
        .locator(".sticky-line-content")
        .having_text("enclosingBlock")
        .last();
    expect(&lines).to_contain_text("const changed = 'after'");
    lines.click();
    page.press("Control+Home");
    expect(&lines).to_contain_text("enclosingBlock");
    settle_frames(&page, 2);
    expect(&stuck).to_be_hidden();
    page.mouse_wheel(0.0, 1_500.0);
    expect(&stuck).to_be_visible();
}

fn unreadable_file() {
    let page = open(&two_files());
    let dialog = open_window(&page);
    page.evaluate(
        "() => {
          const read = window.electronAPI.git.fileContent.bind(window.electronAPI.git);
          window.electronAPI.git.fileContent = async (...values) => {
            if (values[0].filePath === 'src/a.ts') throw new Error('Seeded read failure');
            return read(...values);
          };
        }",
    );
    dialog.get_by_test_id("changes-toggle").click();
    row(&dialog, "src/a.ts").click();
    expect(&row(&dialog, "src/a.ts")).to_have_attribute("data-selected", "true");
    row(&dialog, "src/b.ts").click();
    expect(&diff_area(&dialog)).to_contain_text("new line b");
    expect(&dialog.locator(".xterm-screen").first()).to_be_visible();
}
