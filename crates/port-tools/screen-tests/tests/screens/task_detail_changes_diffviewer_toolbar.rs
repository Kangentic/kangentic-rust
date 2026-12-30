//! The toolbar over a diff in the Changes panel: side by side or inline, the View options menu, the preview of a markdown file, and the
//! button above it that makes the panel wide.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{launch_seeded, settle_frames};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > expand control lives in the shared surface header (not the DiffViewer toolbar), independent of file selection",
        expand_is_in_the_header,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > diff-rendering toggles and next/prev-change buttons render and flip state",
        options_flip,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > Escape over the open View options menu closes only the menu, not the task window",
        escape_closes_the_menu_alone,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > the View options menu's \"Open settings\" action opens Settings on the Changes tab",
        menu_opens_the_settings,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > wrap toggle actually reflows long lines in BOTH diff panes",
        wrap_reaches_both_panes,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > inline-when-narrow renders the diff inline below Monaco's breakpoint, and turning it off forces side-by-side despite the width",
        inline_when_narrow,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > after a drag widens a narrow diff, Side by side brings back the side-by-side view",
        side_by_side_after_a_drag,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > after a drag widens a narrow diff, switching files renders the next one side by side",
        next_file_after_a_drag,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > a pointer held while Expand changes widens the diff does not leave it inline",
        pointer_held_while_it_widens,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > markdown files show a preview toggle that renders the new content and hides diff-only controls",
        markdown_has_a_preview,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > next/prev-change keybindings are inert while the markdown preview is active",
        change_keys_rest_in_a_preview,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > a deleted markdown file previews its old content, not the empty new content",
        deleted_file_shows_its_old_text,
    ),
    (
        "DiffViewer toolbar: rendering toggles, and the surface header expand/collapse control > markdown preview toggle resets to the diff when switching to a different file",
        preview_ends_with_its_file,
    ),
]);

const SEED: &str = include_str!("seeds/task_detail_changes_diffviewer_toolbar.js");
const COLUMN: &str = r#"[data-swimlane-name="Code Review"]"#;
const TASK: &str = "task-diffviewer-toolbar";
/// Up to this width in pixels the editor shows a diff inline, whatever was chosen.
const INLINE_UP_TO: f64 = 900.0;
/// How many rows more a pane has at least when its long line is wrapped. The editor draws only the rows that fit, so there is no fixed
/// number for it.
const WRAP_ROW_GAIN: u32 = 8;

/// A changed file as the core tells it.
fn changed(
    path: &str,
    (insertions, deletions): (u32, u32),
    original: &str,
    modified: &str,
) -> Value {
    let is_markdown = path.ends_with(".md");
    json!({
        "path": path, "status": "M", "insertions": insertions, "deletions": deletions, "binary": false,
        "original": original, "modified": modified,
        "language": if is_markdown { "markdown" } else { "typescript" },
    })
}

/// One changed line of code.
fn changed_code(path: &str, (insertions, deletions): (u32, u32)) -> Value {
    changed(
        path,
        (insertions, deletions),
        "const a = 1;\n",
        "const a = 2;\n",
    )
}

/// The board with a task that changed these files, and the window of the task.
#[track_caller]
fn open_task(files: &[Value]) -> Page {
    let page = launch_seeded(SEED);
    page.locator(COLUMN).wait_visible(10_000);
    page.evaluate_with("(files) => { window.__mockGitDiff = { files }; }", files);
    let card = page.locator(COLUMN).locator("text=DiffViewer Toolbar Task");
    card.first().click();
    dialog(&page).wait_visible(5_000);
    page
}

/// The same with the Changes panel, which chooses the first file by itself.
#[track_caller]
fn open_changes(files: &[Value]) -> Page {
    let page = open_task(files);
    page.get_by_test_id("changes-toggle").click();
    page
}

/// The same once the diff has its toolbar.
#[track_caller]
fn open_diff(files: &[Value]) -> Page {
    let page = open_changes(files);
    expect(&split_button(&page)).timeout(8_000).to_be_visible();
    page
}

