//! The text field of an automation that marks its `{{variables}}`. It draws the text twice: a clear input over a copy with the marks.
//! Without these tests the two could slide apart, the text could be hidden, or a variable could land in the wrong place.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id};
use crate::board::let_any_close_finish;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "TemplateTextField > the textarea and its mirror agree on every property that moves a character",
        same_type,
    ),
    (
        "TemplateTextField > the painted text is not covered by the textarea that sits over it",
        text_is_not_covered,
    ),
    (
        "TemplateTextField > the two layers occupy the same box",
        same_box,
    ),
    (
        "TemplateTextField > paints a known variable as known and an unknown one as unknown, and names the unknown",
        known_and_unknown,
    ),
    (
        "TemplateTextField > a pill pads only into whitespace, never over the character beside it",
        room_beside_a_mark,
    ),
    (
        "TemplateTextField > says nothing when every variable is known",
        no_word_when_all_are_known,
    ),
    (
        "TemplateTextField > recognises the move variables, which only an automation has",
        variables_of_a_move,
    ),
    (
        "TemplateTextField > repaints as the value is typed, and fill() still drives the control",
        repaints_while_typing,
    ),
    (
        "TemplateTextField > keeps the mirror on the text when a long value scrolls",
        scrolls_together,
    ),
    (
        "TemplateTextField > typing {{ opens the picker, filters it, and Enter inserts at the caret",
        picker_filters_and_inserts,
    ),
    (
        "TemplateTextField > arrow keys move the inline selection and the caret lands after the insert",
        picker_by_arrow_keys,
    ),
    (
        "TemplateTextField > accepting a variable adds the space after it",
        adds_a_space,
    ),
    (
        "TemplateTextField > accepting a variable adds no second space where one is already there",
        adds_no_second_space,
    ),
    (
        "TemplateTextField > Escape closes the inline picker without closing the dialog it sits in",
        escape_closes_the_picker,
    ),
    (
        "TemplateTextField > a completed variable does not re-open the picker",
        whole_variable_opens_nothing,
    ),
    (
        "TemplateTextField > the Template variable button inserts at the caret of the highlighted field",
        button_inserts_at_the_caret,
    ),
    (
        "TemplateTextField > an edit made through the field persists on save",
        kept_on_save,
    ),
]);

/// The field for the message to an agent, in the dialog of one automation, in the settings of the columns.
struct Message {
    page: Page,
    columns: Locator,
    editor: Locator,
    field: Locator,
    picker: Locator,
}

impl Message {
    /// Opens it on a new project. The automation goes into Code Review through the core, because the way there is not what is looked at.
    #[track_caller]
    fn open(text: &str) -> Self {
        let page = launch_page();
        create_project(&page, &format!("TemplateField Test {}", run_id()));
        page.evaluate_with(
            "async (message) => {
              const lanes = await window.electronAPI.swimlanes.list();
              const lane = lanes.find((one) => one.name === 'Code Review');
              if (!lane) throw new Error('No Code Review column');
              await window.electronAPI.automations.replaceForColumn(lane.id, [{
                id: '', swimlane_id: lane.id, name: 'Review', type: 'send_message', trigger: 'enter', position: 0, enabled: true,
                config: { message }, created_at: '', updated_at: '',
              }], lane.id);
            }",
            text,
        );
        let message = Self {
            columns: page.get_by_test_id("board-manager-dialog"),
            editor: page.get_by_test_id("edit-automation-dialog"),
            field: page.get_by_test_id("automation-config-message"),
            picker: page.get_by_test_id("automation-config-message-inline-picker"),
            page,
        };
        message
            .page
            .locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=Code Review")
            .click();
        expect(&message.columns).timeout(3_000).to_be_visible();
        message
            .columns
            .locator(r#"[data-testid="column-automation-row"][data-name="Review"]"#)
            .get_by_test_id("column-automation-edit")
            .click();
        expect(&message.editor).to_be_visible();
        expect(&message.field).to_have_value(text);
        message
    }

    /// The same with the caret in the field.
    #[track_caller]
    fn open_focused(text: &str) -> Self {
        let message = Self::open(text);
        message.field.click();
        message
    }

    /// Each variable that is marked: its name, whether the field knows it, and the text.
    #[track_caller]
    fn marked(&self) -> Value {
        self.page
            .get_by_test_id("automation-config-message-mirror")
            .locator("[data-template-variable]")
            .evaluate_all(
                "(marks) => marks.map((mark) => [
                  mark.getAttribute('data-template-variable'), mark.getAttribute('data-known'), mark.textContent,
                ])",
            )
    }

    /// The word on names that nobody knows.
    fn unknown(&self) -> Locator {
        self.page
            .get_by_test_id("automation-config-message-unknown")
    }

    fn options(&self) -> Locator {
        self.picker
            .get_by_test_id("automation-config-message-inline-option")
    }
}

