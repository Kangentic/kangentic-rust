//! Copy and Select All in the two sides of a diff, by the keys and by the menu of a right click. Without these the clipboard gets the
//! other side's text, or the keys take a copy away from another part of the window.
//!
//! A browser has no menu of the app, so a case sends the event that the app sends to the page once a user chose an item.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "DiffViewer copy and select-all > Ctrl+C copies the selection from whichever sub-editor holds text focus",
        keys_copy,
    ),
    (
        "DiffViewer copy and select-all > Ctrl+C does nothing when no diff sub-editor holds text focus (does not hijack Ctrl+C elsewhere)",
        keys_without_focus,
    ),
    (
        "DiffViewer copy and select-all > a diff-copy event resolves the ORIGINAL pane by click point, not the modified pane",
        menu_copies_original,
    ),
    (
        "DiffViewer copy and select-all > a diff-copy event resolves the MODIFIED pane by click point",
        menu_copies_modified,
    ),
    (
        "DiffViewer copy and select-all > a diff-select-all event focuses and selects the full range of the resolved (original) pane",
        menu_selects_all,
    ),
    (
        "DiffViewer copy and select-all > diff-copy and diff-select-all are ignored when the click point falls outside this DiffViewer instance",
        menu_elsewhere,
    ),
]);

/// The only line that the two sides do not share, so the copied text says from which side it is.
const ORIGINAL_LINE: &str = "second original line";
const MODIFIED_LINE: &str = "SECOND MODIFIED LINE";

#[track_caller]
fn launch() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_panel_diffviewer_copy.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// Runs a case with the diff open on the page they share, and closes it, so that the next one gets a new editor.
#[track_caller]
fn with_open_diff(case: impl FnOnce(&Page)) {
    let page = shared(launch);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=DiffViewer Copy Task")
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    let toggle = page.get_by_test_id("changes-toggle");
    expect(&toggle).to_be_visible();
    toggle.click();
    page.get_by_test_id("diff-editor-area").wait_visible(8_000);
    let editors = || page.evaluate("() => window.__monaco?.editor.getDiffEditors().length ?? 0");
    poll(editors).timeout(8_000).to_be(1);

    case(&page);

    toggle.click();
    page.press("Control+Shift+W");
    dialog.wait_hidden(8_000);
}

#[track_caller]
fn forget_copies(page: &Page) {
    page.evaluate("() => { window.electronAPI.clipboard.__writeTextCalls.length = 0; }");
}

#[track_caller]
fn copies(page: &Page) -> Vec<String> {
    page.read(
        "() => window.electronAPI.clipboard.__writeTextCalls.slice()",
        (),
    )
}

/// Selects the line that differs, on both sides.
#[track_caller]
fn select_line_on_both_sides(page: &Page) {
    page.evaluate(
        "() => {
          const diff = window.__monaco.editor.getDiffEditors()[0];
          for (const editor of [diff.getOriginalEditor(), diff.getModifiedEditor()]) {
            const endColumn = editor.getModel().getLineMaxColumn(2);
            editor.setSelection({ startLineNumber: 2, startColumn: 1, endLineNumber: 2, endColumn });
          }
        }",
    );
}

#[derive(Clone, Copy)]
enum Side {
    Original,
    Modified,
}

/// The middle of a side. The editor says which element is which, because their order in the page says nothing.
#[track_caller]
fn middle_of(page: &Page, side: Side) -> Value {
    page.evaluate_with(
        "(isOriginal) => {
          const diff = window.__monaco.editor.getDiffEditors()[0];
          const node = (isOriginal ? diff.getOriginalEditor() : diff.getModifiedEditor()).getDomNode();
          if (!node) throw new Error('that side is not in the page');
          const box = node.getBoundingClientRect();
          return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
        }",
        matches!(side, Side::Original),
    )
}

fn keys_copy() {
    with_open_diff(|page| {
        page.evaluate(
            "() => {
              const editor = window.__monaco.editor.getDiffEditors()[0].getModifiedEditor();
              const endColumn = editor.getModel().getLineMaxColumn(2);
              editor.setSelection({ startLineNumber: 2, startColumn: 1, endLineNumber: 2, endColumn });
              editor.focus();
            }",
        );
        let has_focus = || {
            page.evaluate(
                "() => window.__monaco.editor.getDiffEditors()[0].getModifiedEditor().hasTextFocus()",
            )
        };
        poll(has_focus).to_be(true);

        forget_copies(page);
        page.press("Control+c");
        poll(|| copies(page).len()).until(|count| *count > 0);
        let copies = copies(page);
        assert!(
            copies.iter().any(|text| text == MODIFIED_LINE),
            "it copied {copies:?}"
        );
    });
}

