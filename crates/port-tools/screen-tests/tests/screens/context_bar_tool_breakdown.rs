//! The number of tool calls in the bar of the terminal panel is a button. It opens a table with a row for each tool.
//!
//! The rows and the tokens of their results come from the core in two answers, and both are asked for again when the number changes.
use serde::Deserialize;
use serde_json::{Value, json};

use super::context_bar_popover::leave_room_above;
use crate::app::settle_frames;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, SESSION};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "ContextBar tool-call breakdown popover > clicking the tool-calls trigger mounts the popover",
        opens,
    ),
    (
        "ContextBar tool-call breakdown popover > the tool-calls trigger reads its count in its accessible name",
        count_in_the_name,
    ),
    (
        "ContextBar tool-call breakdown popover > empty state: mock returns [] and popover shows \"No tool calls yet\"",
        without_calls,
    ),
    (
        "ContextBar tool-call breakdown popover > populated state: overridden mock returns rows and ByToolTable renders them",
        with_calls,
    ),
    (
        "ContextBar tool-call breakdown popover > Escape closes the popover",
        closes_by_escape,
    ),
    (
        "ContextBar tool-call breakdown popover > clicking outside closes the popover",
        closes_by_a_click_outside,
    ),
    (
        "ContextBar tool-call breakdown popover > second click on the trigger (while open) toggles the popover closed",
        closes_by_its_button,
    ),
    (
        "ContextBar tool-call breakdown popover > rows that arrive after open keep the popover above its trigger and inside the window",
        late_rows,
    ),
    (
        "ContextBar tool-call breakdown popover > populated popover lists tools by call count, most first",
        most_calls_first,
    ),
    (
        "ContextBar tool-call breakdown popover > result tokens fetched separately fill a Tokens column",
        column_of_tokens,
    ),
    (
        "ContextBar tool-call breakdown popover > a resumed session shows its earlier runs before any new call, then the Tokens total",
        resumed_session,
    ),
    (
        "ContextBar tool-call breakdown popover > a sort on a column that a refetch removes falls back to Calls, most first",
        sorted_column_goes,
    ),
    (
        "ContextBar tool-call breakdown popover > a refetch whose result-token read resolves null keeps the Tokens column and its estimates",
        no_new_tokens,
    ),
    (
        "ContextBar tool-call breakdown popover > a refetch whose result-token read rejects keeps the Tokens column and its estimates",
        new_tokens_fail,
    ),
    (
        "ContextBar tool-call breakdown popover > getToolBreakdown is not called when popover is closed",
        asks_nothing_while_closed,
    ),
    (
        "ContextBar tool-call popover in a short window > caps itself to the room above the trigger and scrolls inside",
        short_window,
    ),
    (
        "ContextBar tool-call popover right-aligned to its trigger > keeps its trailing edge on the trigger when the table arrives and widens it",
        grows_to_the_left,
    ),
    (
        "ContextBar tool-call popover right-aligned to its trigger > publishes the room to the left of its trigger as --popover-available-width",
        room_to_the_left,
    ),
    (
        "ContextBar tool-call popover when the bar moves to another session > does not merge the previous session's result tokens onto the new session's rows",
        another_session,
    ),
]);

const WAIT: u64 = 3_000;
/// Pixels that rounding may take, which is not the same on each system.
const ROUNDING: f64 = 2.0;
/// In a window this wide what stands left of the button is folded away, and the button is still right of the middle. There the table
/// keeps its right edge on the button.
const NARROW: u32 = 900;

struct Bar {
    page: Page,
    button: Locator,
    popover: Locator,
    table: Locator,
}

/// What the core says of one tool.
fn tool(name: &str, calls: usize, milliseconds: usize) -> Value {
    json!({
        "toolName": name, "callCount": calls, "totalDurationMs": milliseconds, "interruptedCount": 0,
    })
}