/// The color is not among them, nor the background or the color of the border, because these differ on purpose.
fn same_type() {
    let message = Message::open("/code-review");
    let different: Vec<String> = message.page.read(
        r#"() => {
          const input = document.querySelector('[data-testid="automation-config-message"]');
          const copy = document.querySelector('[data-testid="automation-config-message-mirror"]');
          if (!input || !copy) return ['one of the two is missing'];
          const keys = [
            'fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing', 'wordSpacing', 'lineHeight', 'textIndent',
            'textTransform', 'whiteSpace', 'overflowWrap', 'wordBreak', 'tabSize', 'paddingTop', 'paddingRight', 'paddingBottom',
            'paddingLeft', 'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth',
          ];
          const front = getComputedStyle(input);
          const back = getComputedStyle(copy);
          return keys.filter((key) => front[key] !== back[key])
            .map((key) => `${key}: "${front[key]}" in the input and "${back[key]}" in the copy`);
        }"#,
        Value::Null,
    );
    assert!(
        different.is_empty(),
        "the marks slide off the caret: {different:?}"
    );
}

/// What lies where the text of a variable is.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Covering {
    background: String,
    input_is_on_top: bool,
    variable_has_size: bool,
}

/// The input lies over the text, so any background of its own would leave the field empty to the eye.
fn text_is_not_covered() {
    let message = Message::open("/review {{baseBranch}}");
    let covering: Option<Covering> = message.page.read(
        r#"() => {
          const input = document.querySelector('[data-testid="automation-config-message"]');
          const variable = document.querySelector('[data-template-variable="baseBranch"]');
          if (!input || !variable) return null;
          const box = variable.getBoundingClientRect();
          const top = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
          return {
            background: getComputedStyle(input).backgroundColor,
            inputIsOnTop: top === input,
            variableHasSize: box.width > 0 && box.height > 0,
          };
        }"#,
        Value::Null,
    );
    let covering = present(covering, "input over a variable");
    assert_eq!(
        covering.background, "rgba(0, 0, 0, 0)",
        "the input hides the text"
    );
    assert!(covering.variable_has_size);
    assert!(covering.input_is_on_top, "a click has to reach the input");
}

fn same_box() {
    let message = Message::open("/code-review");
    // Both in one look, because the dialog still grows while it opens.
    let worst = || -> Option<f64> {
        message.page.read(
            r#"() => {
              const front = document.querySelector('[data-testid="automation-config-message"]')?.getBoundingClientRect();
              const back = document.querySelector('[data-testid="automation-config-message-mirror"]')?.getBoundingClientRect();
              if (!front || !back) return null;
              return Math.max(Math.abs(front.x - back.x), Math.abs(front.y - back.y), Math.abs(front.width - back.width));
            }"#,
            Value::Null,
        )
    };
    // Computers round parts of a pixel differently. A real shift is whole pixels.
    poll(worst).until(|worst| worst.is_some_and(|worst| worst < 2.0));
}

fn known_and_unknown() {
    let message = Message::open("/review {{baseBranch}} and {{nope}}");
    poll(|| message.marked()).to_be(json!([
        ["baseBranch", "true", "{{baseBranch}}"],
        ["nope", "false", "{{nope}}"],
    ]));
    expect(&message.unknown()).to_be_visible();
    // It is only a fact. The agent gets the name as it stands.
    expect(&message.unknown()).to_have_text("Unknown variable: nope. It will be sent as written.");
}

/// A mark is drawn a little wider than its text, without moving a letter. So it would cover a letter right beside it, and is wider only
/// where a space or the end is.
fn room_beside_a_mark() {
    let message = Message::open("go {{title}} now");
    let room = || {
        message.page.evaluate(
            "() => [...document.querySelectorAll('[data-template-variable]')].map((mark) => {
              const style = getComputedStyle(mark);
              return [mark.dataset.templateVariable, style.paddingLeft, style.paddingRight];
            })",
        )
    };
    poll(room).to_be(json!([["title", "1px", "1px"]]));

    // A letter right after it.
    message.field.fill("{{description}}s");
    poll(room).to_be(json!([["description", "1px", "0px"]]));

    // Two that touch.
    message.field.fill("{{title}}{{toColumn}}");
    poll(room).to_be(json!([["title", "1px", "0px"], ["toColumn", "0px", "1px"]]));
}

fn no_word_when_all_are_known() {
    let message = Message::open("/review {{title}} on {{toColumn}}");
    poll(|| message.marked()).to_be(json!([
        ["title", "true", "{{title}}"],
        ["toColumn", "true", "{{toColumn}}"],
    ]));
    expect(&message.unknown()).to_have_count(0);
}

/// An automation runs on a move, so it knows both columns. The prompt that starts an agent does not.
fn variables_of_a_move() {
    let message = Message::open("{{fromColumn}} -> {{toColumn}} ({{trigger}})");
    let marked = message.marked();
    let known: Vec<&Value> = marked
        .as_array()
        .into_iter()
        .flatten()
        .map(|mark| &mark[1])
        .collect();
    assert_eq!(known, ["true", "true", "true"]);
}

