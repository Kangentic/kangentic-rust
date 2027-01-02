//! The field for Text match in the editor of an automation: one input for each line, which keys and a paste treat as one text.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Text match pattern lines: keyboard and paste > Delete at the end of a line joins the next line and leaves the caret at the join",
        delete_joins,
    ),
    (
        "Text match pattern lines: keyboard and paste > Backspace at the start of a non-empty line joins it to the non-empty line above",
        backspace_joins,
    ),
    (
        "Text match pattern lines: keyboard and paste > Backspace on an empty middle line removes it and moves focus to the end of the line above",
        backspace_removes,
    ),
    (
        "Text match pattern lines: keyboard and paste > ArrowDown moves to the next line with the caret clamped to its length, and the first and last lines stay put",
        arrows_move,
    ),
    (
        "Text match pattern lines: keyboard and paste > Shift+ArrowUp and Shift+ArrowDown are left to the input instead of moving between lines",
        shift_and_arrows_stay,
    ),
    (
        "Text match pattern lines: keyboard and paste > Enter with a selection drops the selected text, and Ctrl+Enter does not split",
        enter_with_a_selection,
    ),
    (
        "Text match pattern lines: keyboard and paste > an Enter pressed while an IME is composing does not split the line",
        enter_while_composing,
    ),
    (
        "Text match pattern lines: keyboard and paste > a paste with line breaks splices into the middle of a line, a lone CR splits too, and a plain paste is left to the input",
        paste_with_line_breaks,
    ),
    (
        "Text match pattern lines: keyboard and paste > a multi-line draft survives a Trigger switch, and turning the Condition off disables the lines",
        draft_survives,
    ),
]);

/// The editor of a new automation for the end of a turn, with its Text match switched on and empty.
struct Editor {
    page: Page,
    dialog: Locator,
}

impl Editor {
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        // A section slides open, and the centred dialog moves with it, so a click aimed halfway can miss the switch and shut
        // the card. Nothing here tests the slide.
        page.emulate_media(&Media {
            reduced_motion: "reduce".to_owned(),
            ..Media::default()
        });
        create_project(&page, "pattern-lines");
        // A column without automations, and no agent for them, so that a new one begins with Text match.
        page.evaluate(
            "async () => {
              const { swimlanes, automations } = window.electronAPI;
              for (const lane of await swimlanes.list()) await automations.replaceForColumn(lane.id, [], lane.id);
              const automation = { agent: null, model: null };
              await window.__zustandStores.config.getState().updateConfig({ automation });
            }",
        );
        page.locator(r#"[data-swimlane-name="Executing"]"#)
            .locator("text=Executing")
            .click();
        let manager = page.get_by_test_id("board-manager-dialog");
        expect(&manager).timeout(3_000).to_be_visible();
        manager
            .locator(r#"[data-testid="column-automation-add"][data-trigger="turn_end"]"#)
            .click();
        let picker = page.get_by_test_id("column-automation-picker");
        expect(&picker).to_be_visible();
        picker
            .locator(r#"[data-testid="column-automation-picker-type"][data-type="notify"]"#)
            .click();
        let dialog = page.get_by_test_id("edit-automation-dialog");
        expect(&dialog).to_be_visible();
        let editor = Self { page, dialog };
        editor.condition("card-condition-header").click();
        // Nothing in the list can be used while the switch is off.
        editor.condition("card-condition-switch").click();
        editor.condition("add-condition").click();
        editor
            .page
            .get_by_test_id("edit-automation-add-condition-reply")
            .click();
        expect(&editor.lines()).to_have_count(1);
        expect(&editor.line(0)).to_be_enabled();
        editor
    }

    /// Element `edit-automation-<part>` in the section Condition.
    fn condition(&self, part: &str) -> Locator {
        self.dialog
            .get_by_test_id("edit-automation-card-condition")
            .get_by_test_id(&format!("edit-automation-{part}"))
    }

    fn lines(&self) -> Locator {
        self.condition("final-line-line")
    }

    fn line(&self, index: usize) -> Locator {
        self.lines().nth(index)
    }

    /// Types the lines as a user does, with Enter for each new one.
    #[track_caller]
    fn type_lines(&self, texts: &[&str]) {
        self.line(0).fill(texts[0]);
        for (index, text) in texts.iter().enumerate().skip(1) {
            self.page.press("Enter");
            expect(&self.lines()).to_have_count(index + 1);
            expect(&self.line(index)).to_be_focused();
            if !text.is_empty() {
                self.page.type_text(text);
            }
        }
        self.expect_lines(texts);
    }

    #[track_caller]
    fn expect_lines(&self, texts: &[&str]) {
        expect(&self.lines()).to_have_count(texts.len());
        poll(|| {
            self.lines()
                .evaluate_all("(inputs) => inputs.map((input) => input.value)")
        })
        .to_be(json!(texts));
    }

    /// Marks the text from `start` to `end`. The same place twice is only the caret.
    #[track_caller]
    fn select(&self, index: usize, start: usize, end: usize) {
        self.line(index).evaluate_with(
            "(input, [start, end]) => { input.focus(); input.setSelectionRange(start, end); }",
            [start, end],
        );
    }

    #[track_caller]
    fn place_caret(&self, index: usize, place: usize) {
        self.select(index, place, place);
    }

    #[track_caller]
    fn caret(&self, index: usize) -> Value {
        self.line(index).evaluate("(input) => input.selectionStart")
    }

    /// Gives a line an event of a paste, which writes nothing by itself. The answer is whether the field left it to the input.
    #[track_caller]
    fn paste(&self, index: usize, text: &str) -> Value {
        self.line(index).evaluate_with(
            "(input, text) => {
              const clipboardData = new DataTransfer();
              clipboardData.setData('text/plain', text);
              return input.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
            }",
            text,
        )
    }

    /// Each case ends with this.
    #[track_caller]
    fn cancel(&self) {
        self.dialog.get_by_test_id("edit-automation-cancel").click();
        expect(&self.dialog).to_be_hidden();
    }
}

