//! The list of conditions in the window of an automation: what Add condition offers and leaves out, the field of each line, and the
//! button for variables at the end of a field.
use serde_json::json;

use super::edit_automation_guards::editor::{Board, ENTER, TURN_END};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Edit automation: the Condition list, first line > adding the first line with the switch off switches the Condition on",
        first_line_switches_on,
    ),
    (
        "Edit automation: the Condition list > on a turn end the menu offers all five kinds in three groups, and leaves out what is added",
        menu_at_turn_end,
    ),
    (
        "Edit automation: the Condition list > on enter the menu leaves out the whole Text match group, and Add condition hides once every kind is added",
        menu_on_enter,
    ),
    (
        "Edit automation: the Condition list > a Labels line switches to Without, a second Labels line takes the free mode, and both save as two lists",
        labels_with_and_without,
    ),
    (
        "Edit automation: the Condition list > Priority takes levels from its suggestions as chips, and a saved row reopens with both",
        levels_from_suggestions,
    ),
    (
        "Edit automation: the Condition list > Priority keeps typed text that names no level on Enter, clears it on blur, and still adds an exact name",
        typed_levels,
    ),
    (
        "Edit automation: the Condition list > an Evaluation with no Automation agent shows the setup box, and Set up opens Settings",
        set_up_opens_settings,
    ),
    (
        "Edit automation: the Condition list > a Reply and an Evaluation save together and reopen as two lines, and the Reply never offers the agent reply as a variable",
        reply_and_evaluation,
    ),
    (
        "Edit automation: the Condition list > the template variable button sits flush against the right edge of its field",
        button_at_the_field,
    ),
]);

impl Board {
    #[track_caller]
    fn open_conditions(&self) {
        let section = self.section("condition");
        if section.get_attribute("data-open").as_deref() != Some("true") {
            self.header_of("condition").click();
        }
        expect(&section).to_have_attribute("data-open", "true");
    }

    /// A new Priority or Labels line gets the cursor, which opens its suggestions over the button for the next one. Escape closes them,
    /// and not the window.
    #[track_caller]
    fn close_suggestions(&self) {
        let suggestions = self.page.get_by_test_id("label-suggestions");
        if suggestions.count() == 0 {
            return;
        }
        self.page.press("Escape");
        expect(&suggestions).to_have_count(0);
        expect(&self.editor()).to_be_visible();
    }

    /// Opens the menu of Add condition. While the switch is off, the lines take no input, so that goes on first.
    #[track_caller]
    fn open_kinds(&self) {
        self.open_conditions();
        self.close_suggestions();
        let switch = self.switch_of("condition");
        if switch.get_attribute("aria-checked").as_deref() != Some("true") {
            switch.click();
        }
        self.in_condition("add-condition").click();
        expect(&self.condition_menu()).to_be_visible();
    }

    #[track_caller]
    fn pick_kind(&self, kind: &str) {
        self.open_kinds();
        self.menu_item(kind).click();
        expect(&self.condition_menu()).to_have_count(0);
        expect(&self.line(kind)).to_be_visible();
        if ["priority", "labels"].contains(&kind) {
            expect(&self.in_condition(&format!("condition-{kind}"))).to_be_focused();
            self.close_suggestions();
        }
    }

    /// A second Priority or Labels line. With is taken by the first, so this one is Without.
    #[track_caller]
    fn pick_second_line(&self, kind: &str) {
        self.open_kinds();
        self.menu_item(kind).click();
        expect(&self.condition_menu()).to_have_count(0);
        expect(&self.line(&format!("{kind}-without"))).to_be_visible();
        expect(&self.in_condition(&format!("condition-{kind}-without"))).to_be_focused();
        self.close_suggestions();
    }

    /// The name of the group in the menu.
    fn kinds_group(&self, name: &str) -> Locator {
        self.condition_menu().get_by_text_exactly(name)
    }

