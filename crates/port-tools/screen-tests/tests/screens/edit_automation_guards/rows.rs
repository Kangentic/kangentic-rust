//! An automation in the Column Manager: two lines, and its marks beside the name. And the tip on the head of a column, which counts them.
use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use super::editor::{Board, ENTER, EXIT, TURN_END};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};

impl Board {
    /// The board with these automations in Executing, and the Column Manager open there.
    #[track_caller]
    fn with_rows(rows: &Value) -> Self {
        let board = Self::open();
        board.seed("Executing", rows);
        board.open_column("Executing");
        board
    }

    /// The head of a column on the board.
    #[track_caller]
    fn head_of(&self, column: &str) -> Locator {
        self.page
            .locator(&format!("[data-swimlane-name=\"{column}\"]"))
            .get_by_test_id("swimlane-header")
    }

    /// The board reads the automations anew when the Column Manager opens. Nothing was changed there, so Cancel closes it at once.
    #[track_caller]
    fn read_anew(&self, column: &str) {
        self.open_column(column);
        self.manager()
            .get_by_role(&Role::named("button", "Cancel"))
            .click();
        self.manager().wait_detached(3_000);
    }
}

pub fn shows_and_saves_limits() {
    let board = Board::open();
    board.set_agent(Some("sonnet"));
    board.open_column("Executing");
    board.add(ENTER, "notify");
    board.name_it("Ping");
    board.add_condition("evaluation");
    board.part("condition").fill("CI is green");
    board.switch_of("frequency").click();
    let more = board.part("max-runs-increment");
    more.click();
    more.click();
    expect(&board.part("max-runs-value")).to_have_value("3");
    board.done();

    board.expect_mark("Ping", "condition", "Condition: only if CI is green.");
    board.expect_mark(
        "Ping",
        "frequency",
        "Frequency: at most 3 times until you move the task.",
    );
    expect(&board.count_in_mark("Ping")).to_have_text("3");
    board.expect_two_lines("Ping");

    board.save();
    let saved = board.saved("Executing", "Ping");
    assert_eq!(saved["condition"], "CI is green");
    assert_eq!(saved["max_runs"], 3);
}