fn delete_joins() {
    let editor = Editor::open();
    editor.type_lines(&["A", "B"]);
    editor.place_caret(0, 1);
    editor.page.press("End");
    editor.page.press("Delete");
    editor.expect_lines(&["AB"]);
    expect(&editor.line(0)).to_be_focused();
    assert_eq!(editor.caret(0), 1);

    editor.page.type_text("x");
    editor.expect_lines(&["AxB"]);
    editor.cancel();
}

fn backspace_joins() {
    let editor = Editor::open();
    editor.type_lines(&["Ready", "Done"]);
    editor.place_caret(1, 0);
    editor.page.press("Backspace");
    editor.expect_lines(&["ReadyDone"]);
    expect(&editor.line(0)).to_be_focused();
    assert_eq!(editor.caret(0), 5);

    editor.page.type_text("X");
    editor.expect_lines(&["ReadyXDone"]);
    editor.cancel();
}

fn backspace_removes() {
    let editor = Editor::open();
    editor.type_lines(&["abc", "", "z"]);
    editor.place_caret(1, 0);
    editor.page.press("Backspace");
    editor.expect_lines(&["abc", "z"]);
    expect(&editor.line(0)).to_be_focused();
    assert_eq!(editor.caret(0), 3);
    editor.cancel();
}

fn arrows_move() {
    let editor = Editor::open();
    editor.type_lines(&["long pattern", "ab"]);
    editor.place_caret(0, 8);
    editor.page.press("ArrowDown");
    expect(&editor.line(1)).to_be_focused();
    assert_eq!(editor.caret(1), 2);

    // Nothing is below the last line, and nothing above the first.
    editor.page.press("ArrowDown");
    expect(&editor.line(1)).to_be_focused();
    editor.page.press("ArrowUp");
    expect(&editor.line(0)).to_be_focused();
    editor.page.press("ArrowUp");
    expect(&editor.line(0)).to_be_focused();
    editor.expect_lines(&["long pattern", "ab"]);
    editor.cancel();
}

fn shift_and_arrows_stay() {
    let editor = Editor::open();
    editor.type_lines(&["abcd", "efgh"]);
    editor.place_caret(1, 2);
    editor.page.press("Shift+ArrowUp");
    expect(&editor.line(1)).to_be_focused();

    editor.place_caret(0, 2);
    editor.page.press("Shift+ArrowDown");
    expect(&editor.line(0)).to_be_focused();
    editor.expect_lines(&["abcd", "efgh"]);
    editor.cancel();
}

fn enter_with_a_selection() {
    let editor = Editor::open();
    editor.type_lines(&["abcdef"]);
    editor.select(0, 2, 4);
    editor.page.press("Enter");
    editor.expect_lines(&["ab", "ef"]);
    expect(&editor.line(1)).to_be_focused();

    editor.place_caret(0, 1);
    editor.page.press("Control+Enter");
    editor.expect_lines(&["ab", "ef"]);
    editor.cancel();
}

fn enter_while_composing() {
    let editor = Editor::open();
    editor.type_lines(&["abcd"]);
    editor.place_caret(0, 2);
    let is_prevented = editor.line(0).evaluate(
        "(input) => {
          const event = new KeyboardEvent('keydown', { key: 'Enter', isComposing: true, bubbles: true, cancelable: true });
          input.dispatchEvent(event);
          return event.defaultPrevented;
        }",
    );
    assert_eq!(is_prevented, false);
    editor.expect_lines(&["abcd"]);
    editor.cancel();
}

fn paste_with_line_breaks() {
    let editor = Editor::open();
    editor.type_lines(&["abcd"]);
    editor.place_caret(0, 2);
    assert_eq!(editor.paste(0, "X\r\nY"), false);
    editor.expect_lines(&["abX", "Ycd"]);
    expect(&editor.line(1)).to_be_focused();
    assert_eq!(editor.caret(1), 1);

    // A carriage return alone is a line break as well.
    editor.line(1).fill("");
    editor.expect_lines(&["abX", ""]);
    assert_eq!(editor.paste(1, "P\rQ"), false);
    editor.expect_lines(&["abX", "P", "Q"]);
    expect(&editor.line(2)).to_be_focused();

    assert_eq!(editor.paste(2, "zz"), true);
    editor.expect_lines(&["abX", "P", "Q"]);
    editor.cancel();
}

fn draft_survives() {
    let editor = Editor::open();
    let draft = ["one", "two", ""];
    editor.type_lines(&draft);

    // One section is open at a time, so Condition closes behind Trigger.
    editor
        .dialog
        .get_by_test_id("edit-automation-card-trigger")
        .get_by_test_id("edit-automation-card-trigger-header")
        .click();
    for trigger in ["enter", "turn_end"] {
        editor
            .dialog
            .get_by_test_id(&format!("edit-automation-trigger-{trigger}"))
            .click();
    }
    editor.condition("card-condition-header").click();
    expect(&editor.condition("condition-line-reply")).to_be_visible();
    editor.expect_lines(&draft);

    let switch = editor.condition("card-condition-switch");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "false");
    // The lines stay where they are, and nobody can edit them.
    expect(&editor.condition("condition-lines")).to_have_attribute("inert", "");
    editor.expect_lines(&draft);
    editor.cancel();
}