    /// Types a label and takes it with Enter.
    #[track_caller]
    fn add_label(&self, field: &str, label: &str) {
        let field = self.in_condition(field);
        field.fill(label);
        field.press("Enter");
        self.close_suggestions();
    }

    /// The button starts where the field ends. Both are read at once, so that one moment decides.
    #[track_caller]
    fn expect_flush(&self, field: &Locator, button: &str) {
        expect(&self.editor().get_by_test_id(button)).to_be_visible();
        let gap = field.evaluate_with(
            "(field, id) => {
              const button = document.querySelector(`[data-testid=\"${id}\"]`);
              return button.getBoundingClientRect().left - field.getBoundingClientRect().right;
            }",
            button,
        );
        let gap = gap.as_f64().expect("a gap is a number");
        assert!(gap.abs() <= 1.0, "they are {gap} pixels apart");
    }
}

fn first_line_switches_on() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "send_message");
    board.open_conditions();
    let switch = board.switch_of("condition");
    expect(&switch).to_have_attribute("aria-checked", "false");
    // With an empty list there is nothing that the switch could hold back.
    board.in_condition("add-condition").click();
    expect(&board.condition_menu()).to_be_visible();
    board.menu_item("labels").click();
    expect(&board.line("labels")).to_be_visible();
    expect(&switch).to_have_attribute("aria-checked", "true");
    board.close_suggestions();
}

fn menu_at_turn_end() {
    let board = Board::open_on("Executing");
    let menu = board.condition_menu();
    let add = board.in_condition("add-condition");
    board.add(TURN_END, "notify");
    board.open_conditions();
    expect(&board.in_condition("condition-empty")).to_have_text("Runs for every task.");
    board.open_kinds();
    for group in ["Task", "Text match", "Agent"] {
        expect(&board.kinds_group(group)).to_be_visible();
    }
    for kind in ["priority", "labels", "reply", "prompt", "evaluation"] {
        expect(&board.menu_item(kind)).to_be_visible();
    }

    // Priority can be there twice, With and Without, so the menu keeps it.
    board.menu_item("priority").click();
    expect(&board.line("priority")).to_be_visible();
    expect(&board.in_condition("condition-priority")).to_be_focused();
    board.close_suggestions();
    add.click();
    expect(&menu).to_be_visible();
    expect(&board.menu_item("priority")).to_be_visible();
    expect(&board.menu_item("labels")).to_be_visible();

    // Reply and Prompt are stored in one field, so one takes the other out of the menu, and with both their group goes.
    board.menu_item("reply").click();
    expect(&board.line("reply")).to_be_visible();
    expect(&board.in_condition("final-line-line")).to_be_focused();
    add.click();
    expect(&board.menu_item("reply")).to_have_count(0);
    expect(&board.menu_item("prompt")).to_have_count(0);
    expect(&board.kinds_group("Text match")).to_have_count(0);
    expect(&board.menu_item("labels")).to_be_visible();
    expect(&board.menu_item("evaluation")).to_be_visible();
    board.page.press("Escape");
    expect(&menu).to_have_count(0);
    expect(&board.editor()).to_be_visible();

    // Without Reply both can be had again.
    board.line("reply-remove").click();
    expect(&board.line("reply")).to_have_count(0);
    board.pick_kind("prompt");
    add.click();
    expect(&board.menu_item("reply")).to_have_count(0);
    expect(&board.menu_item("prompt")).to_have_count(0);
}