/// Closes the panel and the window. The key is not Escape, which a terminal can take for itself.
#[track_caller]
fn close(page: &Page) {
    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn split_button(page: &Page) -> Locator {
    page.get_by_test_id("diff-view-split")
}

fn side_by_side(page: &Page) -> Locator {
    page.locator(".monaco-diff-editor.side-by-side")
}

fn options_menu(page: &Page) -> Locator {
    page.get_by_test_id("diff-view-options-menu")
}

#[track_caller]
fn open_options(page: &Page) {
    page.get_by_test_id("diff-view-options").click();
    expect(&options_menu(page)).timeout(5_000).to_be_visible();
}

#[track_caller]
fn close_options(page: &Page) {
    page.press("Escape");
    expect(&options_menu(page))
        .not()
        .timeout(5_000)
        .to_be_visible();
}

#[track_caller]
fn expect_checked(option: &Locator, is_checked: bool) {
    expect(option).to_have_attribute("aria-checked", is_checked.to_string());
}

fn expand_is_in_the_header() {
    let page = open_task(&[changed_code("src/renderer/components/Foo.tsx", (5, 2))]);
    let changes = page.get_by_test_id("changes-toggle");
    expect(&changes).to_be_visible();
    changes.click();

    // The header is there before a file is.
    let header = page.get_by_test_id("surface-header-changes");
    let expand = header.get_by_test_id("changes-expand");
    let collapse = header.get_by_test_id("changes-collapse");
    header.wait_visible(5_000);
    expect(&expand).to_be_visible();
    expect(&collapse).not().to_be_visible();

    let inline = page.get_by_test_id("diff-view-inline");
    expect(&split_button(&page)).timeout(8_000).to_be_visible();
    expect(&inline).to_be_visible();
    // So the toolbar of the diff has none of its own.
    expect(&page.get_by_test_id("changes-expand")).to_have_count(1);

    expand.click();
    expect(&collapse).to_be_visible();
    expect(&expand).not().to_be_visible();
    expect(&split_button(&page)).to_be_visible();
    expect(&inline).to_be_visible();

    collapse.click();
    expect(&expand).to_be_visible();
    close(&page);
}

fn options_flip() {
    let page = open_diff(&[changed_code("src/renderer/components/Bar.tsx", (5, 2))]);
    // Only a markdown file has a preview.
    expect(&page.get_by_test_id("diff-markdown-preview"))
        .not()
        .to_be_visible();
    expect(&page.get_by_test_id("diff-prev-change")).to_be_visible();
    expect(&page.get_by_test_id("diff-next-change")).to_be_visible();

    open_options(&page);
    let menu = options_menu(&page);
    let whitespace = menu.get_by_test_id("diff-ignore-whitespace");
    let collapse = menu.get_by_test_id("diff-collapse-unchanged");
    // The menu stays open from one click to the next.
    let flip_twice = |option: &Locator| {
        expect_checked(option, false);
        option.click();
        expect_checked(option, true);
        option.click();
        expect_checked(option, false);
    };
    flip_twice(&whitespace);
    flip_twice(&collapse);

    // Each chosen row has a check, and no other row has.
    let both = [&whitespace, &collapse];
    let expect_checks = |count: usize| {
        for option in both {
            expect(&option.locator("svg.lucide-check")).to_have_count(count);
        }
    };
    let click_both = || both.iter().for_each(|option| option.click());
    expect_checks(0);
    click_both();
    expect_checks(1);
    click_both();
    expect_checks(0);

    let wrap = menu.get_by_test_id("diff-wrap-lines");
    flip_twice(&wrap);

    // The settings write the same value, and the open menu follows.
    let wrap_from_settings = |is_on: bool| {
        page.evaluate_with(
            "(value) => window.__zustandStores.config.getState().updateConfig({ diffWrapLines: value })",
            is_on,
        );
    };
    wrap_from_settings(true);
    expect(&menu).to_be_visible();
    expect_checked(&wrap, true);
    wrap_from_settings(false);
    expect_checked(&wrap, false);

    expect_checked(&menu.get_by_test_id("diff-inline-when-narrow"), true);
    page.press("Escape");
    // A window that the key closed too can be clicked until its animation has ended.
    let_all_settle(&page);
    close(&page);
}

/// Waits until what was asked of the page is drawn and no animation with an end still runs.
#[track_caller]
fn let_all_settle(page: &Page) {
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

fn escape_closes_the_menu_alone() {
    let page = open_diff(&[changed_code(
        "src/renderer/components/EscapeGuard.tsx",
        (1, 1),
    )]);
    open_options(&page);
    close_options(&page);
    // A window that the key closed too can be seen until its animation has ended.
    let_all_settle(&page);
    expect(&dialog(&page)).to_be_visible();
    close(&page);
}

fn menu_opens_the_settings() {
    let page = open_diff(&[changed_code(
        "src/renderer/components/OpenSettings.tsx",
        (1, 1),
    )]);
    open_options(&page);
    options_menu(&page)
        .get_by_test_id("diff-open-settings")
        .click();

    let settings = page.get_by_test_id("settings-panel");
    expect(&settings).timeout(5_000).to_be_visible();
    // Only the Changes tab has this row.
    expect(&settings.get_by_test_id("setting-row-diffViewMode")).to_be_visible();

    // Not by Escape, which would be about the window below as well.
    page.evaluate("() => { window.__zustandStores.config.getState().setSettingsOpen(false); }");
    expect(&settings).not().timeout(5_000).to_be_visible();
    close(&page);
}

/// What the editor library says of the diff on screen.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffEditor {
    editor_count: u32,
    side_by_side: bool,
    laid_out: bool,
    original_width: f64,
    original_wraps: bool,
    modified_wraps: bool,
    original_rows: u32,
    modified_rows: u32,
}

#[track_caller]
fn read_diff_editor(page: &Page) -> DiffEditor {
    page.read(
        "() => {
          const { editor } = window.__monaco;
          const editors = editor.getDiffEditors();
          const [original, modified] = [editors[0]?.getOriginalEditor(), editors[0]?.getModifiedEditor()];
          const wraps = (pane) => pane?.getOption(editor.EditorOption.wrappingInfo).isViewportWrapping ?? false;
          const root = editors[0]?.getContainerDomNode().querySelector('.monaco-diff-editor');
          const rows = (pane) => root?.querySelectorAll(`.editor.${pane} .view-line`).length ?? 0;
          return {
            editorCount: editors.length,
            sideBySide: root?.classList.contains('side-by-side') ?? false,
            laidOut: document.querySelector('[data-testid=\"diff-editor-area\"]')?.dataset.diffState === 'laid-out',
            originalWidth: original?.getLayoutInfo().width ?? 0,
            originalWraps: wraps(original),
            modifiedWraps: wraps(modified),
            originalRows: rows('original'),
            modifiedRows: rows('modified'),
          };
        }",
        Value::Null,
    )
}

