//! The sections of the window: how they open and close, which triggers and types they offer, and their fields.
use serde_json::{Value, json};

use super::editor::{Board, ENTER, EXIT, TURN_END};
use crate::expect::{expect, poll};
use crate::locator::{Button, Click, Find, Locator, Role, pattern};

const TRANSPARENT: &str = "rgba(0, 0, 0, 0)";
/// A click on something that takes none.
const FORCED: Click = Click {
    button: Button::Left,
    count: 1,
    position: None,
    force: true,
};

pub fn switches_lock_them() {
    let board = Board::open();
    board.set_agent(Some("sonnet"));
    board.open_column("Executing");
    board.add(ENTER, "run_script");
    let action = board.section("action");
    let condition = board.section("condition");
    let switch = board.switch_of("condition");
    let lines = board.in_condition("condition-lines");

    expect(&action).to_have_attribute("data-open", "true");
    expect(&condition).to_have_attribute("data-open", "false");
    expect(&board.body_of("condition")).to_be_hidden();

    // A click on the head opens the section, and leaves its switch alone.
    board.unfold("condition");
    expect(&action).to_have_attribute("data-open", "false");
    expect(&switch).to_have_attribute("aria-checked", "false");
    expect(&board.in_condition("condition-empty")).to_have_text("Runs for every task.");

    // What is written there is still there after the switch was off. While it is off, the lines take no input, and Add condition does.
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "true");
    board.add_condition("evaluation");
    expect(&lines)
        .not()
        .to_have_attribute("inert", pattern(".*", ""));
    let field = board.in_condition("condition");
    field.fill("The review is clean");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "false");
    expect(&lines).to_have_attribute("inert", "");
    expect(&board.in_condition("add-condition")).to_be_enabled();
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "true");
    expect(&field).to_have_value("The review is clean");

    // While Frequency is off, all of it is dimmed, also the words beside the number.
    let switch = board.switch_of("frequency");
    let number = board.part("max-runs-value");
    let more = board.part("max-runs-increment");
    let label = board.part("max-runs-label");
    let expect_off = || {
        expect(&switch).to_have_attribute("aria-checked", "false");
        expect(&number).to_be_disabled();
        expect(&more).to_be_disabled();
        expect(&label).to_have_attribute("data-dimmed", "true");
    };
    board.unfold("frequency");
    expect_off();
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "true");
    expect(&number).to_be_enabled();
    expect(&more).to_be_enabled();
    expect(&label).to_have_attribute("data-dimmed", "false");
    expect(&number).to_have_value("1");
    more.click();
    expect(&number).to_have_value("2");
    switch.click();
    expect_off();
}

/// One computed style of an element.
#[track_caller]
fn style(element: &Locator, name: &str) -> Value {
    element.evaluate_with(
        "(element, name) => getComputedStyle(element).getPropertyValue(name)",
        name,
    )
}

#[track_caller]
fn fill_of(element: &Locator) -> Value {
    style(element, "background-color")
}

impl Board {
    /// Where the mouse is over nothing.
    #[track_caller]
    fn park_mouse(&self) {
        self.page.mouse_move(2.0, 2.0);
    }

    /// Brings the mouse over the upper part of an element, whatever lies on top of it.
    #[track_caller]
    fn point_at(&self, element: &Locator) {
        let area = element.bounding_box();
        self.page.mouse_move(
            area.x + area.width / 2.0,
            area.y + (area.height / 2.0).min(24.0),
        );
    }

    /// With the mouse over `place` the element gets another fill, and keeps its border.
    #[track_caller]
    fn expect_lift(&self, element: &Locator, place: &Locator) {
        self.park_mouse();
        let fill = fill_of(element);
        let border = style(element, "border-top-color");
        self.point_at(place);
        poll(|| fill_of(element)).until(|now| *now != fill);
        assert_eq!(style(element, "border-top-color"), border);
    }

    /// A click on the switch of a closed section changes it, and does not open the section.
    #[track_caller]
    fn expect_switch_without_opening(&self, name: &str) {
        let section = self.section(name);
        let switch = self.switch_of(name);
        expect(&section).to_have_attribute("data-open", "false");
        let was_on = switch.get_attribute("aria-checked").as_deref() == Some("true");
        switch.click();
        expect(&switch).to_have_attribute("aria-checked", (!was_on).to_string());
        expect(&section).to_have_attribute("data-open", "false");
    }
}

