//! The Condition section: a line that an agent judges (Evaluation), and lines that compare the last line of a message with patterns
//! (Reply for the agent's, Prompt for the user's).
use serde_json::{Value, json};

use super::editor::{Board, ENTER, EXIT, TURN_END};
use crate::expect::expect;
use crate::locator::{Find, pattern};

pub fn without_an_agent() {
    let board = Board::open_on("Executing");
    board.add(ENTER, "run_script");
    // Not every condition needs an agent, so the switch can be used without one.
    board.unfold("condition");
    let switch = board.switch_of("condition");
    expect(&switch).to_be_enabled();
    expect(&switch).to_have_attribute("aria-checked", "false");

    // Evaluation can be added, and says what it needs in the place of its field.
    board.add_condition("evaluation");
    expect(&switch).to_have_attribute("aria-checked", "true");
    let setup = board.in_condition("condition-setup");
    expect(&setup).to_be_visible();
    expect(&setup.get_by_test_id("edit-automation-condition-setup-text"))
        .to_have_text("Needs an Automation agent.");
    let button = setup.get_by_test_id("edit-automation-open-settings");
    expect(&button).to_have_text("Set up");
    expect(&button.locator("svg")).to_have_count(1);
    expect(&board.in_condition("condition")).to_have_count(0);
    expect(&board.in_condition("condition-variable-trigger")).to_have_count(0);

    // Nothing was written, so there is no condition.
    board.name_it("Lint on arrival");
    board.done();
    expect(&board.mark("Lint on arrival", "condition")).to_have_count(0);
}

/// The agent would know a model by itself, and still one has to be chosen. A field here would be one that never does anything.
pub fn agent_without_a_model() {
    let board = Board::open();
    board.set_agent(None);
    board.open_column("Executing");
    board.add(ENTER, "run_script");
    board.add_condition("evaluation");
    expect(&board.in_condition("condition-setup")).to_be_visible();
    expect(&board.switch_of("condition")).to_be_enabled();
    expect(&board.in_condition("condition")).to_have_count(0);
}

pub fn with_an_agent() {
    let board = Board::open();
    board.set_agent(Some("sonnet"));
    board.open_column("Executing");
    board.add(ENTER, "run_script");
    board.add_condition("evaluation");
    expect(&board.in_condition("condition-setup")).to_have_count(0);
    expect(&board.in_condition("open-settings")).to_have_count(0);
    let switch = board.switch_of("condition");
    expect(&switch).to_be_enabled();
    expect(&switch).to_have_attribute("aria-checked", "true");
    let field = board.in_condition("condition");
    expect(&field).to_be_visible();
    expect(&board.in_condition("condition-variable-trigger")).to_be_visible();
    expect(&field).to_be_enabled();
}

pub fn text_match_at_turn_end_only() {
    let board = Board::open();
    board.set_agent(Some("sonnet"));
    board.open_column("Executing");
    board.add(TURN_END, "notify");
    board.unfold_condition_menu();
    let menu = board.condition_menu();
    for group in ["Task", "Text match", "Agent"] {
        expect(&menu.get_by_text_exactly(group)).to_be_visible();
    }
    for kind in ["priority", "labels", "reply", "prompt", "evaluation"] {
        expect(&board.menu_item(kind)).to_be_visible();
    }
    board.menu_item("reply").click();
    expect(&menu).to_have_count(0);

    // With another trigger the line stays, and says why it does nothing.
    let unavailable = board.line("reply-unavailable");
    expect(&unavailable).to_have_count(0);
    for trigger in [ENTER, EXIT] {
        board.set_trigger(trigger);
        board.unfold("condition");
        expect(&unavailable).to_have_text("Turn end only");
    }
    board.set_trigger(TURN_END);
    board.unfold("condition");
    expect(&unavailable).to_have_count(0);
}