fn wrap_reaches_both_panes() {
    // Both sides have a long line, so each pane shows by itself whether it wraps. The left one once stayed as it was after a change
    // to inline and back.
    let long = format!("const veryLongIdentifier = '{}';", "wrap-me-".repeat(250));
    let page = open_diff(&[changed(
        "src/renderer/components/LongLines.tsx",
        (1, 1),
        &format!("{long}\nconst shared = 1;\n"),
        &format!("{long}\nconst shared = 2;\n"),
    )]);

    // Only both together make the diff wide enough for two panes.
    let maximize = page.get_by_test_id("task-detail-maximize");
    maximize.click();
    page.get_by_test_id("changes-expand").click();
    let panes = side_by_side(&page);
    expect(&panes).timeout(8_000).to_be_visible();

    // The terminal goes when the panel has become wide, and then the editor lays itself out.
    let terminal = dialog(&page).get_by_test_id("task-detail-terminal-dim");
    expect(&terminal).to_have_count(0);
    let read = || read_diff_editor(&page);
    poll(read).timeout(8_000).until(|diff| {
        diff.editor_count == 1 && diff.side_by_side && diff.laid_out && diff.original_width > 0.0
    });

    let toggle_wrap = |is_on: bool| {
        open_options(&page);
        let wrap = options_menu(&page).get_by_test_id("diff-wrap-lines");
        wrap.click();
        expect_checked(&wrap, is_on);
        // An open menu would lie over the panes.
        close_options(&page);
    };

    poll(read)
        .until(|diff| !diff.original_wraps && !diff.modified_wraps && diff.modified_rows < 10);
    let unwrapped = read();
    assert!(unwrapped.original_rows < 10, "{unwrapped:?}");
    // The long lines scroll inside their panes, so both stay beside each other within the editor.
    let whole = panes.bounding_box();
    let original = panes.locator(".editor.original").bounding_box();
    let modified = panes.locator(".editor.modified").bounding_box();
    assert!(original.x >= whole.x - 2.0, "{original:?} in {whole:?}");
    assert!(
        original.right() <= modified.x + 2.0,
        "{original:?} beside {modified:?}"
    );
    assert!(
        modified.right() <= whole.right() + 2.0,
        "{modified:?} in {whole:?}"
    );
    assert!(
        original.width > whole.width * 0.3,
        "{original:?} in {whole:?}"
    );
    assert!(
        modified.width > whole.width * 0.3,
        "{modified:?} in {whole:?}"
    );

    toggle_wrap(true);
    let wrapped_rows = unwrapped.original_rows + WRAP_ROW_GAIN;
    poll(read).until(|diff| {
        diff.modified_wraps
            && diff.original_wraps
            && diff.modified_rows > unwrapped.modified_rows + WRAP_ROW_GAIN
            && diff.original_rows > wrapped_rows
    });

    page.get_by_test_id("diff-view-inline").click();
    split_button(&page).click();
    expect(&panes).to_be_visible();
    poll(read).until(|diff| {
        diff.editor_count == 1
            && diff.side_by_side
            && diff.original_wraps
            && diff.original_rows > wrapped_rows
    });

    toggle_wrap(false);
    poll(read).until(|diff| !diff.original_wraps && diff.original_rows < 10);

    page.get_by_test_id("changes-collapse").click();
    maximize.click();
    close(&page);
}

