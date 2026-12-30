//! The list of earlier conversations in the rail of the Command Terminal. A name that is being typed must not get lost when the list
//! scrolls, a change that the core refuses must not stay on the screen, and a slow answer to an old search must not replace a newer one.
use serde_json::{Value, json};

use super::command_terminal_rail::{PROJECT, WIDE, earlier, launch_project, open_terminals};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Earlier list: an open name field > stays mounted with its typed value when its row scrolls out of the window, and saves from there",
        scrolled_away,
    ),
    (
        "Earlier list: Rename and Remove that fail > a rename main refuses drops the pending name and the row shows what it held",
        rename_refused,
    ),
    (
        "Earlier list: Rename and Remove that fail > a rename that rejects toasts why and the row shows what it held",
        rename_fails,
    ),
    (
        "Earlier list: Rename and Remove that fail > a remove main refuses toasts that a terminal has the conversation open, and the row stays",
        remove_refused,
    ),
    (
        "Earlier list: Rename and Remove that fail > a remove that rejects toasts the reason, and the row stays",
        remove_fails,
    ),
    (
        "Earlier list: search answers > a slow answer for an older query landing after the newer one does not replace it",
        slow_answer,
    ),
    (
        "Earlier list: search answers > a shorter query does not extend the answered one, so its text rows drop and main is asked again",
        shorter_search,
    ),
    (
        "Earlier list: project switch > a project switch starts the list with an empty search field",
        other_project,
    ),
]);

const OTHER_PROJECT: &str = "project-other";
/// The calls that the mock keeps.
const RENAMES: &str = "() => window.__mockRenameCommandTerminalHistoryCalls";
const REMOVALS: &str = "() => window.__mockRemoveCommandTerminalHistoryCalls";

/// The panel with one terminal, and the list beside it.
struct Rail {
    page: Page,
    /// The field for the name of a conversation. Only one is there at a time.
    field: Locator,
    search: Locator,
    /// Says that the core still looks for a text.
    searching: Locator,
    rows: Locator,
}

/// `Conversation 1` with the id `conversation-1` and so on, an hour apart, the newest first.
fn numbered(project: &str, count: usize, name: &str) -> String {
    let id = name.to_lowercase();
    let conversations: Vec<(String, String)> = (1..=count)
        .map(|number| (format!("{id}-{number}"), format!("{name} {number}")))
        .collect();
    earlier(project, &conversations, 60)
}

impl Rail {
    #[track_caller]
    fn open(scripts: &[&str]) -> Self {
        let how = Open {
            size: Some(WIDE),
            ..Open::default()
        };
        let page = launch_project(&how, scripts);
        open_terminals(&page, 1);
        expect(&page.get_by_test_id("command-terminal-earlier")).to_be_visible();
        let rail = Self {
            field: page.get_by_test_id("command-terminal-earlier-name-field"),
            search: page.get_by_test_id("command-terminal-earlier-search"),
            searching: page.get_by_test_id("command-terminal-earlier-searching"),
            rows: page.get_by_test_id("command-terminal-earlier-row"),
            page,
        };
        rail.wait_for_terminal();
        rail
    }

    #[track_caller]
    fn with_three() -> Self {
        Self::open(&[&numbered(PROJECT, 3, "Conversation")])
    }

    /// Three conversations, and what was said in two of them.
    #[track_caller]
    fn with_texts() -> Self {
        let names = [
            ("by-apple", "Alpha notes"),
            ("by-banana", "Beta notes"),
            ("by-none", "Gamma notes"),
        ]
        .map(|(id, name)| (id.to_owned(), name.to_owned()));
        let rail = Self::open(&[&earlier(PROJECT, &names, 0)]);
        rail.set(json!({ "__mockCommandTerminalHistoryText": {
            "by-apple": "an apple a day",
            "by-banana": "one banana split",
        } }));
        rail
    }

    /// Waits until the terminal has taken the keyboard for the last time. It does so as it starts, and once more when it has drawn what
    /// was said before. What a test types in between would go to the agent.
    #[track_caller]
    fn wait_for_terminal(&self) {
        let has_arrived = || {
            self.page.evaluate(
                "() => {
                  const events = (window.__kangenticTerminalTrace?.() ?? []).map((one) => one.event);
                  const drawn = events.lastIndexOf('replay-done');
                  return drawn >= 0 && events.slice(drawn).includes('arrival-focus');
                }",
            )
        };
        poll(has_arrived).timeout(8_000).to_be(true);
        let keyboard = self
            .page
            .locator(r#"[data-testid="command-terminal-window"] .xterm-helper-textarea"#);
        expect(&keyboard).to_be_focused();
    }