/// This many tools, each with one call less than the one before.
fn tools(count: usize) -> Value {
    (0..count)
        .map(|index| tool(&format!("Tool{index:02}"), 100 - index, 1_000 * (index + 1)))
        .collect()
}

impl Bar {
    /// The core knows of no call yet, and the agent has said nothing, so there is no button.
    #[track_caller]
    fn open() -> Self {
        let page = OneAgent::default().launch();
        Self {
            button: page.get_by_test_id("context-bar-tool-calls-trigger"),
            popover: page.get_by_test_id("context-bar-tool-breakdown-popover"),
            table: page.get_by_test_id("session-summary-by-tool"),
            page,
        }
    }

    /// And the table does not open by itself.
    #[track_caller]
    fn closed() -> Self {
        let bar = Self::open();
        expect(&bar.popover).to_have_count(0);
        bar
    }

    /// The agent says how many calls it has made.
    #[track_caller]
    fn say(&self, calls: u32) {
        self.say_for(SESSION, calls);
    }

    #[track_caller]
    fn say_for(&self, session: &str, calls: u32) {
        let usage = json!({
            "toolCallCount": calls,
            "model": { "id": "sonnet", "displayName": "Claude Sonnet" },
            "contextWindow": {
                "usedPercentage": 20,
                "usedTokens": 40_000,
                "cacheTokens": 5_000,
                "totalInputTokens": 50_000,
                "totalOutputTokens": 10_000,
                "contextWindowSize": 200_000,
            },
            "cost": { "totalCostUsd": 0.05, "totalDurationMs": 3_000 },
        });
        self.page.evaluate_with(
            "([session, usage]) => { window.__zustandStores.session.getState().updateUsage(session, usage); }",
            json!([session, usage]),
        );
    }

    /// What the core answers from now on. `tokens` has a number for each tool, or is null when nobody can read them, or `"reject"`
    /// when the reading fails.
    #[track_caller]
    fn answer(&self, rows: &Value, tokens: &Value) {
        self.page.evaluate_with(
            "([rows, tokens]) => {
              window.__tokenReads = 0;
              const sessions = window.electronAPI.sessions;
              sessions.getToolBreakdown = async () => rows;
              sessions.getToolResultTokens = async () => {
                window.__tokenReads += 1;
                if (tokens === 'reject') throw new Error('transcript unreadable');
                return tokens;
              };
            }",
            [rows, tokens],
        );
    }

    /// The rows come when the table is open already, as from a real core.
    #[track_caller]
    fn answer_late(&self, rows: &Value) {
        self.page.evaluate_with(
            "(rows) => {
              window.electronAPI.sessions.getToolBreakdown = () => (
                new Promise((resolve) => setTimeout(() => resolve(rows), 300))
              );
            }",
            rows,
        );
    }

    #[track_caller]
    fn click(&self) {
        expect(&self.button).to_be_visible();
        self.button.click();
    }

    #[track_caller]
    fn click_and_wait(&self) {
        self.click();
        self.popover.wait_visible(WAIT);
    }

    /// The row of a tool.
    fn row(&self, tool: &str) -> Locator {
        self.table.locator("tbody tr").having_text(tool)
    }

    /// The names of the tools, from top to bottom.
    fn names(&self) -> Locator {
        self.table.locator("tbody tr td:first-child")
    }

    /// The button in the head of a column that sorts by it.
    fn sorts_by(&self, column: &str) -> Locator {
        self.page.get_by_test_id(&format!("by-tool-sort-{column}"))
    }

    fn head_of(&self, column: &str) -> Locator {
        self.table.locator("th").having(&self.sorts_by(column))
    }

    #[track_caller]
    fn expect_above_the_button(&self) {
        let place = || {
            self.page.evaluate_with(
                r#"(rounding) => {
                  const popover = document.querySelector('[data-testid="context-bar-tool-breakdown-popover"]');
                  const button = document.querySelector('[data-testid="context-bar-tool-calls-trigger"]');
                  if (!popover || !button) return null;
                  const area = popover.getBoundingClientRect();
                  return {
                    isAboveButton: area.bottom <= button.getBoundingClientRect().top + rounding,
                    isBelowTop: area.top >= -rounding,
                    isAboveBottom: area.bottom <= innerHeight + rounding,
                  };
                }"#,
                ROUNDING,
            )
        };
        // It grows as it opens, so its place is right only after that.
        poll(place).timeout(WAIT).to_be(json!({
            "isAboveButton": true, "isBelowTop": true, "isAboveBottom": true,
        }));
    }

    #[track_caller]
    fn make_narrow(&self) {
        self.page.set_viewport_size(NARROW, 1080);
    }

    /// The table takes its place from where the button is at the click, so the button has to stand still before.
    #[track_caller]
    fn expect_button_at_rest_right_of_the_middle(&self) {
        expect(&self.button).to_be_visible();
        let mut before = None;
        poll(|| {
            let area = self.button.try_bounding_box();
            let left = area.as_ref().map(|area| area.x);
            let is_at_rest = left == before;
            before = left;
            is_at_rest && area.is_some_and(|area| area.middle().0 > f64::from(NARROW) / 2.0)
        })
        .pauses(&[100])
        .to_be(true);
    }
}