fn inline_when_narrow() {
    // Neither maximized nor expanded, the diff is too narrow for two panes.
    let page = open_diff(&[changed_code(
        "src/renderer/components/InlineNarrow.tsx",
        (1, 1),
    )]);
    // Chosen by hand, and still the editor shows it inline.
    split_button(&page).click();
    let panes = side_by_side(&page);
    expect(&page.locator(".monaco-diff-editor"))
        .timeout(8_000)
        .to_be_visible();
    expect(&panes).not().to_be_visible();

    let option = options_menu(&page).get_by_test_id("diff-inline-when-narrow");
    open_options(&page);
    expect_checked(&option, true);
    option.click();
    expect_checked(&option, false);
    close_options(&page);
    expect(&panes).timeout(8_000).to_be_visible();

    open_options(&page);
    option.click();
    expect_checked(&option, true);
    close_options(&page);
    expect(&panes).not().timeout(8_000).to_be_visible();
    close(&page);
}

// The editor library keeps a diff inline when a held pointer makes it wider than the limit, until something resets it. So the cases with
// a drag first see that it is wide and still inline.

fn diff_width(page: &Page) -> f64 {
    page.read(
        "() => document.querySelector('.monaco-diff-editor')?.getBoundingClientRect().width ?? 0",
        Value::Null,
    )
}

#[track_caller]
fn set_divider_ratio(page: &Page, ratio: f64) {
    page.evaluate_with(
        "([task, ratio]) => { window.__zustandStores.session.getState().setDividerRatio(task, ratio); }",
        (TASK, ratio),
    );
}