pub fn open_close_and_hover() {
    let board = Board::open();
    board.seed(
        "Executing",
        &json!([{
            "name": "Ship it", "type": "move_to_column", "trigger": "turn_end", "final_line": "Done", "max_runs": 1,
        }]),
    );
    board.open_column("Executing");
    board.row("Ship it").click();
    expect(&board.editor()).to_be_visible();
    let [condition, action, frequency] =
        ["condition", "action", "frequency"].map(|name| board.section(name));
    let sections = r#"section[data-testid^="edit-automation-card-"]"#;

    // In the order in which one says the rule.
    let order = board
        .editor()
        .locator(sections)
        .evaluate_all("(all) => all.map((one) => one.getAttribute('data-testid'))");
    assert_eq!(
        order,
        json!([
            "edit-automation-card-trigger",
            "edit-automation-card-condition",
            "edit-automation-card-action",
            "edit-automation-card-frequency",
        ])
    );
    expect(&action).to_have_attribute("data-open", "true");

    // Under the mouse a closed section gets its fill from border to border, and not a box inside of it.
    board.park_mouse();
    poll(|| fill_of(&frequency)).to_be(TRANSPARENT);
    board.point_at(&frequency);
    poll(|| fill_of(&frequency)).until(|fill| *fill != TRANSPARENT);
    let inside = frequency.locator(":scope > div:first-child > div");
    assert_eq!(fill_of(&inside), TRANSPARENT);

    // Of the open one only the head gets it, with a hand, and a click there closes the section.
    let header = board.header_of("action");
    let header_row = board.part("card-action-header-row");
    board.park_mouse();
    // To read the style starts what the mouse has set off. With no animation left the color is the last one.
    let moving = || {
        header_row.evaluate(
            "(row) => { void getComputedStyle(row).backgroundColor; return row.getAnimations().length; }",
        )
    };
    poll(moving).to_be(0);
    let fill = fill_of(&header_row);
    board.point_at(&header);
    poll(|| fill_of(&header_row)).until(|now| *now != fill);
    assert_eq!(style(&header, "cursor"), "pointer");
    assert_eq!(fill_of(&action), TRANSPARENT);
    // A click in the body closes nothing.
    board.body_of("action").click_with(Click {
        position: Some((6.0, 6.0)),
        ..Click::default()
    });
    expect(&action).to_have_attribute("data-open", "true");
    header.click();
    expect(&action).to_have_attribute("data-open", "false");
    let open = board
        .editor()
        .locator(&format!("{sections}[data-open=\"true\"]"));
    expect(&open).to_have_count(0);
    board.unfold("action");
    expect(&action).to_have_attribute("data-open", "true");

    // One section that opens closes the other, whose body stays in the page.
    board.unfold("frequency");
    let body = board.body_of("action");
    poll(|| style(&body, "visibility")).to_be("hidden");
    expect(&board.body_of("frequency")).to_be_visible();
    expect(&body).to_be_attached();

    board.expect_switch_without_opening("condition");
    // Action closes Frequency, whose switch then is on a closed section.
    board.unfold("action");
    board.expect_switch_without_opening("frequency");

    // A click on the edge of a closed section, beside its head, opens it.
    expect(&condition).to_have_attribute("data-open", "false");
    let edge = condition.bounding_box().x + 4.0;
    let header = board.header_of("condition").bounding_box();
    assert!(edge < header.x);
    board.page.mouse_click(edge, header.y + header.height / 2.0);
    expect(&condition).to_have_attribute("data-open", "true");

    // A body can be seen while it slides shut, so a click can still land in it. That one does not open the section again. The click
    // goes straight to a closed body, so that it does not depend on the time.
    expect(&frequency).to_have_attribute("data-open", "false");
    frequency
        .locator(r#"[data-testid="edit-automation-card-frequency-body"] > div"#)
        .evaluate("(body) => { body.click(); }");
    expect(&condition).to_have_attribute("data-open", "true");
    expect(&frequency).to_have_attribute("data-open", "false");

    // In the Column Manager a row and a switch get another fill too.
    board.part("cancel").click();
    expect(&board.editor()).to_be_hidden();
    board.expect_lift(&board.row("Ship it"), &board.sentence("Ship it"));
    board.expect_lift(&board.agent_switch(), &board.agent_switch());
}

/// The window of a new automation, whose Maximum runs was brought to 3 with clicks. So 3 is taken over, and nothing is typed.
#[track_caller]
fn at_three_runs() -> (Board, Locator) {
    let board = Board::open_on("Executing");
    board.add(ENTER, "notify");
    board.name_it("Ping");
    board.switch_of("frequency").click();
    let more = board.part("max-runs-increment");
    more.click();
    more.click();
    let number = board.part("max-runs-value");
    expect(&number).to_have_value("3");
    (board, number)
}

/// Types 7 over the 3, presses an arrow, and leaves the field. The arrow goes on from the 7, and nothing brings the 7 back.
#[track_caller]
fn step_from_seven(number: &Locator, key: &str, wanted: &str) {
    number.fill("7");
    expect(number).to_have_value("7");
    number.press(key);
    expect(number).to_have_value(wanted);
    // From here on the field shows what was taken over, and not what was typed.
    number.blur();
    expect(number).to_have_value(wanted);
}

pub fn arrow_up_from_typed() {
    let (board, number) = at_three_runs();
    step_from_seven(&number, "ArrowUp", "8");
    board.done();
    expect(&board.mark("Ping", "frequency")).to_have_attribute(
        "aria-label",
        "Frequency: at most 8 times until you move the task.",
    );
}

pub fn arrow_down_from_typed() {
    let (_board, number) = at_three_runs();
    step_from_seven(&number, "ArrowDown", "6");
}

pub fn arrows_from_committed() {
    let (_board, number) = at_three_runs();
    number.press("ArrowUp");
    expect(&number).to_have_value("4");
    number.press("ArrowDown");
    expect(&number).to_have_value("3");
    number.blur();
    expect(&number).to_have_value("3");
}

pub fn move_runs_at_turn_end_only() {
    let board = Board::open_on("Executing");
    board.add(TURN_END, "move_to_column");
    board.unfold("trigger");
    let [enter, turn_end, exit] = [ENTER, TURN_END, EXIT].map(|name| board.trigger_option(name));
    expect(&turn_end).to_have_attribute("aria-checked", "true");
    expect(&turn_end).to_be_enabled();
    for refused in [&enter, &exit] {
        expect(refused).to_be_disabled();
        expect(refused).to_have_accessible_description("Move to column runs only at a turn end.");
    }

    enter.click_with(FORCED);
    expect(&turn_end).to_have_attribute("aria-checked", "true");
    expect(&enter).to_have_attribute("aria-checked", "false");
}

pub fn switching_to_move() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "run_script");
    let [enter, turn_end, exit] = [ENTER, TURN_END, EXIT].map(|name| board.trigger_option(name));
    board.unfold("trigger");
    expect(&enter).to_have_attribute("aria-checked", "true");
    expect(&enter).to_be_enabled();

    board.unfold("action");
    board.pick_type("move_to_column");
    // The closed section says when it runs now.
    expect(&board.part("card-trigger-description")).to_have_text("On agent turn end");
    board.unfold("trigger");
    expect(&turn_end).to_have_attribute("aria-checked", "true");
    expect(&enter).to_be_disabled();
    expect(&exit).to_be_disabled();
}