fn opens() {
    let bar = Bar::closed();
    bar.say(42);
    bar.click_and_wait();
    expect(&bar.popover).to_be_visible();
}

/// The name of the button takes the place of its text for a screen reader, so the number has to be in it.
fn count_in_the_name() {
    let bar = Bar::closed();
    bar.say(42);
    expect(&bar.button).to_be_visible();
    expect(&bar.button).to_have_accessible_name("Tool calls: 42");
}

fn without_calls() {
    let bar = Bar::closed();
    bar.say(42);
    bar.click_and_wait();
    expect(&bar.popover).to_contain_text("No tool calls yet");
    expect(&bar.table).to_have_count(0);
}

fn with_calls() {
    let bar = Bar::closed();
    let mut bash = tool("Bash", 12, 6_000);
    bash["interruptedCount"] = json!(1);
    let rows = json!([bash, tool("Read", 8, 800), tool("Edit", 5, 1_200)]);
    bar.answer(&rows, &Value::Null);
    bar.say(42);
    bar.click_and_wait();
    expect(&bar.table).timeout(WAIT).to_be_visible();
    expect(&bar.table).to_contain_text("Bash");
    expect(&bar.table).to_contain_text("12");
    expect(&bar.popover)
        .not()
        .to_contain_text("No tool calls yet");
}

fn closes_by_escape() {
    let bar = Bar::closed();
    bar.say(42);
    bar.click_and_wait();
    // Not by the keyboard, because a terminal that has it would get the key first.
    bar.page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    expect(&bar.popover).timeout(WAIT).to_have_count(0);
}

fn closes_by_a_click_outside() {
    let bar = Bar::closed();
    bar.say(42);
    bar.click_and_wait();
    bar.page.mouse_click(10.0, 10.0);
    expect(&bar.popover).timeout(WAIT).to_have_count(0);
}

fn closes_by_its_button() {
    let bar = Bar::closed();
    bar.say(42);
    bar.click_and_wait();
    // The button is no place outside. If it were, this click would close the table and open it again.
    bar.button.click();
    expect(&bar.popover).timeout(WAIT).to_have_count(0);
}

/// The table takes its place while it is empty and low. It has to grow away from the button, not over it.
fn late_rows() {
    let bar = Bar::closed();
    bar.answer_late(&tools(12));
    bar.say(42);
    bar.click();
    expect(&bar.table).timeout(WAIT).to_be_visible();
    bar.expect_above_the_button();
}

fn most_calls_first() {
    let bar = Bar::closed();
    let rows = json!([
        tool("Bash", 3, 90_000),
        tool("Read", 40, 9_000),
        tool("Edit", 12, 2_000)
    ]);
    bar.answer(&rows, &Value::Null);
    bar.say(42);
    bar.button.click();
    expect(&bar.names()).to_have_texts(&["Read", "Edit", "Bash"]);
}