/// Two files in a maximized window whose halves are equal, which is too narrow for the two panes that are chosen.
#[track_caller]
fn open_narrow_diff() -> Page {
    let page = open_diff(&[
        changed(
            "src/renderer/components/LatchFirst.tsx",
            (1, 1),
            "const first = 1;\n",
            "const first = 2;\n",
        ),
        changed(
            "src/renderer/components/LatchSecond.tsx",
            (1, 1),
            "const second = 1;\n",
            "const second = 2;\n",
        ),
    ]);
    page.get_by_test_id("task-detail-maximize").click();
    set_divider_ratio(&page, 0.5);
    split_button(&page).click();
    expect(&page.locator(".monaco-diff-editor"))
        .timeout(8_000)
        .to_be_visible();
    poll(|| diff_width(&page))
        .timeout(5_000)
        .until(|width| *width <= INLINE_UP_TO);
    expect(&side_by_side(&page)).not().to_be_visible();
    page
}

/// Drags the divider to the left until the diff is wide enough for two panes.
#[track_caller]
fn drag_diff_wide(page: &Page) {
    let divider = page.get_by_test_id("task-detail-split-divider");
    let (x, y) = present(divider.try_bounding_box(), "divider that is laid out").middle();
    let missing = INLINE_UP_TO - diff_width(page);
    page.mouse_move(x, y);
    page.mouse_down();
    // Some more than it lacks, and not so much that the divider reaches its end.
    page.mouse_move_in(x - missing - 120.0, y, 12);
    // The editor stays inline only if the button is still held when it measures its new width.
    expect_wide(page);
    settle_frames(page, 2);
    page.mouse_up();
}

#[track_caller]
fn expect_wide(page: &Page) {
    poll(|| diff_width(page))
        .timeout(5_000)
        .until(|width| *width > INLINE_UP_TO);
}

#[track_caller]
fn close_maximized(page: &Page) {
    set_divider_ratio(page, 0.5);
    page.get_by_test_id("task-detail-maximize").click();
    close(page);
}

fn side_by_side_after_a_drag() {
    let page = open_narrow_diff();
    drag_diff_wide(&page);
    let panes = side_by_side(&page);
    expect(&panes).not().to_be_visible();

    split_button(&page).click();
    expect(&panes).timeout(8_000).to_be_visible();
    close_maximized(&page);
}

fn next_file_after_a_drag() {
    let page = open_narrow_diff();
    drag_diff_wide(&page);
    let panes = side_by_side(&page);
    expect(&panes).not().to_be_visible();

    let rows = page.get_by_test_id("changes-file-row");
    rows.having_text("LatchSecond.tsx").first().click();
    expect(&page.locator(".monaco-diff-editor .editor.modified"))
        .timeout(8_000)
        .to_contain_text("second");
    expect(&panes).timeout(8_000).to_be_visible();
    close_maximized(&page);
}

fn pointer_held_while_it_widens() {
    let page = open_narrow_diff();
    let terminal = dialog(&page).get_by_test_id("task-detail-terminal-dim");
    // The right edge of the diff stays where it is, so this place stays inside of it.
    let diff = page.locator(".monaco-diff-editor").try_bounding_box();
    let diff = present(diff, "diff that is laid out");
    page.mouse_move(diff.right() - 60.0, diff.bottom() - 60.0);
    page.mouse_down();
    // Without the mouse, which is held for the whole animation.
    page.get_by_test_id("changes-expand")
        .dispatch_event("click", &Value::Null);
    // It goes when the animation has ended.
    expect(&terminal).to_have_count(0);
    page.mouse_up();

    expect_wide(&page);
    expect(&side_by_side(&page)).to_be_visible();

    page.get_by_test_id("changes-collapse").click();
    expect(&terminal).to_have_count(1);
    close_maximized(&page);
}

fn preview_button(page: &Page) -> Locator {
    page.get_by_test_id("diff-markdown-preview")
}

fn preview(page: &Page) -> Locator {
    page.get_by_test_id("diff-markdown-preview-content")
}

#[track_caller]
fn expect_pressed(page: &Page, is_pressed: bool) {
    expect(&preview_button(page)).to_have_attribute("aria-pressed", is_pressed.to_string());
}