impl Board {
    /// The list of types has the two that need no agent, and not Move to column.
    #[track_caller]
    fn expect_no_move_in_types(&self) {
        let options = self.open_types();
        expect(&self.type_option("run_script")).to_be_visible();
        expect(&self.type_option("notify")).to_be_visible();
        expect(&self.type_option("move_to_column")).to_have_count(0);
        self.close_types(&options);
    }
}

pub fn types_of_to_do() {
    let board = Board::open_on("To Do");
    board.add(EXIT, "notify");
    board.expect_no_move_in_types();
}

pub fn types_without_an_agent() {
    let board = Board::open_on("Testing");
    board.agent_switch().click();
    board.add(EXIT, "run_script");
    board.expect_no_move_in_types();
}

pub fn turn_end_that_never_comes() {
    let board = Board::open();
    board.seed(
        "Testing",
        &json!([{ "name": "Tell me", "type": "notify", "trigger": "turn_end", "config": { "title": "Turn ended" } }]),
    );
    board.open_column("Testing");
    // From now on the column starts no agent, so no turn ends there.
    board.agent_switch().click();
    board.edit("Tell me");
    let enter = board.trigger_option(ENTER);
    let turn_end = board.trigger_option(TURN_END);
    board.unfold("trigger");
    expect(&turn_end).to_have_attribute("aria-checked", "true");
    expect(&turn_end).to_be_disabled();

    // Its own type is still in the list.
    board.unfold("action");
    let options = board.open_types();
    expect(&board.type_option("notify")).to_be_visible();
    expect(&board.type_option("move_to_column")).to_have_count(0);
    board.type_option("run_script").click();
    expect(&options).to_have_count(0);

    // A script may run at the end of a turn, but here none ends. So it gets the first trigger that comes.
    expect(&board.part("type")).to_have_attribute("data-value", "run_script");
    board.unfold("trigger");
    expect(&enter).to_have_attribute("aria-checked", "true");
    expect(&turn_end).to_have_attribute("aria-checked", "false");
}