fn column_of_tokens() {
    let bar = Bar::closed();
    let rows = json!([tool("Read", 4, 1_200), tool("Bash", 2, 3_000)]);
    bar.answer(&rows, &json!({ "Read": 12_400 }));
    bar.say(42);
    bar.button.click();
    expect(&bar.table.locator("thead")).to_contain_text("Tokens");
    expect(&bar.row("Read")).to_contain_text("12.4k");
    // Nobody knows the tokens of this one, which is not the same as none.
    expect(&bar.row("Bash").locator("td").last()).to_have_text("-");
}

/// A session that was resumed counts from 0 again. The core adds the runs before it to the number and to the rows, and the second
/// answer has the tokens of all runs.
fn resumed_session() {
    let bar = Bar::closed();
    let mut read = tool("Read", 26, 4_400);
    read["resultTokens"] = json!(57_900);
    bar.answer(&json!([read, tool("Grep", 25, 5_800)]), &Value::Null);
    bar.page.evaluate(
        "() => {
          window.electronAPI.sessions.getToolResultTokens = () => (
            new Promise((resolve) => { window.__answerTokens = resolve; })
          );
        }",
    );
    bar.say(51);
    expect(&bar.button).to_contain_text("51");
    expect(&bar.button)
        .to_have_accessible_description("Tool calls across every run of this session");
    bar.button.click();
    let (read, grep) = (bar.row("Read"), bar.row("Grep"));
    expect(&read).to_contain_text("26");
    expect(&grep).to_contain_text("25");
    // What the runs before had kept.
    expect(&read).to_contain_text("57.9k");

    poll(|| bar.page.evaluate("() => typeof window.__answerTokens")).to_be("function");
    bar.page
        .evaluate("() => { window.__answerTokens({ Read: 63400, Grep: 13700 }); }");
    expect(&read).to_contain_text("63.4k");
    expect(&grep).to_contain_text("13.7k");
}

fn sorted_column_goes() {
    let bar = Bar::closed();
    let tokens = json!({ "Read": 12_400 });
    let rows = json!([tool("Read", 4, 1_200), tool("Bash", 9, 3_000)]);
    bar.answer(&rows, &tokens);
    bar.say(42);
    bar.button.click();
    expect(&bar.names()).to_have_texts(&["Bash", "Read"]);
    bar.sorts_by("tokens").click();
    expect(&bar.names()).to_have_texts(&["Read", "Bash"]);
    expect(&bar.head_of("tokens")).to_have_attribute("aria-sort", "descending");
    expect(&bar.head_of("calls"))
        .not()
        .to_have_some_attribute("aria-sort");

    // Now no tool has tokens, and the column goes. A table that still sorted by it would have the names in the order of the alphabet,
    // so only by calls does Grep come first.
    let rows = json!([tool("Glob", 2, 400), tool("Grep", 8, 900)]);
    bar.answer(&rows, &tokens);
    bar.say(43);
    expect(&bar.names()).to_have_texts(&["Grep", "Glob"]);
    expect(&bar.table.locator("thead"))
        .not()
        .to_contain_text("Tokens");
    expect(&bar.sorts_by("tokens")).to_have_count(0);
    expect(&bar.head_of("calls")).to_have_attribute("aria-sort", "descending");
}

