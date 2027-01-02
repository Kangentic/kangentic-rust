//! Finding words in a terminal. The keys of the bar are also keys of the agent, of the window around it and of the search of the board. If
//! the wrong one takes them, a search is typed into the agent, Escape stops it, or the window closes.
use serde_json::{Value, json};

use crate::app::{mark_first_output, settle_frames, written_to_session};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::layout_change::read_terminal_trace;
use crate::locator::{Click, Find, Locator, Role, Text, pattern};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::{Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::{
    Setup, fire_session_data, launch_with_transient, open_transient, usual_window,
};

pub const FILE: File = File::free(&[
    (
        "Mod+F opens the bar, sends nothing to the agent, and resizes nothing",
        opens_and_sends_nothing,
    ),
    (
        "closing clears the selected match, so the next Ctrl+C still interrupts",
        interrupts_after_it_closed,
    ),
    (
        "with focus back in the terminal, Escape closes the bar and never reaches the agent",
        escape_in_the_terminal_closes_it,
    ),
    (
        "the header icon opens and closes the bar and shows it pressed",
        icon_opens_and_closes_it,
    ),
    (
        "the alternate screen says the search covers the screen",
        searches_a_screen,
    ),
    (
        "on the alternate screen the bar searches the agent's whole conversation, and closing puts the agent back",
        searches_a_whole_conversation,
    ),
    (
        "leaving the written-out conversation from the pane puts the bar back on the screen",
        goes_back_to_the_screen,
    ),
    (
        "an agent with no history view keeps the normal buffer's scrollback across the alternate screen",
        keeps_the_lines_from_before,
    ),
    (
        "lines already in the normal buffer are not counted beside the agent's write-out",
        counts_only_the_conversation,
    ),
    (
        "a conversation past the normal cap stays whole, and a settings change keeps the cap while the view is open",
        keeps_a_long_conversation_whole,
    ),
    (
        "while the conversation loads the field says so and a screen miss is not reported",
        says_that_it_loads,
    ),
    (
        "a close before the answer leaves the bar closed, and the next Mod+F opens a working bar",
        closes_before_the_answer,
    ),
    (
        "an answer to an earlier open does not settle the open that replaced it",
        passes_over_an_old_answer,
    ),
    (
        "stopping the terminal with the view open closes the agent's history view",
        stopped_terminal_closes_the_view,
    ),
    (
        "an agent that does not open the view leaves the bar searching the screen",
        searches_the_screen_without_a_view,
    ),
    (
        "nothing found names how many lines were searched",
        names_the_lines_it_searched,
    ),
    (
        "a common term stops at the highlight limit and says so",
        stops_at_its_limit,
    ),
    (
        "the count goes with an emptied field and with an emptied terminal",
        count_goes_with_its_words,
    ),
    (
        "letters outside ASCII are found in either case, and counted",
        finds_letters_of_other_alphabets,
    ),
    (
        "the count catches up once a stream of output pauses",
        counts_what_comes_later,
    ),
    (
        "a match after wide characters selects its own cells",
        selects_after_wide_letters,
    ),
    (
        "a match split by autowrap is found across the two rows",
        finds_across_two_rows,
    ),
    (
        "in a task window, Escape closes the bar and leaves the window open",
        escape_leaves_the_window_open,
    ),
    (
        "a click on the bar's dead space keeps the keyboard in the find field",
        click_beside_the_field_keeps_the_keyboard,
    ),
    (
        "with a conversation window focused, Ctrl+F from a terminal opens only the find bar",
        opens_beside_a_conversation,
    ),
    (
        "a replay landing while typing leaves the keyboard in the find field",
        late_terminal_leaves_the_keyboard,
    ),
    (
        "the bottom panel has no icon, and Ctrl+F still opens its bar",
        opens_in_the_panel,
    ),
    (
        "Ctrl+F away from a terminal stays the board search",
        board_keeps_its_search,
    ),
    (
        "Ctrl+Shift+F from a terminal still opens Quick Find",
        quick_find_still_opens,
    ),
    (
        "the bar's own buttons step through matches and close it, and an IME Escape leaves it open",
        buttons_step_and_close,
    ),
    (
        "the kebab opens and closes the bar and its label follows, and Escape in the bar leaves an open menu to close first",
        menu_opens_and_closes_it,
    ),
    (
        "a bar closed and opened again searches and steps as the first did",
        second_search_is_like_the_first,
    ),
    (
        "with two terminals on screen, the shortcut and Escape act only on the focused pane's bar",
        acts_on_its_own_terminal,
    ),
    (
        "in a task window, the kebab opens the bar and its label follows",
        menu_of_a_task_opens_it,
    ),
]);

const FIND: &str = "ControlOrMeta+f";
const ESCAPE: &str = "\u{1b}";
/// Empties the screen and all that is above it.
const CLEAR: &str = "\u{1b}[2J\u{1b}[3J\u{1b}[H";
/// An agent that draws the whole terminal does it on a second screen, which keeps no lines that went off its top.
const ENTER_SCREEN: &str = "\u{1b}[?1049h\u{1b}[H\u{1b}[2J";
const LEAVE_SCREEN: &str = "\u{1b}[?1049l";
const AGENT_SCREEN: &str = "the agent screen\r\n";
const LOADING: &str = "Loading conversation";

#[track_caller]
fn is_terminal_focused(page: &Page) -> bool {
    page.read(
        "() => !!document.activeElement?.classList.contains('xterm-helper-textarea')",
        (),
    )
}

#[track_caller]
fn click_at(target: &Locator, x: f64, y: f64) {
    target.click_with(Click {
        position: Some((x, y)),
        ..Click::default()
    });
}

/// The app and the terminal that a case searches in.
struct Searched {
    page: Page,
    session: &'static str,
}

impl Searched {
    /// A Command Terminal that has the keyboard and shows this.
    ///
    /// It is all there when this returns. A search that runs while lines still come keeps the match it has and counts the new ones around
    /// it, so its number would be another one.
    #[track_caller]
    fn with_output(output: &str) -> Self {
        let session = "session-find";
        let mut how = usual_window();
        how.switches = TERMINAL_TEXT;
        let setup = Setup::new("project-find", "Find Project", session);
        let page = launch_with_transient(&how, &setup);
        let terminal = open_transient(&page, session).locator(".xterm");
        poll(|| is_terminal_focused(&page))
            .timeout(8_000)
            .to_be(true);

        // What comes while the terminal still loads is dropped, so it is said again until it shows.
        let mark = "replay-done";
        let text = || {
            fire_session_data(&page, session, &format!("{mark}\r\n"));
            terminal.inner_text()
        };
        poll(text).timeout(8_000).until(|text| text.contains(mark));

        fire_session_data(&page, session, &format!("{CLEAR}{output}"));
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
        let last_word = output
            .split_whitespace()
            .rfind(|word| word.len() >= 3 && word.chars().all(is_plain));
        poll(|| terminal.inner_text())
            .timeout(8_000)
            .until(|text| !text.contains(mark) && last_word.is_none_or(|word| text.contains(word)));
        Self { page, session }
    }

    /// The board with an agent, whose terminal is in the panel below it.
    #[track_caller]
    fn with_task() -> Self {
        let page = OneAgent {
            lane: Some("Executing"),
            activity: Some("thinking"),
            after: include_str!("seeds/terminal_find_bar.js").to_owned(),
            size: Some((1600, 1000)),
            ..OneAgent::default()
        }
        .launch();
        page.locator(r#"[data-swimlane-name="Executing"]"#)
            .wait_visible(15_000);
        page.evaluate_with("(id) => { window.__mockFireFirstOutput(id); }", SESSION);
        Self {
            page,
            session: SESSION,
        }
    }

    /// Opens the window of the task, whose terminal takes the keyboard.
    #[track_caller]
    fn open_window(&self) -> Locator {
        self.page
            .locator(&format!(r#"[data-task-id="{TASK}"]"#))
            .click();
        let dialog = self.page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(10_000);
        expect(&dialog.locator(".xterm-helper-textarea").first())
            .timeout(8_000)
            .to_be_attached();
        poll(|| is_terminal_focused(&self.page))
            .timeout(8_000)
            .to_be(true);
        dialog
    }

    fn part(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    fn bar(&self) -> Locator {
        self.part("terminal-find-bar")
    }

    fn field(&self) -> Locator {
        self.part("terminal-find-input")
    }

    fn nothing_found(&self) -> Locator {
        self.part("terminal-find-no-matches")
    }

    /// The windows of the Command Terminal.
    fn windows(&self) -> Locator {
        self.part("command-terminal-window")
    }

    fn rows(&self) -> Locator {
        self.windows().locator(".xterm-rows")
    }

    /// Such as `1 of 3`: which match is the current one, from the newest, and how many there are.
    #[track_caller]
    fn expect_count(&self, words: impl Into<Text>) {
        expect(&self.part("terminal-find-count")).to_have_text(words);
    }

    /// What the empty field says, which is where it searches.
    #[track_caller]
    fn expect_hint(&self, words: &str) {
        expect(&self.field()).to_have_attribute("placeholder", words);
    }

    #[track_caller]
    fn expect_closed(&self) {
        expect(&self.bar()).to_have_count(0);
    }

    #[track_caller]
    fn expect_terminal_focused(&self) {
        poll(|| is_terminal_focused(&self.page)).to_be(true);
    }

    #[track_caller]
    fn open(&self) {
        self.page.press(FIND);
    }

    /// Opens the bar and types this into it.
    #[track_caller]
    fn search(&self, words: &str) {
        self.open();
        self.page.type_text(words);
    }

    /// Lets the agent write this.
    #[track_caller]
    fn say(&self, text: &str) {
        fire_session_data(&self.page, self.session, text);
    }

    /// All that went to the agent.
    #[track_caller]
    fn written(&self) -> String {
        written_to_session(&self.page, self.session)
    }

    /// The sizes that the terminal told the agent, the oldest first.
    #[track_caller]
    fn sizes(&self) -> Vec<String> {
        self.page.read(
            "(id) => window.electronAPI.sessions.__resizeCalls
              .filter((call) => call.sessionId === id).map((call) => `${call.cols}x${call.rows}`)",
            self.session,
        )
    }

    /// The same, as soon as no more come. A terminal sends some while it opens.
    #[track_caller]
    fn settled_sizes(&self) -> Vec<String> {
        let mut previous = None;
        let look_again = || {
            let sizes = self.sizes();
            let is_settled = previous == Some(sizes.len());
            previous = Some(sizes.len());
            is_settled.then_some(sizes)
        };
        poll(look_again)
            .pauses(&[500])
            .until(Option::is_some)
            .unwrap_or_default()
    }

    /// Has the agent draw a screen of its own, and waits for its first row. A bar that opens before would search the lines.
    #[track_caller]
    fn enter_screen(&self, screen: &str) {
        self.say(&format!("{ENTER_SCREEN}{screen}"));
        let first = screen.lines().next().unwrap_or_default();
        expect(&self.rows()).to_contain_text(first);
    }

    /// The agent can write out its whole conversation, and go back to its screen. `how` can hold back its answer or give another one.
    #[track_caller]
    fn can_write_out(&self, conversation: &str, screen: &str, how: &Value) {
        self.page.evaluate_with(
            "([id, conversation, screen, how]) => {
              window.__mockHistoryView = { [id]: { conversation, screen, ...how } };
            }",
            json!([self.session, conversation, screen, how]),
        );
    }

    /// The same, and the agent is on its screen, with two matches in its conversation and an answer that waits for the test.
    #[track_caller]
    fn answers_late(&self) {
        let how = json!({ "hold": true });
        self.can_write_out("needle one\r\nneedle two\r\n", AGENT_SCREEN, &how);
        self.enter_screen(AGENT_SCREEN);
    }

    /// How many answers wait.
    #[track_caller]
    fn waiting_answers(&self) -> usize {
        self.page.read(
            "(id) => window.__mockHistoryHolds?.[id]?.length ?? 0",
            self.session,
        )
    }

    #[track_caller]
    fn let_answer(&self, place: usize) {
        self.page.evaluate_with(
            "([id, place]) => { window.__mockHistoryHolds[id][place](); }",
            json!([self.session, place]),
        );
    }

    /// What the agent was asked: to `open` its conversation, or to `close` it.
    #[track_caller]
    fn asked(&self) -> Vec<String> {
        self.page.read(
            "(id) => window.electronAPI.sessions.__historyViewCalls
              .filter((call) => call.sessionId === id).map((call) => call.action)",
            self.session,
        )
    }

    /// Copies the match that is selected. One on the wrong cells gives other words.
    #[track_caller]
    fn copy_match(&self) -> String {
        // Not by a click, which would let the selection go.
        self.windows().locator(".xterm-helper-textarea").focus();
        self.page.press("Control+Shift+C");
        let last_copy = || {
            self.page.read::<String>(
                "() => window.electronAPI.clipboard.__writeTextCalls.at(-1) ?? ''",
                (),
            )
        };
        poll(last_copy).until(|text| !text.is_empty())
    }
}

/// Lines without a match.
fn other_lines(count: usize) -> String {
    let mut lines = String::new();
    for number in 0..count {
        lines.push_str(&format!("line {number}\r\n"));
    }
    lines
}

fn opens_and_sends_nothing() {
    let searched = Searched::with_output("needle one\r\nneedle two\r\nneedle three\r\n");
    let page = &searched.page;
    let before = searched.settled_sizes();
    searched.open();
    expect(&searched.bar()).to_be_visible();
    expect(&searched.field()).to_be_focused();
    page.type_text("needle");
    searched.expect_count("1 of 3");

    // Enter goes up to the older ones, and with Shift it comes back.
    page.press("Enter");
    searched.expect_count("2 of 3");
    page.press("Shift+Enter");
    searched.expect_count("1 of 3");

    // The same keys again select the words, so that others can be typed over them.
    searched.open();
    expect(&searched.field()).to_be_focused();
    let selected = || {
        searched
            .field()
            .evaluate("(input) => [input.selectionStart, input.selectionEnd]")
    };
    poll(selected).to_be(json!([0, "needle".len()]));

    page.press("Escape");
    searched.expect_closed();
    searched.expect_terminal_focused();

    let written = searched.written();
    // Ctrl+F as the agent would get it.
    assert!(!written.contains('\u{6}'), "{written:?}");
    assert!(!written.contains(ESCAPE), "{written:?}");
    assert!(!written.contains("needle"), "{written:?}");
    let mut others = searched.sizes().split_off(before.len());
    others.retain(|size| Some(size) != before.last());
    assert_eq!(others, [""; 0]);
}

/// With something selected Ctrl+C copies, so nothing may stay selected.
fn interrupts_after_it_closed() {
    let searched = Searched::with_output("needle\r\n");
    searched.search("needle");
    searched.expect_count("1 of 1");
    searched.page.press("Escape");
    searched.expect_closed();

    searched.page.press("Control+c");
    poll(|| searched.written()).until(|written| written.contains('\u{3}'));
}

fn escape_in_the_terminal_closes_it() {
    let searched = Searched::with_output("needle\r\n");
    searched.search("needle");
    click_at(&searched.part("command-bar-terminal"), 200.0, 200.0);
    searched.expect_terminal_focused();
    expect(&searched.bar()).to_be_visible();

    searched.page.press("Escape");
    searched.expect_closed();
    assert!(!searched.written().contains(ESCAPE));

    // Without the bar the key is the agent's again.
    searched.page.press("Escape");
    poll(|| searched.written()).until(|written| written.contains(ESCAPE));
}

fn icon_opens_and_closes_it() {
    let searched = Searched::with_output("needle\r\n");
    let icon = searched.part("command-bar-find-toggle");
    icon.click();
    expect(&searched.field()).to_be_focused();
    expect(&icon).to_have_class(pattern("text-accent-fg", ""));
    icon.click();
    searched.expect_closed();
    searched.expect_terminal_focused();
    expect(&icon)
        .not()
        .to_have_class(pattern("text-accent-fg", ""));
}

fn searches_a_screen() {
    let searched = Searched::with_output("history-only\r\n");
    searched.enter_screen("needle on screen\r\nneedle again\r\n");
    searched.open();
    searched.expect_hint("Find on screen");
    searched.page.type_text("needle");
    searched.expect_count("1 of 2 on screen");
    searched.field().fill("history-only");
    expect(&searched.nothing_found()).to_have_text("No matches on screen");

    // The agent leaves its screen, and the lines from before can be found again.
    searched.say(LEAVE_SCREEN);
    searched.expect_hint("Find");
    searched.expect_count("1 of 1");
}

fn searches_a_whole_conversation() {
    let searched = Searched::with_output("");
    let page = &searched.page;
    let between = other_lines(300);
    let conversation = format!(
        "an old needle from the first turn\r\n{between}needle in the middle\r\nthe newest needle\r\n"
    );
    searched.can_write_out(&conversation, AGENT_SCREEN, &json!({}));
    searched.enter_screen(AGENT_SCREEN);

    // The screen has none of them, and the oldest is far above it.
    searched.search("needle");
    searched.expect_count("1 of 3");
    searched.expect_hint("Find");
    page.press("Enter");
    searched.expect_count("2 of 3");
    page.press("Enter");
    searched.expect_count("3 of 3");
    assert_eq!(searched.asked(), ["open"]);

    page.press("Escape");
    expect(&searched.bar()).to_be_hidden();
    assert_eq!(searched.asked(), ["open", "close"]);
    expect(&searched.rows()).to_contain_text("the agent screen");
    assert!(!searched.written().contains(ESCAPE));

    // The agent writes all of it out once more. If the first time were still there, each match would count twice.
    searched.search("needle");
    searched.expect_count("1 of 3");
    assert_eq!(searched.asked(), ["open", "close", "open"]);
}

fn goes_back_to_the_screen() {
    let searched = Searched::with_output("");
    let screen = "needle on screen\r\n";
    searched.can_write_out("needle one\r\nneedle two\r\n", screen, &json!({}));
    searched.enter_screen(screen);
    searched.search("needle");
    searched.expect_count("1 of 2");

    // The user can send the agent back with a key of the agent.
    searched.enter_screen(screen);
    searched.expect_count("1 of 1 on screen");
    searched.expect_hint("Find on screen");
}

fn keeps_the_lines_from_before() {
    let searched = Searched::with_output(&"kept-needle\r\n".repeat(200));
    searched.enter_screen(AGENT_SCREEN);
    searched.open();
    searched.expect_hint("Find on screen");
    poll(|| searched.asked()).to_be(["open"]);
    searched.page.press("Escape");
    searched.expect_closed();

    searched.say(LEAVE_SCREEN);
    searched.search("kept-needle");
    searched.expect_count("1 of 200");
}

fn counts_only_the_conversation() {
    let searched = Searched::with_output(&"needle\r\n".repeat(200));
    let conversation = "needle a\r\nneedle b\r\nneedle c\r\n";
    searched.can_write_out(conversation, AGENT_SCREEN, &json!({}));
    searched.enter_screen(AGENT_SCREEN);
    searched.search("needle");
    searched.expect_count("1 of 3");
}

/// A terminal keeps 20,000 lines. While a conversation is written out it keeps all.
fn keeps_a_long_conversation_whole() {
    let searched = Searched::with_output("");
    let between = other_lines(21_000);
    let conversation = format!("needle-first\r\n{between}needle-last\r\n");
    searched.can_write_out(&conversation, AGENT_SCREEN, &json!({}));
    searched.enter_screen(AGENT_SCREEN);
    searched.open();
    // So many lines take a moment. A search before the last one stays at the oldest match.
    expect(&searched.rows()).to_contain_text("needle-last");
    searched.page.type_text("needle-");
    searched.expect_count("1 of 2");

    // This gives the terminal all its settings again. What it then drops goes with the next line that comes.
    searched.page.evaluate(
        "async () => {
          await window.__zustandStores.config.getState().updateConfig({ terminal: { cursorStyle: 'underline' } });
        }",
    );
    searched.say("after the change\r\n");
    expect(&searched.rows()).to_contain_text("after the change");
    searched.field().fill("needle-f");
    searched.expect_count("1 of 1");
}

fn says_that_it_loads() {
    let searched = Searched::with_output("");
    searched.answers_late();
    searched.open();
    searched.expect_hint(LOADING);
    poll(|| searched.waiting_answers()).to_be(1);

    // The screen has no match, but that is not the answer yet.
    searched.page.type_text("needle");
    searched.expect_count("");
    expect(&searched.nothing_found()).to_have_count(0);
    searched.expect_hint(LOADING);

    searched.let_answer(0);
    searched.expect_hint("Find");
    searched.expect_count("1 of 2");
}

fn closes_before_the_answer() {
    let searched = Searched::with_output("");
    searched.answers_late();
    searched.open();
    poll(|| searched.waiting_answers()).to_be(1);
    searched.page.press("Escape");
    searched.expect_closed();
    poll(|| searched.asked()).to_be(["open", "close"]);

    searched.let_answer(0);
    // The bar has heard the answer when the conversation is on the screen.
    expect(&searched.rows()).to_contain_text("needle two");
    searched.expect_closed();

    // The agent has left its screen now, so the bar searches the lines.
    searched.open();
    expect(&searched.field()).to_be_focused();
    searched.expect_hint("Find");
    searched.page.type_text("needle");
    searched.expect_count("1 of 2");
}

fn passes_over_an_old_answer() {
    let searched = Searched::with_output("");
    searched.answers_late();
    searched.open();
    poll(|| searched.waiting_answers()).to_be(1);
    searched.page.press("Escape");
    searched.expect_closed();

    searched.open();
    poll(|| searched.waiting_answers()).to_be(2);
    searched.expect_hint(LOADING);
    searched.let_answer(0);
    expect(&searched.rows()).to_contain_text("needle two");
    searched.expect_hint(LOADING);
    searched.let_answer(1);
    searched.expect_hint("Find");
}

fn stopped_terminal_closes_the_view() {
    let searched = Searched::with_output("");
    let conversation = "needle one\r\nneedle two\r\n";
    searched.can_write_out(conversation, AGENT_SCREEN, &json!({}));
    searched.enter_screen(AGENT_SCREEN);
    searched.search("needle");
    searched.expect_count("1 of 2");
    assert_eq!(searched.asked(), ["open"]);

    searched.part("command-terminal-running-stop").click();
    expect(&searched.windows()).to_have_count(0);
    poll(|| searched.asked()).to_be(["open", "close"]);
}

fn searches_the_screen_without_a_view() {
    let searched = Searched::with_output(&"older\r\n".repeat(200));
    let how = json!({ "result": "did-not-open" });
    searched.can_write_out("needle written out\r\n", AGENT_SCREEN, &how);
    searched.enter_screen("needle on screen\r\n");
    searched.open();
    poll(|| searched.asked()).to_be(["open"]);
    searched.expect_hint("Find on screen");
    searched.page.type_text("needle");
    searched.expect_count("1 of 1 on screen");

    // Nothing was written out, so the lines from before must all be there.
    searched.say(LEAVE_SCREEN);
    searched.field().fill("older");
    searched.expect_count("1 of 200");
}

fn names_the_lines_it_searched() {
    let searched = Searched::with_output("one\r\ntwo\r\nthree\r\n");
    searched.search("absent");
    expect(&searched.nothing_found())
        .to_have_text(pattern(r"^No matches in the last \d+ lines$", ""));
    expect(&searched.part("terminal-find-older")).to_be_disabled();
}

fn stops_at_its_limit() {
    let searched = Searched::with_output(&"needle\r\n".repeat(1_200));
    searched.search("needle");
    searched.expect_count("1000+");
}

fn count_goes_with_its_words() {
    let searched = Searched::with_output("needle\r\n");
    let field = searched.field();
    searched.open();

    // An empty field has no count, and does not say either that nothing was found.
    field.fill("needle");
    searched.expect_count("1 of 1");
    field.fill("");
    searched.expect_count("");
    expect(&searched.part("terminal-find-older")).to_be_disabled();
    expect(&searched.nothing_found()).to_have_count(0);

    // In an empty terminal nothing is found any more.
    field.fill("needle");
    searched.expect_count("1 of 1");
    searched.say(CLEAR);
    expect(&searched.nothing_found()).to_be_visible();
    searched.expect_count("");
}

fn finds_letters_of_other_alphabets() {
    let searched = Searched::with_output("ÜBERSICHT übersicht 日本語 end\r\n");
    searched.open();
    searched.field().fill("Übersicht");
    searched.expect_count(pattern(" of 2$", ""));
    searched.field().fill("日本語");
    searched.expect_count("1 of 1");
    assert_eq!(searched.copy_match(), "日本語");
}

fn counts_what_comes_later() {
    let searched = Searched::with_output("needle\r\n");
    searched.search("needle");
    searched.expect_count("1 of 1");
    searched.say("needle\r\nneedle\r\n");
    searched.expect_count(pattern(" of 3$", ""));
}

fn selects_after_wide_letters() {
    let searched = Searched::with_output("日本語 ✅ needle 🔥 end\r\n");
    searched.search("needle");
    searched.expect_count("1 of 1");
    assert_eq!(searched.copy_match(), "needle");
}

fn finds_across_two_rows() {
    let searched = Searched::with_output("");
    let columns: usize = searched.page.read(
        "(id) => window.electronAPI.sessions.__resizeCalls.filter((call) => call.sessionId === id).at(-1).cols",
        searched.session,
    );
    let before = "x".repeat(columns - 3);
    searched.say(&format!("{before}needle\r\n"));
    searched.search("needle");
    searched.expect_count("1 of 1");
    assert_eq!(searched.copy_match(), "needle");
}

fn escape_leaves_the_window_open() {
    let searched = Searched::with_task();
    let page = &searched.page;
    let dialog = searched.open_window();
    let icon = searched.part("terminal-find-toggle");
    icon.click();
    expect(&searched.field()).to_be_focused();
    expect(&icon).to_have_class(pattern("text-accent-fg", ""));

    // The mouse is still on the icon. Outside of the terminal, Escape is a key of the window.
    page.press("Escape");
    searched.expect_closed();
    let_any_close_finish(page);
    expect(&dialog).to_be_visible();
    assert!(!searched.written().contains(ESCAPE));

    // Without the bar the same key closes the window.
    page.press("Escape");
    expect(&dialog).to_have_count(0);
}

fn click_beside_the_field_keeps_the_keyboard() {
    let searched = Searched::with_task();
    let dialog = searched.open_window();
    searched.say("needle\r\n");
    searched.search("needle");
    searched.expect_count("1 of 1");

    searched.part("terminal-find-count").click();
    expect(&searched.field()).to_be_focused();
    searched.page.press("Escape");
    searched.expect_closed();
    let_any_close_finish(&searched.page);
    expect(&dialog).to_be_visible();
}

/// The window of a conversation has a search with the same keys.
fn opens_beside_a_conversation() {
    let searched = Searched::with_task();
    searched.page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setConversationSessionId(id); }",
        searched.session,
    );
    expect(&searched.part("conversation-search-input"))
        .timeout(10_000)
        .to_be_visible();

    let panel = searched.part("terminal-tab-container").first();
    expect(&panel.locator(".xterm-helper-textarea"))
        .timeout(10_000)
        .to_be_attached();
    // Close to the left edge, where the other window does not lie over the panel.
    click_at(&panel, 40.0, 60.0);
    searched.expect_terminal_focused();

    searched.open();
    expect(&searched.field()).to_be_focused();
    searched.page.type_text("needle");
    searched.open();
    expect(&searched.field()).to_be_focused();
    expect(&searched.field()).to_have_value("needle");
}

fn late_terminal_leaves_the_keyboard() {
    let searched = Searched::with_task();
    let page = &searched.page;
    // The terminal in the window gets what was said before only after the search has begun. It may take the keyboard then.
    page.evaluate_with(
        "(id) => { window.__mockScrollbackDelayMs = { [id]: 1500 }; }",
        searched.session,
    );
    searched.open_window();
    searched.search("needle");

    expect(&searched.part("terminal-replay-veil"))
        .timeout(8_000)
        .to_have_count(0);
    settle_frames(page, 2);
    expect(&searched.field()).to_be_focused();
    expect(&searched.bar()).to_be_visible();
}

fn opens_in_the_panel() {
    let searched = Searched::with_task();
    let panel = searched.part("terminal-tab-container").first();
    expect(&panel.locator(".xterm-helper-textarea"))
        .timeout(10_000)
        .to_be_attached();
    click_at(&panel, 100.0, 60.0);
    searched.expect_terminal_focused();

    expect(&searched.part("terminal-find-toggle")).to_have_count(0);
    searched.open();
    expect(&searched.field()).to_be_focused();
}

fn board_keeps_its_search() {
    let searched = Searched::with_task();
    let lane = searched.page.locator(r#"[data-swimlane-name="Executing"]"#);
    click_at(&lane, 20.0, 200.0);
    searched.open();
    searched.expect_closed();
    expect(&searched.part("board-search")).to_be_focused();
}

fn quick_find_still_opens() {
    let searched = Searched::with_output("needle\r\n");
    searched.page.press("ControlOrMeta+Shift+F");
    expect(&searched.part("search-palette")).to_be_visible();
    searched.expect_closed();
}

fn buttons_step_and_close() {
    let searched = Searched::with_output("needle one\r\nneedle two\r\nneedle three\r\n");
    searched.search("needle");
    searched.expect_count("1 of 3");
    searched.part("terminal-find-older").click();
    searched.expect_count("2 of 3");
    searched.part("terminal-find-newer").click();
    searched.expect_count("1 of 3");

    // This Escape belongs to the keyboard for Chinese or Japanese letters.
    searched.field().evaluate(
        "(input) => {
          const how = { key: 'Escape', isComposing: true, bubbles: true, cancelable: true };
          input.dispatchEvent(new KeyboardEvent('keydown', how));
        }",
    );
    let_any_close_finish(&searched.page);
    expect(&searched.bar()).to_be_visible();
    expect(&searched.field()).to_have_value("needle");

    searched.part("terminal-find-close").click();
    searched.expect_closed();
    searched.expect_terminal_focused();
}

fn menu_opens_and_closes_it() {
    let searched = Searched::with_output("needle\r\n");
    let menu = searched
        .windows()
        .get_by_role(&Role::named("button", "Actions"));
    let entry = searched.part("command-bar-kebab-find");
    menu.click();
    expect(&entry).to_have_text("Find in terminal");
    entry.click();
    expect(&searched.field()).to_be_focused();
    menu.click();
    expect(&entry).to_have_text("Close find");

    // The keyboard is in the bar and the menu is open. One press closes one of them, and that is the menu.
    searched.field().focus();
    searched.page.press("Escape");
    expect(&entry).to_have_count(0);
    let_any_close_finish(&searched.page);
    expect(&searched.bar()).to_be_visible();

    menu.click();
    entry.click();
    searched.expect_closed();
}

/// To close the bar ends its search. The next one is new, and the bar has to hear of that one too.
fn second_search_is_like_the_first() {
    let searched = Searched::with_output("plain needle plain\r\nplain needle plain\r\n");
    searched.search("needle");
    searched.expect_count("1 of 2");
    searched.page.press("Escape");
    searched.expect_closed();

    searched.search("needle");
    searched.expect_count("1 of 2");
    searched.part("terminal-find-older").click();
    searched.expect_count("2 of 2");
    searched.part("terminal-find-newer").click();
    searched.expect_count("1 of 2");
}

/// The terminal of a new window takes the keyboard each time it arrives, and it can arrive more than once. This waits until that is over.
#[track_caller]
fn wait_for_arrivals(page: &Page, session: &str) {
    let mut previous = 0;
    let look_again = || {
        let mut arrivals = read_terminal_trace(page, 0, &["arrival-focus", "replay-start"]);
        arrivals.retain(|one| one.session_id.as_deref() == Some(session));
        let is_settled = !arrivals.is_empty() && arrivals.len() == previous;
        previous = arrivals.len();
        is_settled
    };
    poll(look_again).timeout(10_000).pauses(&[500]).to_be(true);
}

fn acts_on_its_own_terminal() {
    let searched = Searched::with_output("needle\r\n");
    let page = &searched.page;
    let second_session = "session-find-second";
    // The mock gives each Command Terminal the same id, so the second one gets its own here.
    page.evaluate_with(
        "(id) => {
          const { sessions } = window.electronAPI;
          const start = sessions.spawnTransient;
          sessions.spawnTransient = async (input) => {
            const started = await start(input);
            return { ...started, session: { ...started.session, id, taskId: id } };
          };
        }",
        second_session,
    );
    searched.part("command-terminal-new").click();
    let windows = searched.windows();
    expect(&windows).to_have_count(2);
    mark_first_output(page, second_session);
    let (first, second) = (windows.nth(0), windows.nth(1));
    let keys_of = |window: &Locator| window.locator(".xterm-helper-textarea");
    let bar_of = |window: &Locator| window.get_by_test_id("terminal-find-bar");
    expect(&keys_of(&second)).timeout(8_000).to_be_attached();
    wait_for_arrivals(page, second_session);

    // By a click, as a user does. After that the other terminal does not get the keyboard by arriving.
    first.locator(".xterm").click();
    expect(&keys_of(&first)).to_be_focused();
    searched.open();
    expect(&bar_of(&first)).to_be_visible();
    expect(&searched.bar()).to_have_count(1);

    second.locator(".xterm").click();
    expect(&keys_of(&second)).to_be_focused();
    searched.open();
    expect(&bar_of(&second)).to_be_visible();
    expect(&searched.bar()).to_have_count(2);

    expect(&second.get_by_test_id("terminal-find-input")).to_be_focused();
    page.press("Escape");
    expect(&bar_of(&second)).to_have_count(0);
    let_any_close_finish(page);
    expect(&bar_of(&first)).to_be_visible();
}

fn menu_of_a_task_opens_it() {
    let searched = Searched::with_task();
    let dialog = searched.open_window();
    let menu = dialog.get_by_role(&Role::named("button", "Actions"));
    let entry = searched.part("terminal-find-menu-item");
    menu.click();
    expect(&entry).to_have_text("Find in terminal");
    entry.click();
    expect(&searched.field()).to_be_focused();

    menu.click();
    expect(&entry).to_have_text("Close find");
    entry.click();
    searched.expect_closed();
}