fn keys_without_focus() {
    with_open_diff(|page| {
        // There has to be a selection. Without the look at the focus, the keys would copy it, and that is what must not happen.
        select_line_on_both_sides(page);
        page.evaluate("() => { document.activeElement?.blur(); }");
        let has_focus = || {
            page.evaluate(
                "() => {
                  const diff = window.__monaco.editor.getDiffEditors()[0];
                  return diff.getOriginalEditor().hasTextFocus() || diff.getModifiedEditor().hasTextFocus();
                }",
            )
        };
        poll(has_focus).to_be(false);

        forget_copies(page);
        page.press("Control+c");
        // The key itself copies, so a copy is on the list by the time the page has drawn.
        settle_frames(page, 2);
        let count = copies(page).len();
        assert_eq!(count, 0, "the keys copied without the focus");
    });
}

/// Asks for a copy at a point of one side, and gives back all that was copied.
#[track_caller]
fn copy_at(page: &Page, side: Side) -> Value {
    select_line_on_both_sides(page);
    forget_copies(page);
    let point = middle_of(page, side);
    page.evaluate_with(
        "(detail) => {
          window.dispatchEvent(new CustomEvent('diff-copy', { detail }));
          return window.electronAPI.clipboard.__writeTextCalls.slice();
        }",
        point,
    )
}

fn menu_copies_original() {
    with_open_diff(|page| {
        assert_eq!(copy_at(page, Side::Original), json!([ORIGINAL_LINE]));
    });
}

fn menu_copies_modified() {
    with_open_diff(|page| {
        assert_eq!(copy_at(page, Side::Modified), json!([MODIFIED_LINE]));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelectedAll {
    original_focused: bool,
    modified_focused: bool,
    selection: Value,
    whole: Value,
}

fn menu_selects_all() {
    with_open_diff(|page| {
        let point = middle_of(page, Side::Original);
        // A selection also knows where its cursor is, so only the four numbers of a range are compared.
        let seen: SelectedAll = page.read(
            "(detail) => {
              window.dispatchEvent(new CustomEvent('diff-select-all', { detail }));
              const diff = window.__monaco.editor.getDiffEditors()[0];
              const original = diff.getOriginalEditor();
              const selection = original.getSelection();
              return {
                originalFocused: original.hasTextFocus(),
                modifiedFocused: diff.getModifiedEditor().hasTextFocus(),
                selection: selection && {
                  startLineNumber: selection.startLineNumber,
                  startColumn: selection.startColumn,
                  endLineNumber: selection.endLineNumber,
                  endColumn: selection.endColumn,
                },
                whole: original.getModel().getFullModelRange(),
              };
            }",
            point,
        );
        assert!(seen.original_focused, "the clicked side has no focus");
        assert!(!seen.modified_focused, "the other side has the focus");
        assert_eq!(seen.selection, seen.whole);
    });
}

#[derive(Deserialize)]
struct Elsewhere {
    copies: Vec<String>,
    selection: Value,
}

fn menu_elsewhere() {
    with_open_diff(|page| {
        // Above the editor is the row of buttons, which is no part of it.
        let area = page.get_by_test_id("diff-editor-area").bounding_box();
        let point = json!({ "x": area.x + 10.0, "y": (area.y - 30.0).max(0.0) });

        page.evaluate(
            "() => {
              window.__monaco.editor.getDiffEditors()[0].getOriginalEditor()
                .setSelection({ startLineNumber: 2, startColumn: 1, endLineNumber: 2, endColumn: 3 });
            }",
        );
        forget_copies(page);
        let before = page.evaluate(
            "() => window.__monaco.editor.getDiffEditors()[0].getOriginalEditor().getSelection()",
        );
        let after: Elsewhere = page.read(
            "(detail) => {
              window.dispatchEvent(new CustomEvent('diff-copy', { detail }));
              window.dispatchEvent(new CustomEvent('diff-select-all', { detail }));
              return {
                copies: window.electronAPI.clipboard.__writeTextCalls.slice(),
                selection: window.__monaco.editor.getDiffEditors()[0].getOriginalEditor().getSelection(),
              };
            }",
            point,
        );
        assert_eq!(after.copies, Vec::<String>::new());
        assert_eq!(after.selection, before);
    });
}