/// The tokens are asked for a second time, with this answer. It does not say that those from before are wrong, so they stay.
#[track_caller]
fn expect_tokens_stay_after(second_answer: &Value) {
    let bar = Bar::closed();
    let rows = json!([tool("Read", 4, 1_200), tool("Bash", 2, 3_000)]);
    bar.answer(&rows, &json!({ "Read": 12_400 }));
    bar.say(42);
    bar.button.click();
    let (tokens, read) = (bar.sorts_by("tokens"), bar.row("Read"));
    expect(&tokens).timeout(WAIT).to_be_visible();
    expect(&read).to_contain_text("12.4k");

    // One more call shows that the new rows are there.
    let rows = json!([tool("Read", 5, 1_500), tool("Bash", 2, 3_000)]);
    bar.answer(&rows, second_answer);
    bar.say(43);
    let reads = || -> u32 { bar.page.read("() => window.__tokenReads", ()) };
    poll(reads).timeout(WAIT).until(|reads| *reads > 0);
    expect(&read.locator("td").nth(1)).to_have_text("5");
    settle_frames(&bar.page, 2);
    expect(&tokens).to_be_visible();
    expect(&read).to_contain_text("12.4k");
}

fn no_new_tokens() {
    expect_tokens_stay_after(&Value::Null);
}

fn new_tokens_fail() {
    expect_tokens_stay_after(&json!("reject"));
}

fn asks_nothing_while_closed() {
    let bar = Bar::closed();
    bar.page.evaluate(
        "() => {
          window.__breakdownReads = 0;
          window.electronAPI.sessions.getToolBreakdown = async () => { window.__breakdownReads += 1; return []; };
        }",
    );
    // An open one asks again for each new number of calls. Whoever asks while it is closed does so with what is drawn next.
    bar.say(7);
    expect(&bar.button).to_have_text("7");
    bar.say(8);
    expect(&bar.button).to_have_text("8");
    settle_frames(&bar.page, 2);
    let reads = bar.page.evaluate("() => window.__breakdownReads");
    assert_eq!(reads, json!(0));
}

fn short_window() {
    let bar = Bar::open();
    // They need more room than there is above the button.
    bar.answer_late(&tools(30));
    bar.say(42);
    expect(&bar.button).to_be_visible();
    leave_room_above(&bar.button, 200.0);
    bar.button.click();
    expect(&bar.table).timeout(WAIT).to_be_visible();
    bar.expect_above_the_button();
    let scrolls = bar
        .popover
        .evaluate("(popover) => popover.scrollHeight > popover.clientHeight");
    assert_eq!(scrolls, json!(true));
}

fn grows_to_the_left() {
    /// The table is far wider than the words for no calls. With less than this the case would say nothing.
    const GROWTH: f64 = 40.0;
    let bar = Bar::open();
    bar.make_narrow();
    // The core answers when the test says so. Until then the table is empty and narrow.
    bar.page.evaluate(
        "() => {
          window.__heldAnswers = [];
          window.electronAPI.sessions.getToolBreakdown = () => (
            new Promise((resolve) => { window.__heldAnswers.push(resolve); })
          );
        }",
    );
    bar.say(42);
    bar.expect_button_at_rest_right_of_the_middle();
    bar.button.click();
    expect(&bar.popover).to_contain_text("No tool calls yet");
    // The width without the scale of an animation.
    let empty_width = bar.popover.evaluate("(popover) => popover.offsetWidth");

    let held = || -> u32 { bar.page.read("() => window.__heldAnswers.length", ()) };
    poll(held).timeout(WAIT).until(|held| *held > 0);
    bar.page.evaluate_with(
        "(rows) => { for (const answer of window.__heldAnswers) answer(rows); }",
        tools(12),
    );
    expect(&bar.table).timeout(WAIT).to_be_visible();
    let change = || {
        bar.page.evaluate_with(
            r#"([rounding, growth, emptyWidth]) => {
              const popover = document.querySelector('[data-testid="context-bar-tool-breakdown-popover"]');
              const button = document.querySelector('[data-testid="context-bar-tool-calls-trigger"]');
              if (!popover || !button) return null;
              const apart = popover.getBoundingClientRect().right - button.getBoundingClientRect().right;
              return { isOnTheEdge: Math.abs(apart) <= rounding, isWider: popover.offsetWidth - emptyWidth >= growth };
            }"#,
            json!([ROUNDING, GROWTH, empty_width]),
        )
    };
    poll(change)
        .timeout(WAIT)
        .to_be(json!({ "isOnTheEdge": true, "isWider": true }));
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Room {
    /// The width that the table was told it can have.
    available: String,
    button_left: f64,
    button_right: f64,
    window_width: f64,
}