fn menu_on_enter() {
    let board = Board::open_on("Executing");
    let add = board.in_condition("add-condition");
    board.add(ENTER, "notify");
    board.open_kinds();
    expect(&board.kinds_group("Task")).to_be_visible();
    expect(&board.kinds_group("Agent")).to_be_visible();
    expect(&board.kinds_group("Text match")).to_have_count(0);
    expect(&board.menu_item("reply")).to_have_count(0);
    expect(&board.menu_item("prompt")).to_have_count(0);
    board.menu_item("priority").click();
    expect(&board.line("priority")).to_be_visible();
    expect(&board.in_condition("condition-priority")).to_be_focused();
    board.close_suggestions();

    board.pick_kind("labels");
    board.pick_kind("evaluation");
    // Priority and Labels can each have one more line. After those nothing is left, and the button goes.
    expect(&add).to_be_visible();
    board.pick_second_line("priority");
    board.pick_second_line("labels");
    expect(&add).to_have_count(0);
    let removes = board
        .in_condition("condition-list")
        .locator(r#"[data-testid^="edit-automation-condition-line-"][data-testid$="-remove"]"#);
    expect(&removes).to_have_count(5);
}

fn labels_with_and_without() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "notify");
    board.name_it("Not UI bugs");
    board.pick_kind("labels");
    board.add_label("condition-labels", "bug");

    // The line becomes a Without line with the same labels, and a With line again.
    board.line("labels-mode-without").click();
    expect(&board.line("labels-without")).to_be_visible();
    expect(&board.line("labels")).to_have_count(0);
    expect(&board.line("labels-without-mode-without")).to_have_attribute("aria-checked", "true");
    board.line("labels-without-mode-with").click();
    expect(&board.line("labels")).to_be_visible();

    // With two lines each has its own mode, and cannot take that of the other.
    board.pick_second_line("labels");
    expect(&board.line("labels-without-mode-with")).to_be_disabled();
    expect(&board.line("labels-mode-without")).to_be_disabled();
    board.add_label("condition-labels-without", "ui");

    board.done();
    expect(&board.mark("Not UI bugs", "condition")).to_have_attribute(
        "aria-label",
        r#"Condition: for label "bug"; for label without "ui"."#,
    );
    board.save();
    assert_eq!(
        board.saved("Executing", "Not UI bugs")["filter"],
        json!({
            "priorities": { "with": [], "without": [] },
            "labels": { "with": ["bug"], "without": ["ui"] },
        })
    );
}

fn levels_from_suggestions() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "notify");
    board.name_it("Urgent ping");
    board.pick_kind("priority");
    let field = board.in_condition("condition-priority");
    let chips = board.in_condition("condition-priority-chip");
    let suggestion = |level: &str| {
        board
            .page
            .get_by_test_id("label-suggestion")
            .having_text(level)
    };
    let levels = || chips.evaluate_all("(all) => all.map((one) => one.getAttribute('data-value'))");
    // The suggestions open when the field gets the focus.
    let open_suggestions = || {
        field.blur();
        field.click();
    };

    open_suggestions();
    expect(&suggestion("High")).to_be_visible();
    suggestion("High").click();
    expect(&chips).to_have_count(1);
    expect(&chips.first()).to_have_attribute("data-value", "3");
    // What is taken is not offered again.
    expect(&suggestion("High")).to_have_count(0);
    open_suggestions();
    expect(&suggestion("Urgent")).to_be_visible();
    suggestion("Urgent").click();
    expect(&chips).to_have_count(2);
    poll(levels).to_be(json!(["3", "4"]));
    board.done();
    expect(&board.mark("Urgent ping", "condition")).to_have_attribute(
        "aria-label",
        r#"Condition: for priority "High" or "Urgent"."#,
    );

    board.edit("Urgent ping");
    board.open_conditions();
    expect(&chips).to_have_count(2);
    poll(levels).to_be(json!(["3", "4"]));
    board.part("cancel").click();
    board.save();
    assert_eq!(
        board.saved("Executing", "Urgent ping")["filter"]["priorities"],
        json!({ "with": [3, 4], "without": [] })
    );
}

fn typed_levels() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "notify");
    board.pick_kind("priority");
    let field = board.in_condition("condition-priority");
    let chips = board.in_condition("condition-priority-chip");

    // No level has this name. Enter leaves the text, and to go away from the field clears it.
    field.click();
    field.fill("zz");
    field.press("Enter");
    expect(&field).to_have_value("zz");
    expect(&chips).to_have_count(0);
    board.part("name").click();
    expect(&field).to_have_value("");
    expect(&chips).to_have_count(0);

    field.click();
    field.fill("Urgent");
    field.press("Enter");
    expect(&chips).to_have_count(1);
    expect(&chips.first()).to_have_attribute("data-value", "4");
    expect(&field).to_have_value("");
}