    /// Sets variables of the page, which tell the mock what to answer.
    #[track_caller]
    fn set(&self, values: Value) {
        self.page
            .evaluate_with("(values) => { Object.assign(window, values); }", values);
    }

    fn row(&self, conversation: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="command-terminal-earlier-row"][data-agent-session-id="{conversation}"]"#
        ))
    }

    #[track_caller]
    fn open_menu(&self, conversation: &str) {
        self.row(conversation).right_click();
        expect(&self.page.get_by_test_id("command-terminal-earlier-menu")).to_be_visible();
    }

    #[track_caller]
    fn start_rename(&self, conversation: &str) {
        self.open_menu(conversation);
        self.page
            .get_by_test_id("command-terminal-earlier-menu-rename")
            .click();
        expect(&self.field).to_be_focused();
    }

    #[track_caller]
    fn remove(&self, conversation: &str) {
        self.open_menu(conversation);
        for button in [
            "command-terminal-earlier-menu-remove",
            "command-terminal-earlier-remove-confirm",
        ] {
            self.page.get_by_test_id(button).click();
        }
    }

    #[track_caller]
    fn expect_toast(&self, title: &str, text: &str) {
        let toast = self.page.get_by_test_id("toast").having_text(title);
        expect(&toast).to_be_visible();
        expect(&toast.get_by_test_id("toast-body")).to_have_text(text);
    }

    /// The core was asked to remove this one, and all three are still there.
    #[track_caller]
    fn expect_not_removed(&self, conversation: &str) {
        assert_eq!(
            self.page.evaluate(REMOVALS),
            json!([{ "projectId": PROJECT, "agentSessionId": conversation }])
        );
        expect(&self.row(conversation)).to_be_visible();
        expect(&self.rows).to_have_count(3);
    }

    /// Waits until the mock holds back its answer to this search.
    #[track_caller]
    fn wait_until_held(&self, search: &str) {
        self.page.wait_for_function(
            "(search) => typeof window.__mockHeldCommandTerminalHistorySearches?.[search] === 'function'",
            search,
            15_000,
        );
    }

    #[track_caller]
    fn release(&self, search: &str) {
        self.page.evaluate_with(
            "(search) => { window.__mockHeldCommandTerminalHistorySearches[search](); }",
            search,
        );
    }
}

fn scrolled_away() {
    let rail = Rail::open(&[&numbered(PROJECT, 300, "Conversation")]);
    let list = rail.page.get_by_test_id("command-terminal-earlier");
    expect(&rail.row("conversation-1")).to_be_visible();
    rail.start_rename("conversation-1");
    rail.field.fill("Typed name");

    // Only the rows in view are drawn, so the one below it is gone. The one with the field stays.
    list.evaluate("(element) => { element.scrollTop = element.scrollHeight; }");
    expect(&rail.row("conversation-300")).to_be_visible();
    expect(&rail.row("conversation-2")).to_have_count(0);
    expect(&rail.field).to_have_count(1);
    expect(&rail.field).to_have_value("Typed name");
    assert_eq!(rail.page.evaluate(RENAMES), Value::Null);

    list.evaluate("(element) => { element.scrollTop = 0; }");
    expect(&rail.row("conversation-2")).to_be_visible();
    expect(&rail.field).to_have_value("Typed name");
    rail.field.press("Enter");
    expect(&rail.row("conversation-1")).to_contain_text("Typed name");
    expect(&rail.field).to_have_count(0);
    assert_eq!(
        rail.page.evaluate(RENAMES),
        json!([{ "projectId": PROJECT, "agentSessionId": "conversation-1", "name": "Typed name" }])
    );
}