pub fn three_groups() {
    let board = Board::with_rows(&json!([
        { "name": "Plain", "type": "run_script", "trigger": "enter", "config": { "script": "echo plain" } },
        {
            "name": "Hand off", "type": "move_to_column", "trigger": "turn_end", "config": { "targetColumn": "Testing" },
            "condition": "The review is clean", "max_runs": 3,
        },
        { "name": "Tell me", "type": "notify", "trigger": "exit", "config": { "title": "Done here" } },
    ]));
    let groups = board.manager().get_by_test_id("column-automation-group");
    expect(&groups).to_have_count(3);
    let triggers =
        groups.evaluate_all("(all) => all.map((one) => one.getAttribute('data-trigger'))");
    assert_eq!(triggers, json!([ENTER, TURN_END, EXIT]));
    expect(&groups.nth(0)).to_contain_text("On task enter");
    expect(&groups.nth(1)).to_contain_text("On agent turn end");
    expect(&groups.nth(2)).to_contain_text("On task exit");
    for trigger in [ENTER, TURN_END, EXIT] {
        let add = board.manager().locator(&format!(
            "[data-testid=\"column-automation-add\"][data-trigger=\"{trigger}\"]"
        ));
        expect(&add).to_be_visible();
    }

    // The marks are in the order in which the limits are asked, and their words are not in the row.
    expect(&groups.nth(1).get_by_test_id("column-automation-row")).to_have_count(1);
    expect(&board.row("Hand off")).to_have_attribute("data-trigger", "turn_end");
    board.expect_mark(
        "Hand off",
        "condition",
        "Condition: only if the review is clean.",
    );
    expect(
        &board
            .mark("Hand off", "condition")
            .locator("svg.lucide-funnel"),
    )
    .to_have_count(1);
    board.expect_mark(
        "Hand off",
        "frequency",
        "Frequency: at most 3 times until you move the task.",
    );
    expect(&board.count_in_mark("Hand off")).to_have_text("3");
    assert_eq!(
        board.marks("Hand off"),
        json!([
            "column-automation-condition-mark",
            "column-automation-frequency-mark"
        ])
    );
    board.expect_sentence("Hand off", "Moves the task to Testing");

    for (name, sentence) in [
        ("Plain", "Runs echo plain"),
        ("Tell me", r#"Notifies "Done here""#),
    ] {
        expect(&board.mark(name, "condition")).to_have_count(0);
        expect(&board.mark(name, "frequency")).to_have_count(0);
        board.expect_sentence(name, sentence);
    }
}

pub fn one_limit() {
    let board = Board::with_rows(&json!([
        {
            "name": "Only condition", "type": "notify", "trigger": "exit", "config": { "title": "a" },
            "condition": "CI is green.",
        },
        { "name": "Only once", "type": "notify", "trigger": "exit", "config": { "title": "b" }, "max_runs": 1 },
    ]));
    // A first word in capitals keeps them, and there is one full stop and not two.
    board.expect_mark(
        "Only condition",
        "condition",
        "Condition: only if CI is green.",
    );
    expect(&board.mark("Only condition", "frequency")).to_have_count(0);
    board.expect_sentence("Only condition", r#"Notifies "a""#);

    board.expect_mark(
        "Only once",
        "frequency",
        "Frequency: at most once until you move the task.",
    );
    expect(&board.count_in_mark("Only once")).to_have_text("1");
    expect(&board.mark("Only once", "condition")).to_have_count(0);
    board.expect_sentence("Only once", r#"Notifies "b""#);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Widths {
    is_name_cut: bool,
    condition: f64,
    condition_icon: f64,
    frequency_fits: bool,
    is_frequency_in_line: bool,
}

pub fn long_name() {
    let name = "Hand the task back to planning whenever the review finds anything the implementer can still fix";
    let board = Board::with_rows(&json!([{
        "name": name, "type": "move_to_column", "trigger": "turn_end", "config": { "targetColumn": "Testing" },
        "condition": "The review is clean", "max_runs": 3,
    }]));
    expect(&board.mark(name, "condition")).to_be_visible();
    // All in one look, because the window still grows as it opens.
    let widths = board.title_line(name).evaluate(
        "(line) => {
          const mark = (kind) => line.querySelector(`[data-testid=\"column-automation-${kind}-mark\"]`);
          const [condition, frequency] = [mark('condition'), mark('frequency')];
          const name = line.firstElementChild;
          return {
            isNameCut: name.scrollWidth > name.clientWidth,
            condition: condition.getBoundingClientRect().width,
            conditionIcon: condition.querySelector('svg').getBoundingClientRect().width,
            frequencyFits: frequency.scrollWidth <= frequency.clientWidth + 1,
            isFrequencyInLine: frequency.getBoundingClientRect().right <= line.getBoundingClientRect().right + 1,
          };
        }",
    );
    let widths: Widths = serde_json::from_value(widths).expect("the widths of a line");
    assert!(widths.is_name_cut);
    assert!(widths.condition >= widths.condition_icon - 1.0);
    assert!(widths.frequency_fits);
    assert!(widths.is_frequency_in_line);
    expect(&board.count_in_mark(name)).to_have_text("3");
}

pub fn delivery_mark() {
    let message = |name: &str, trigger: &str, message: &str, mode: &str| {
        json!({
            "name": name, "type": "send_message", "trigger": trigger, "config": { "message": message, "mode": mode },
        })
    };
    let board = Board::with_rows(&json!([
        message("Waits on enter", ENTER, "Review it", "deferred"),
        message("Waits on exit", EXIT, "Wrap up", "deferred"),
        message("Right away", ENTER, "Go", "immediate"),
        message("At turn end", TURN_END, "Summarize", "deferred"),
    ]));
    for name in ["Waits on enter", "Waits on exit"] {
        board.expect_mark(
            name,
            "delivery",
            "Delivery: waits for the current turn to end.",
        );
    }
    // To send at once is usual, and at the end of a turn there is nothing left to wait for.
    expect(&board.mark("Right away", "delivery")).to_have_count(0);
    expect(&board.mark("At turn end", "delivery")).to_have_count(0);

    board.expect_sentence("Waits on enter", r#"Sends "Review it""#);
    board.expect_sentence("Right away", r#"Sends "Go""#);
    board.expect_sentence("At turn end", r#"Sends "Summarize""#);
}

#[derive(Deserialize)]
struct Tones {
    icons: Vec<String>,
    marks: Vec<String>,
    count: String,
}

pub fn message_mark() {
    let board = Board::with_rows(&json!([
        {
            "name": "Back for revisions", "type": "move_to_column", "trigger": "turn_end",
            "config": { "targetColumn": "Planning", "message": "{{agentReply}}\nand the rest" },
            "condition": "The review found work the implementer can do", "max_runs": 3,
        },
        { "name": "Hand off", "type": "move_to_column", "trigger": "turn_end", "config": { "targetColumn": "" } },
    ]));
    assert_eq!(
        board.marks("Back for revisions"),
        json!([
            "column-automation-condition-mark",
            "column-automation-frequency-mark",
            "column-automation-message-mark"
        ])
    );
    // It has every line of the message, because the row says it nowhere else.
    board.expect_mark(
        "Back for revisions",
        "message",
        "Message: {{agentReply}}\nand the rest",
    );
    board.expect_sentence("Back for revisions", "Moves the task to Planning");
    expect(&board.mark("Hand off", "message")).to_have_count(0);
    board.expect_sentence("Hand off", "Moves the task to the next column");

    // The icons are asked too, because one of them could have a color of its own.
    let tones = board.title_line("Back for revisions").evaluate(
        "(line) => {
          const color = (element) => getComputedStyle(element).color;
          const marks = [...line.querySelectorAll('[role=\"img\"]')];
          return {
            icons: marks.map((mark) => color(mark.querySelector('svg'))),
            marks: marks.map(color),
            count: color(line.querySelector('[data-testid=\"column-automation-frequency-count\"]')),
          };
        }",
    );
    let tones: Tones = serde_json::from_value(tones).expect("the colors of a line");
    assert_eq!(tones.icons.len(), 3);
    let all: BTreeSet<&String> = tones
        .icons
        .iter()
        .chain(&tones.marks)
        .chain([&tones.count])
        .collect();
    assert_eq!(all.len(), 1);
}

pub fn long_value() {
    let message = "Review the latest changes against the plan, fix anything the tests or the type checker report, \
                   then summarize what you changed";
    let board = Board::with_rows(&json!([{
        "name": "Review on arrival", "type": "send_message", "trigger": "enter", "config": { "message": message },
    }]));
    let sentence = board.sentence("Review on arrival");
    let whole = format!("Sends \"{message}\"");
    expect(&sentence).to_have_text(&whole);
    sentence.hover();
    expect(&board.page.locator("[data-tooltip]")).to_have_text(&whole);
    // All of it is in the page, and the style cuts it off with three dots.
    let seen = sentence.evaluate(
        "(line) => ({
          overflows: line.scrollWidth > line.clientWidth,
          textOverflow: getComputedStyle(line).textOverflow,
        })",
    );
    assert_eq!(seen["overflows"], true);
    assert_eq!(seen["textOverflow"], "ellipsis");
}

pub fn several_lines() {
    let board = Board::with_rows(&json!([{
        "name": "Review on arrival", "type": "send_message", "trigger": "enter",
        "config": { "message": "Review the diff.\nThen run the tests\nand report back." },
        "condition": "The plan is approved\nand CI is green",
    }]));
    board.expect_sentence("Review on arrival", r#"Sends "Review the diff.""#);
    expect(&board.sentence("Review on arrival")).to_have_accessible_description(
        "Sends \"Review the diff.\nThen run the tests\nand report back.\"",
    );
    board.expect_mark(
        "Review on arrival",
        "condition",
        "Condition: only if the plan is approved\nand CI is green.",
    );
}

pub fn font_of_a_script() {
    let board = Board::with_rows(&json!([
        { "name": "Lint", "type": "run_script", "trigger": "enter", "config": { "script": "npm run lint" } },
        { "name": "Not yet", "type": "run_script", "trigger": "enter", "config": {} },
        { "name": "Tell me", "type": "notify", "trigger": "exit", "config": { "title": "Done here" } },
    ]));
    let font_of = |name: &str| {
        let font = board
            .sentence(name)
            .evaluate("(line) => getComputedStyle(line).fontFamily.toLowerCase()");
        font.as_str().expect("a font has a name").to_owned()
    };
    let script = font_of("Lint");
    let prose = font_of("Tell me");
    assert_ne!(script, prose);
    assert!(script.contains("mono"), "{script}");
    // That there is no script is no script.
    assert_eq!(font_of("Not yet"), prose);
    board.expect_sentence("Lint", "Runs npm run lint");
    board.expect_sentence("Not yet", "No script yet.");
}

pub fn tip_of_the_head() {
    let board = Board::open();
    board.seed(
        "Testing",
        &json!([{ "name": "Tell me", "type": "notify", "trigger": "turn_end", "config": { "title": "Turn ended" } }]),
    );
    board.read_anew("Testing");
    // It names only what is there.
    expect(&board.head_of("Testing"))
        .to_have_accessible_description(pattern("1 automation runs here: 1 at a turn end$", ""));
}

pub fn tip_with_all_counts() {
    let board = Board::open();
    board.seed(
        "Merge",
        &json!([
            { "name": "On the way in", "type": "notify", "trigger": "enter", "config": { "title": "in" } },
            { "name": "Each turn", "type": "notify", "trigger": "turn_end", "config": { "title": "turn" } },
            { "name": "On the way out", "type": "notify", "trigger": "exit", "config": { "title": "out" } },
        ]),
    );
    // To Do has no agent, so no turn ends there.
    board.seed(
        "To Do",
        &json!([{ "name": "Never fires", "type": "notify", "trigger": "turn_end", "config": { "title": "x" } }]),
    );
    board.read_anew("Merge");
    expect(&board.head_of("Merge")).to_have_accessible_description(pattern(
        "3 automations run here: 1 on enter, 1 at a turn end, 1 on exit",
        "",
    ));
    expect(&board.head_of("To Do"))
        .not()
        .to_have_accessible_description(pattern("run here|runs here", ""));
}