pub fn prompt_and_reply_share_a_field() {
    let board = Board::open_on("Executing");
    board.add(TURN_END, "notify");
    board.name_it("Sign-off ping");
    let pattern = board.in_condition("final-line-line");
    board.add_condition("reply");
    pattern.fill("*signed off*");

    // One is there in place of the other, with the same patterns.
    board.line("reply-remove").click();
    board.add_condition("prompt");
    expect(&pattern).to_have_value("*signed off*");
    pattern.fill("");
    expect(&pattern).to_have_attribute("placeholder", "Signed off");
    pattern.fill("*signed off*");
    board.done();
    board.expect_mark(
        "Sign-off ping",
        "condition",
        r#"Condition: only if your message reads "*signed off*"."#,
    );

    board.save();
    let saved = board.saved("Executing", "Sign-off ping");
    assert_eq!(saved["final_line"], "*signed off*");
    assert_eq!(saved["text_match_source"], "user");
}

pub fn reply_beside_an_evaluation() {
    let board = Board::open_on("Executing");
    board.add(TURN_END, "notify");
    board.name_it("Ready ping");
    let pattern = board.in_condition("final-line-line");
    let setup = board.in_condition("condition-setup");
    board.add_condition("reply");
    expect(&pattern).to_be_visible();
    expect(&pattern).to_have_attribute("placeholder", "Ready for review");
    expect(&setup).to_have_count(0);
    pattern.fill("Ready for *");

    board.add_condition("evaluation");
    expect(&setup).to_be_visible();
    expect(&pattern).to_have_value("Ready for *");
    board.done();
    board.expect_mark(
        "Ready ping",
        "condition",
        r#"Condition: only if the last line reads "Ready for *"."#,
    );

    board.save();
    let saved = board.saved("Executing", "Ready ping");
    assert_eq!(saved["final_line"], "Ready for *");
    assert_eq!(saved.get("condition"), Some(&Value::Null));
}

pub fn reply_waits_for_a_turn_end() {
    let board = Board::open();
    board.seed(
        "Executing",
        &json!([{
            "name": "Verdict ping", "type": "notify", "trigger": "turn_end", "config": { "title": "Ready" },
            "final_line": "Verdict: Ready",
        }]),
    );
    board.open_column("Executing");
    board.expect_mark(
        "Verdict ping",
        "condition",
        r#"Condition: only if the last line reads "Verdict: Ready"."#,
    );
    board.edit("Verdict ping");
    let pattern = board.in_condition("final-line-line");
    let unavailable = board.line("reply-unavailable");
    board.unfold("condition");
    expect(&board.line("reply")).to_be_visible();
    expect(&board.switch_of("condition")).to_have_attribute("aria-checked", "true");
    expect(&pattern).to_have_value("Verdict: Ready");

    board.set_trigger(ENTER);
    board.unfold("condition");
    expect(&unavailable).to_have_text("Turn end only");
    expect(&pattern).to_have_value("Verdict: Ready");

    board.set_trigger(TURN_END);
    board.unfold("condition");
    expect(&unavailable).to_have_count(0);
    expect(&pattern).to_have_value("Verdict: Ready");

    // Only Done lets go of the line.
    board.set_trigger(ENTER);
    board.done();
    expect(&board.mark("Verdict ping", "condition")).to_have_count(0);
    board.save();
    let saved = board.saved("Executing", "Verdict ping");
    assert_eq!(saved["trigger"], "enter");
    assert_eq!(saved.get("final_line"), Some(&Value::Null));
    assert_eq!(saved.get("condition"), Some(&Value::Null));
}