fn rename_refused() {
    let rail = Rail::with_three();
    rail.set(json!({ "__mockCommandTerminalHistoryRefusal": { "rename": "refuse" } }));
    rail.start_rename("conversation-1");
    rail.field.fill("Refused name");
    rail.field.press("Enter");

    // The core was asked, so it is its answer that brings the old name back.
    let asked = || {
        rail.page
            .evaluate("() => window.__mockRenameCommandTerminalHistoryCalls?.length ?? 0")
    };
    poll(asked).to_be(1);
    let row = rail.row("conversation-1");
    expect(&row).to_contain_text("Conversation 1");
    expect(&row).not().to_contain_text("Refused name");
    expect(&rail.field).to_have_count(0);
}

fn rename_fails() {
    let rail = Rail::with_three();
    rail.set(json!({ "__mockCommandTerminalHistoryRefusal": {
        "rename": "reject",
        "message": "Error invoking remote method 'commandTerminalHistory:rename': Error: disk is full",
    } }));
    rail.start_rename("conversation-1");
    rail.field.fill("Lost name");
    rail.field.press("Enter");

    // The reason is a sentence, without what the message had around it.
    rail.expect_toast("Couldn't rename conversation", "Disk is full.");
    let row = rail.row("conversation-1");
    expect(&row).to_contain_text("Conversation 1");
    expect(&row).not().to_contain_text("Lost name");
}

fn remove_refused() {
    let rail = Rail::with_three();
    rail.set(json!({ "__mockCommandTerminalHistoryRefusal": { "remove": "refuse" } }));
    rail.remove("conversation-1");
    rail.expect_toast(
        "Couldn't remove conversation",
        "A terminal has this conversation open.",
    );
    rail.expect_not_removed("conversation-1");
}

fn remove_fails() {
    let rail = Rail::with_three();
    rail.set(json!({ "__mockCommandTerminalHistoryRefusal": {
        "remove": "reject",
        "message": "Error invoking remote method 'commandTerminalHistory:remove': Error: the store is locked",
    } }));
    rail.remove("conversation-2");
    rail.expect_toast("Couldn't remove conversation", "The store is locked.");
    rail.expect_not_removed("conversation-2");
}

fn slow_answer() {
    let rail = Rail::with_texts();
    rail.set(json!({ "__mockHoldCommandTerminalHistorySearchPerQuery": true }));
    rail.search.fill("apple");
    rail.wait_until_held("apple");
    // The second search has nothing to do with the first, and is answered before it.
    rail.search.fill("banana");
    rail.wait_until_held("banana");
    rail.release("banana");
    expect(&rail.row("by-banana")).to_be_visible();
    expect(&rail.searching).to_have_count(0);

    rail.release("apple");
    settle_frames(&rail.page, 2);
    expect(&rail.row("by-banana")).to_be_visible();
    expect(&rail.row("by-apple")).to_have_count(0);
    expect(&rail.searching).to_have_count(0);
}

fn shorter_search() {
    let rail = Rail::with_texts();
    rail.search.fill("apple");
    expect(&rail.search).to_have_value("apple");
    expect(&rail.row("by-apple").locator("mark")).to_have_text("apple");

    // The next answer never comes. The one before was for more letters, so it says nothing about fewer.
    rail.set(json!({ "__mockHoldCommandTerminalHistorySearch": true }));
    rail.search.fill("appl");
    expect(&rail.search).to_have_value("appl");
    expect(&rail.row("by-apple")).to_have_count(0);
    expect(&rail.searching).to_be_visible();
}

fn other_project() {
    let rail = Rail::open(&[
        include_str!("seeds/command_terminal_earlier.js"),
        &numbered(PROJECT, 2, "Alpha"),
        &numbered(OTHER_PROJECT, 2, "Beta"),
    ]);
    rail.search.fill("Alpha");
    expect(&rail.rows).to_have_count(2);
    expect(&rail.search).to_have_value("Alpha");

    // A switch closes the panel, and with it the list. This holds the panel open, so only the list itself can forget the search.
    rail.page.evaluate_with(
        "async (project) => {
          const { session, project: projects } = window.__zustandStores;
          session.subscribe((state) => {
            if (!state.commandBarVisible) session.setState({ commandBarVisible: true });
          });
          await projects.getState().openProject(project);
        }",
        OTHER_PROJECT,
    );
    expect(&rail.row("beta-1")).to_be_visible();
    expect(&rail.row("beta-2")).to_be_visible();
    expect(&rail.rows).to_have_count(2);
    expect(&rail.search).to_have_value("");
}