/// The rendered text with this heading.
#[track_caller]
fn expect_preview_of(page: &Page, heading: &str) {
    expect(&preview(page)).to_be_visible();
    expect(&preview(page).locator("h1")).to_have_text(heading);
}

fn file_row(page: &Page, path: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"]"#
    ))
}

fn markdown_has_a_preview() {
    let page = open_changes(&[changed(
        "docs/readme.md",
        (3, 1),
        "# Old Title\n",
        "# New Heading\n\nBody paragraph.\n",
    )]);
    let button = preview_button(&page);
    expect(&button).timeout(8_000).to_be_visible();
    expect_pressed(&page, false);
    expect(&split_button(&page)).to_be_visible();

    button.click();
    expect_pressed(&page, true);
    expect_preview_of(&page, "New Heading");
    // What is only for a diff goes away.
    expect(&split_button(&page)).not().to_be_visible();
    expect(&page.get_by_test_id("diff-view-options"))
        .not()
        .to_be_visible();

    button.click();
    expect_pressed(&page, false);
    expect(&preview(&page)).not().to_be_visible();
    expect(&split_button(&page)).to_be_visible();
    close(&page);
}

fn change_keys_rest_in_a_preview() {
    // With a file before it and one after it, a key that still works would leave this one: there is no diff to step in.
    let page = open_changes(&[
        changed_code("src/nav-guard-before.ts", (1, 1)),
        changed(
            "docs/nav-guard.md",
            (3, 1),
            "# Old Title\n",
            "# Nav Guard Heading\n\nBody paragraph.\n",
        ),
        changed(
            "src/nav-guard-after.ts",
            (1, 1),
            "const b = 1;\n",
            "const b = 2;\n",
        ),
    ]);
    let row = file_row(&page, "docs/nav-guard.md");
    row.locator("button").first().click();
    expect(&preview_button(&page))
        .timeout(8_000)
        .to_be_visible();
    preview_button(&page).click();
    expect_pressed(&page, true);
    expect_preview_of(&page, "Nav Guard Heading");

    for key in ["F7", "Shift+F7"] {
        page.press(key);
        // The panel would choose a file as it takes the key, so a drawn page is later than that.
        settle_frames(&page, 2);
        expect(&row).to_have_attribute("data-selected", "true");
        expect_preview_of(&page, "Nav Guard Heading");
        expect_pressed(&page, true);
    }
    close(&page);
}

fn deleted_file_shows_its_old_text() {
    // The core tells a deleted file with an empty new text.
    let mut deleted = changed(
        "docs/deleted.md",
        (0, 2),
        "# Deleted Doc\n\nOld body.\n",
        "",
    );
    deleted["status"] = json!("D");
    let page = open_changes(&[deleted]);
    expect(&preview_button(&page))
        .timeout(8_000)
        .to_be_visible();
    expect_pressed(&page, false);

    preview_button(&page).click();
    expect_pressed(&page, true);
    expect_preview_of(&page, "Deleted Doc");
    close(&page);
}

fn preview_ends_with_its_file() {
    let page = open_changes(&[
        changed(
            "docs/first.md",
            (2, 1),
            "# First Old\n",
            "# First Heading\n\nBody.\n",
        ),
        changed(
            "docs/second.md",
            (2, 1),
            "# Second Old\n",
            "# Second Heading\n\nBody.\n",
        ),
    ]);
    file_row(&page, "docs/first.md")
        .locator("button")
        .first()
        .click();
    expect(&preview_button(&page))
        .timeout(8_000)
        .to_be_visible();
    preview_button(&page).click();
    expect_pressed(&page, true);
    expect_preview_of(&page, "First Heading");

    let second = file_row(&page, "docs/second.md");
    second.locator("button").first().click();
    expect(&second).to_have_attribute("data-selected", "true");
    expect_pressed(&page, false);
    expect(&preview(&page)).not().to_be_visible();
    expect(&split_button(&page)).to_be_visible();
    close(&page);
}