fn set_up_opens_settings() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "notify");
    board.pick_kind("evaluation");
    let settings = board.page.get_by_test_id("settings-panel");
    let setup = board.in_condition("condition-setup");
    expect(&setup).to_be_visible();
    expect(&board.in_condition("condition")).to_have_count(0);
    expect(&settings).to_have_count(0);
    setup
        .get_by_test_id("edit-automation-open-settings")
        .click();
    expect(&settings).to_be_visible();

    board
        .page
        .evaluate("() => { window.__zustandStores.config.getState().setSettingsOpen(false); }");
    expect(&settings).to_have_count(0);
}

fn reply_and_evaluation() {
    let board = Board::open();
    board.set_agent(Some("sonnet"));
    board.open_column("Executing");
    board.add(TURN_END, "notify");
    board.name_it("Both checks");
    let reply = board.in_condition("final-line-line");
    let evaluation = board.in_condition("condition");
    board.pick_kind("reply");
    reply.fill("*all green*");
    board.pick_kind("evaluation");
    expect(&evaluation).to_be_visible();
    evaluation.fill("The review is clean");

    // The line is compared with the agent's reply itself, so that is no variable there. In an Evaluation it is one.
    board.in_condition("final-line-variable-trigger").click();
    let menu = board
        .page
        .get_by_test_id("edit-automation-final-line-variable-menu");
    expect(&menu).to_be_visible();
    expect(&menu.get_by_text_exactly("{{title}}")).to_be_visible();
    expect(&menu.get_by_text_exactly("{{agentReply}}")).to_have_count(0);
    board.page.press("Escape");
    expect(&menu).to_have_count(0);
    board.in_condition("condition-variable-trigger").click();
    let menu = board
        .page
        .get_by_test_id("edit-automation-condition-variable-menu");
    expect(&menu.get_by_text_exactly("{{agentReply}}")).to_be_visible();
    board.page.press("Escape");
    expect(&menu).to_have_count(0);

    board.done();
    expect(&board.mark("Both checks", "condition")).to_have_attribute(
        "aria-label",
        r#"Condition: only if the last line reads "*all green*"; only if the review is clean."#,
    );
    board.save();
    let saved = board.saved("Executing", "Both checks");
    assert_eq!(saved["final_line"], "*all green*");
    assert_eq!(saved["text_match_source"], "agent");
    assert_eq!(saved["condition"], "The review is clean");

    board.open_column("Executing");
    board.edit("Both checks");
    board.open_conditions();
    expect(&board.line("reply")).to_be_visible();
    expect(&board.line("evaluation")).to_be_visible();
    expect(&reply).to_have_value("*all green*");
    expect(&evaluation).to_have_value("The review is clean");
}

fn button_at_the_field() {
    let board = Board::open();
    board.set_agent(Some("sonnet"));
    board.open_column("Executing");
    board.add(TURN_END, "send_message");

    let button = "automation-config-message-variable-trigger";
    expect(&board.editor().get_by_test_id(button))
        .to_have_attribute("aria-label", "Template variable");
    let message = board.editor().get_by_test_id("automation-config-message");
    board.expect_flush(&message, button);

    board.pick_kind("reply");
    board.expect_flush(
        &board.in_condition("final-line"),
        "edit-automation-final-line-variable-trigger",
    );

    // The text can end before its frame does, to leave room for an icon. What counts is the frame.
    board.pick_kind("evaluation");
    let frame = board
        .in_condition("condition")
        .locator(r#"xpath=ancestor::div[contains(@class,"flex-1")][1]"#);
    board.expect_flush(&frame, "edit-automation-condition-variable-trigger");
}