/// A table that keeps its right edge on the button has the room left of that edge.
fn room_to_the_left() {
    /// What stays free between the table and the edge of the window.
    const EDGE: f64 = 8.0;
    let bar = Bar::open();
    bar.make_narrow();
    bar.say(42);
    bar.expect_button_at_rest_right_of_the_middle();
    bar.button.click();
    expect(&bar.popover).timeout(WAIT).to_be_visible();
    let room: Option<Room> = bar.page.read(
        r#"() => {
          const popover = document.querySelector('[data-testid="context-bar-tool-breakdown-popover"]');
          const button = document.querySelector('[data-testid="context-bar-tool-calls-trigger"]');
          if (!popover || !button) return null;
          const area = button.getBoundingClientRect();
          return {
            available: getComputedStyle(popover).getPropertyValue('--popover-available-width'),
            buttonLeft: area.left,
            buttonRight: area.right,
            windowWidth: innerWidth,
          };
        }"#,
        (),
    );
    let room = present(room, "table beside its button");

    // The room on the other side is another number, or the case would say nothing.
    let to_the_right = room.window_width - room.button_left - EDGE;
    let to_the_left = room.button_right - EDGE;
    assert!((to_the_right - to_the_left).abs() > 100.0);

    let pixels = room.available.trim().strip_suffix("px");
    let available = pixels
        .filter(|pixels| pixels.chars().all(|one| one.is_ascii_digit() || one == '.'))
        .and_then(|pixels| pixels.parse::<f64>().ok());
    let available = present(available, "width in pixels");
    assert!((available - to_the_left).abs() <= ROUNDING);
}

/// The bar goes to another session while the table is open, as when the agent of a task starts anew. The tokens belong to the first
/// session, and the second has none that anybody can read. So they may not stand in its rows.
fn another_session() {
    const OTHER: &str = "session-two";
    let bar = Bar::open();
    // Both have a row of one name, so only the session tells whose tokens they are.
    bar.page.evaluate_with(
        "([first, other, project]) => {
          window.__tokensAskedFor = [];
          const api = window.electronAPI.sessions;
          api.getToolBreakdown = async (id) => [
            { toolName: 'Read', callCount: id === first ? 4 : 2, totalDurationMs: 1200, interruptedCount: 0 },
          ];
          api.getToolResultTokens = async (id) => {
            window.__tokensAskedFor.push(id);
            return id === first ? { Read: 12400 } : null;
          };
          const session = {
            id: other, taskId: 'task-two', projectId: project, pid: 9998, status: 'running', shell: 'bash',
            cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
          };
          window.__zustandStores.session.setState(({ sessions }) => ({ sessions: [...sessions, session] }));
        }",
        [SESSION, OTHER, PROJECT],
    );
    // Both agents have spoken. The bar of one that has not is without the button, and the table would close.
    bar.say_for(SESSION, 42);
    bar.say_for(OTHER, 7);
    bar.button.click();
    let (head, read) = (bar.table.locator("thead"), bar.row("Read"));
    expect(&read).to_contain_text("12.4k");
    expect(&head).to_contain_text("Tokens");

    // A click on the tab would be one outside of the table, and close it.
    bar.page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setActiveSession(id); }",
        OTHER,
    );
    expect(&bar.popover).to_be_visible();
    expect(&read.locator("td").nth(1)).to_have_text("2");
    let asked_for = || -> Vec<String> { bar.page.read("() => window.__tokensAskedFor", ()) };
    poll(asked_for)
        .timeout(WAIT)
        .until(|ids| ids.iter().any(|id| id == OTHER));
    settle_frames(&bar.page, 2);
    expect(&head).not().to_contain_text("Tokens");
    expect(&read).not().to_contain_text("12.4k");
}