fn repaints_while_typing() {
    let message = Message::open("");
    message.field.fill("start {{taskNumber}}");
    poll(|| message.marked()).to_be(json!([["taskNumber", "true", "{{taskNumber}}"]]));

    // Typed letter by letter, so that the marks are drawn anew each time.
    message.field.click();
    message.page.press("End");
    message.page.type_text(" {{labels}}");
    poll(|| message.marked()).to_be(json!([
        ["taskNumber", "true", "{{taskNumber}}"],
        ["labels", "true", "{{labels}}"],
    ]));
}

fn scrolls_together() {
    let message = Message::open("");
    message.field.fill(&("line\n".repeat(40) + "{{title}}"));
    message
        .field
        .evaluate("(input) => { input.scrollTop = input.scrollHeight; }");
    // Whether the input has scrolled, and how far the copy is from it.
    let scrolled = || -> Option<(bool, f64)> {
        message.page.read(
            r#"() => {
              const input = document.querySelector('[data-testid="automation-config-message"]');
              const copy = document.querySelector('[data-testid="automation-config-message-mirror"]');
              if (!input || !copy) return null;
              return [input.scrollTop > 0, Math.abs(input.scrollTop - copy.scrollTop)];
            }"#,
            Value::Null,
        )
    };
    poll(scrolled).to_be(Some((true, 0.0)));
}

fn picker_filters_and_inserts() {
    let message = Message::open_focused("");
    message.page.type_text("/review {{");
    expect(&message.picker).to_be_visible();
    message.page.type_text("base");
    let options = message.options();
    poll(|| options.evaluate_all("(all) => all.map((option) => option.getAttribute('data-name'))"))
        .to_be(json!(["baseBranch"]));

    message.page.press("Enter");
    // It takes the place of what was typed, braces included.
    expect(&message.field).to_have_value("/review {{baseBranch}} ");
    expect(&message.picker).to_have_count(0);
}

fn picker_by_arrow_keys() {
    let message = Message::open_focused("");
    message.page.type_text("{{");
    expect(&message.picker).to_be_visible();
    let first = message
        .options()
        .first()
        .get_attribute("data-name")
        .unwrap_or_default();
    message.page.press("ArrowDown");
    let active = message
        .picker
        .locator(r#"[data-testid="automation-config-message-inline-option"][data-active="true"]"#);
    expect(&active).not().to_have_attribute("data-name", first);

    let picked = active.get_attribute("data-name").unwrap_or_default();
    message.page.press("Enter");
    expect(&message.field).to_have_value(format!("{{{{{picked}}}}} "));
    // What is typed next comes after the variable and its space.
    message.page.type_text("!");
    expect(&message.field).to_have_value(format!("{{{{{picked}}}}} !"));
}

fn adds_a_space() {
    let message = Message::open_focused("");
    message.page.type_text("{{base");
    expect(&message.picker).to_be_visible();
    message.page.press("Enter");
    expect(&message.field).to_have_value("{{baseBranch}} ");
}

/// Else each new choice in the middle of a line would make the gap wider.
fn adds_no_second_space() {
    let message = Message::open_focused(" and more");
    message.page.press("Home");
    message.page.type_text("{{base");
    expect(&message.picker).to_be_visible();
    message.page.press("Enter");
    expect(&message.field).to_have_value("{{baseBranch}} and more");
}

/// The dialog listens for Escape too.
fn escape_closes_the_picker() {
    let message = Message::open_focused("");
    message.page.type_text("{{");
    expect(&message.picker).to_be_visible();
    message.page.press("Escape");
    expect(&message.picker).to_have_count(0);
    let_any_close_finish(&message.page);
    expect(&message.editor).to_be_visible();
}

fn whole_variable_opens_nothing() {
    let message = Message::open_focused("");
    message.page.type_text("{{title}}");
    expect(&message.picker).to_have_count(0);
}

fn button_inserts_at_the_caret() {
    let message = Message::open_focused("Run  now");
    // Between the two spaces.
    message
        .field
        .evaluate("(input) => { input.setSelectionRange(4, 4); }");
    message
        .editor
        .get_by_test_id("automation-config-message-variable-trigger")
        .click();
    message
        .page
        .get_by_test_id("automation-config-message-variable-menu")
        .locator("button")
        .having_text("{{title}}")
        .first()
        .click();
    expect(&message.field).to_have_value("Run {{title}} now");
    poll(|| message.marked()).to_be(json!([["title", "true", "{{title}}"]]));
}

fn kept_on_save() {
    let message = Message::open("/code-review");
    message.field.fill("/code-review {{baseBranch}}");
    message
        .editor
        .get_by_test_id("edit-automation-done")
        .click();
    expect(&message.editor).to_have_count(0);
    message.columns.get_by_test_id("board-manager-save").click();
    message.columns.wait_detached(10_000);

    let saved = message.page.evaluate(
        "async () => {
          const lanes = await window.electronAPI.swimlanes.list();
          const lane = lanes.find((one) => one.name === 'Code Review');
          const rows = await window.electronAPI.automations.list();
          return rows.filter((row) => row.swimlane_id === lane?.id).map((row) => row.config.message);
        }",
    );
    assert_eq!(saved, json!(["/code-review {{baseBranch}}"]));
}