pub fn delivery_at_turn_end() {
    let board = Board::open();
    board.seed(
        "Executing",
        &json!([{
            "name": "Summarize", "type": "send_message", "trigger": "turn_end",
            "config": { "message": "Summarize", "mode": "deferred" },
        }]),
    );
    board.open_column("Executing");
    board.edit("Summarize");
    let reason = "At a turn end the turn is over, so it sends at once.";
    let editor = board.editor();
    let options = ["immediate", "deferred"]
        .map(|mode| editor.get_by_test_id(&format!("auto-command-mode-{mode}")));
    let [immediate, deferred] = &options;

    // It is still there, and shows what is stored.
    let row = board
        .section("action")
        .get_by_test_id("automation-config-mode-row");
    expect(&row).to_be_visible();
    expect(deferred).to_have_attribute("aria-checked", "true");
    for option in &options {
        expect(option).to_be_disabled();
        expect(option).to_have_accessible_description(reason);
    }
    immediate.click_with(FORCED);
    expect(deferred).to_have_attribute("aria-checked", "true");

    // On enter it can be chosen.
    board.set_trigger(ENTER);
    board.unfold("action");
    for option in &options {
        expect(option).to_be_enabled();
        expect(option).not().to_have_accessible_description(reason);
    }
    // Back at the end of a turn, Done keeps what was stored. The new name gives Save something to write.
    board.set_trigger(TURN_END);
    board.unfold("action");
    expect(immediate).to_be_disabled();
    board.name_it("Summarize the turn");
    board.done();
    board.save();
    let saved = board.saved("Executing", "Summarize the turn");
    assert_eq!(saved["trigger"], "turn_end");
    assert_eq!(saved["config"]["mode"], "deferred");
}

pub fn action_of_send_message() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "send_message");
    let action = board.section("action");
    // The icon is that of the type.
    let icon = action.locator("svg[data-icon]");
    expect(&icon).to_have_attribute("data-icon", "message-square");

    for label in ["Type", "Message", "Delivery"] {
        let about = action.get_by_role(&Role::exactly("button", format!("About {label}")));
        expect(&about).to_be_visible();
        expect(&about).to_have_accessible_description(pattern(r"\S", ""));
    }

    // Delivery and its choice are side by side.
    let delivery = action.get_by_test_id("automation-config-mode-row");
    expect(&delivery.get_by_text_exactly("Delivery")).to_be_visible();
    expect(&delivery.get_by_test_id("automation-config-mode")).to_be_visible();
    assert_eq!(style(&delivery, "flex-direction"), "row");

    // To run at once is to press Enter, so it has the sign of that key. The bolt is the sign of the triggers.
    let immediate = delivery.get_by_test_id("auto-command-mode-immediate");
    let deferred = delivery.get_by_test_id("auto-command-mode-deferred");
    expect(&immediate.locator("svg.lucide-corner-down-left")).to_have_count(1);
    expect(&immediate.locator("svg.lucide-zap")).to_have_count(0);
    expect(&deferred.locator("svg.lucide-clock")).to_have_count(1);
    expect(&immediate).to_be_enabled();

    // The message begins with one line and grows with its text.
    let message = action.get_by_test_id("automation-config-message");
    expect(&message).to_have_attribute("rows", "1");
    let height = || {
        let height = message.evaluate("(field) => field.clientHeight");
        height.as_f64().expect("a height is a number")
    };
    let before = height();
    message.fill("First line\nSecond line\nThird line\nFourth line");
    poll(height).until(|now| *now > before);

    // A script has a fixed height.
    board.pick_type("run_script");
    expect(&icon).to_have_attribute("data-icon", "square-terminal");
    expect(&action.get_by_test_id("automation-config-script")).to_have_attribute("rows", "3");

    board.pick_type("move_to_column");
    expect(&icon).to_have_attribute("data-icon", "square-arrow-right");
}

pub fn name_is_selected() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "run_script");
    let name = board.part("name");
    expect(&name).to_be_focused();
    poll(|| {
        name.evaluate(
            "({ value, selectionStart, selectionEnd }) => (
              value.length > 0 && selectionStart === 0 && selectionEnd === value.length
            )",
        )
    })
    .to_be(true);
    board.page.type_text("Reviewed");
    expect(&name).to_have_value("Reviewed");
}