pub fn patterns_as_in_a_text_editor() {
    let board = Board::open_on("Executing");
    let page = &board.page;
    board.add(TURN_END, "notify");
    board.name_it("Apply findings");
    board.add_condition("reply");
    let lines = board.in_condition("final-line-line");
    expect(&lines).to_have_count(1);
    lines.nth(0).fill("!Design: waiting on you");

    // Enter at the end makes a line below, with the cursor in it. Only a single empty line has an example in it.
    page.press("Enter");
    expect(&lines).to_have_count(2);
    expect(&lines.nth(1)).to_be_focused();
    expect(&lines.nth(1))
        .not()
        .to_have_attribute("placeholder", pattern(".+", ""));
    page.type_text("!Design: shelved");

    // Enter inside a line makes two of it, and Backspace at its start one again.
    page.press("Home");
    page.press("Enter");
    expect(&lines).to_have_count(3);
    expect(&lines.nth(1)).to_have_value("");
    expect(&lines.nth(2)).to_have_value("!Design: shelved");
    expect(&lines.nth(2)).to_be_focused();
    page.press("Backspace");
    expect(&lines).to_have_count(2);
    expect(&lines.nth(1)).to_have_value("!Design: shelved");

    // A text of several lines becomes several lines, also the empty one. Done drops that.
    page.press("End");
    page.press("Enter");
    lines.nth(2).evaluate(
        r"(input) => {
          const data = new DataTransfer();
          data.setData('text/plain', '\nDone');
          input.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
        }",
    );
    expect(&lines).to_have_count(4);
    expect(&lines.nth(3)).to_have_value("Done");

    // Backspace takes an empty line away. The arrows go from line to line.
    lines.nth(3).fill("");
    page.press("Backspace");
    expect(&lines).to_have_count(3);
    lines.nth(2).focus();
    page.press("ArrowUp");
    expect(&lines.nth(1)).to_be_focused();

    board.done();
    board.expect_mark(
        "Apply findings",
        "condition",
        r#"Condition: only if the last line reads neither "Design: waiting on you" nor "Design: shelved"."#,
    );
    board.save();
    let saved = board.saved("Executing", "Apply findings");
    assert_eq!(
        saved["final_line"],
        "!Design: waiting on you\n!Design: shelved"
    );
}

pub fn last_line_stays() {
    let board = Board::open_on("Executing");
    board.add(TURN_END, "notify");
    board.add_condition("reply");
    let lines = board.in_condition("final-line-line");
    lines.nth(0).focus();
    board.page.press("Backspace");
    expect(&lines).to_have_count(1);
    expect(&lines.nth(0)).to_be_focused();
}

pub fn tip_about_patterns() {
    let board = Board::open_on("Executing");
    let page = &board.page;
    board.add(TURN_END, "notify");
    board.add_condition("reply");
    let info = board.in_condition("patterns-info");
    let tip = page.get_by_test_id("edit-automation-patterns-tip");
    expect(&info).to_have_attribute("aria-label", "Patterns");
    expect(&tip).to_have_count(0);

    info.hover();
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("role", "tooltip");
    expect(&tip)
        .to_contain_text("Read once each time the agent ends its turn, from its final message.");
    expect(&tip.get_by_test_id("edit-automation-patterns-rules")).to_contain_text("One per line.");
    for example in ["Ready for *", "!Ready for review", "Done"] {
        expect(&tip.locator("code").having_text(example).first()).to_be_visible();
    }
    // No line of it is broken, and none is cut off.
    let layout = tip.locator(r#"[data-tooltip-part="body"]"#).evaluate(
        "(body) => ({
          whiteSpace: getComputedStyle(body.firstElementChild).whiteSpace,
          clipped: body.scrollWidth > body.clientWidth + 1,
        })",
    );
    assert_eq!(layout, json!({ "whiteSpace": "nowrap", "clipped": false }));
    board.part("name").hover();
    expect(&tip).to_have_count(0);

    // The focus opens it only when Tab brought it there. So Tab goes away from the button and comes back.
    info.focus();
    page.press("Shift+Tab");
    expect(&info).not().to_be_focused();
    page.press("Tab");
    expect(&info).to_be_focused();
    expect(&tip).to_be_visible();
    info.blur();
    expect(&tip).to_have_count(0);
}
