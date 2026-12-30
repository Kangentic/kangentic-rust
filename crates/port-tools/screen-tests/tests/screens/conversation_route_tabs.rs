//! The tabs of a conversation: All, and one for each column that the task was in, with only what was said there. Who opens the window can
//! ask for a tab. When the names have no room, all tabs but the chosen one are icons.
use serde::Serialize;
use serde_json::{Value, json};

use super::conversation_viewer::conversations::{
    CLIPBOARD, ask_for, ask_for_turn, clipboard, seeded,
};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Conversation window Route tabs > a Route of two or more columns shows All and then each column, in route order",
        one_tab_a_column,
    ),
    (
        "Conversation window Route tabs > a column tab keeps only that column's stays, each opened by its date, and search names the column",
        only_one_column,
    ),
    (
        "Conversation window Route tabs > a column the agent never worked in keeps its tab and says why it is empty",
        empty_column,
    ),
    (
        "Conversation window Route tabs > Copy copies the tab on screen, its stays as headings",
        copies_a_column,
    ),
    (
        "Conversation window Route tabs > a Route of one column shows no tab row, the window as it always was",
        one_column,
    ),
    (
        "Conversation window Route tabs > an open asking for a column switches the window that is already open, never a second one",
        switches_the_open_window,
    ),
    (
        "Conversation window Route tabs > an open request reads the route again, so a column added by a move that wrote no turn gets its tab",
        reads_the_route_again,
    ),
    (
        "Conversation window Route tabs > a running task's window gains a tab when the task moves and its next turn lands, with no open request",
        gains_a_tab,
    ),
    (
        "Conversation window Route tabs > a column the window has not read yet switches straight to it, never through All",
        switches_straight,
    ),
    (
        "Conversation window Route tabs > a scroll-to-turn request (a search hit) shows All, where every turn is",
        turn_of_the_search,
    ),
    (
        "Conversation window Route tabs > when the names do not fit, every tab but the selected one shows its icon, named on hover; more room brings the names back",
        names_do_not_fit,
    ),
    (
        "Conversation window Route tabs > a column an isolated session ran in ends in the Split icon on its tab and its divider in All",
        isolated_column,
    ),
    (
        "Conversation window Route tabs > the Split icon goes with the name when a tab shrinks to its icon",
        split_icon_goes_with_the_name,
    ),
    (
        "Conversation window Route tabs > Split icons that arrive after the row was measured to fit widen the names, so the row re-measures and falls back to icons",
        split_icons_come_late,
    ),
    (
        "Conversation window Route tabs > a poll that changes only which columns ran an isolated session repaints the tabs and dividers",
        only_the_sessions_change,
    ),
    (
        "Conversation window Route tabs > a first route read that fails shows the whole conversation with no tab row",
        first_read_fails,
    ),
    (
        "Conversation window Route tabs > a later route read that fails keeps the tab row and the tab on screen",
        later_read_fails,
    ),
    (
        "Conversation window Route tabs > a scroll target set on the window itself (a Knowledge Graph source row) switches it to All",
        turn_of_the_window,
    ),
    (
        "Conversation window Route tabs > an open request that names no tab leaves the window on the tab it shows",
        names_no_tab,
    ),
    (
        "Conversation window Route tabs > a running task's first move adds the tab row without remounting the conversation",
        keeps_the_view,
    ),
    (
        "Conversation window Route tabs > a tab chosen from a long route is scrolled into the row when even the icons overflow it",
        scrolls_to_the_tab,
    ),
    (
        "Conversation window Route tabs > once the row is icons only, a width between the icons and the names keeps it so, and the names return only with room for them all",
        width_in_between,
    ),
    (
        "Conversation window Route tabs > Copy on All copies every turn, each column move written as a heading",
        copies_all,
    ),
]);

const SESSION: &str = "session-tabs";
const EXECUTING: &str = "lane-executing";
const REVIEW: &str = "lane-review";
const MERGE: &str = "lane-merge";

/// A column with its id, its name, and the minutes at which the task came there.
type Column = (&'static str, &'static str, &'static [u64]);
/// The task came back to Executing after its review. In Merge the agent said nothing.
const ROUTE: &[Column] = &[
    (EXECUTING, "Executing", &[0, 30]),
    (REVIEW, "Code Review", &[20]),
    (MERGE, "Merge", &[50]),
];
const ONE_COLUMN: &[Column] = &[(EXECUTING, "Executing", &[0])];
const TABS: &[&str] = &["All", "Executing", "Code Review", "Merge"];

/// The turns that the conversation has when it opens.
const SEEDED: &[&str] = &[
    "turn-before",
    "turn-first",
    "turn-boundary",
    "turn-review",
    "turn-second",
];
/// The page asks for news every two and a half seconds.
const NEWS: u64 = 8_000;
/// A window of the app in which the names of eight columns have no room.
const SMALL: Option<(u32, u32)> = Some((1280, 800));

/// Eight columns, `lane-wide-0` to `lane-wide-7`, with the task in each for five minutes.
fn wide_route() -> Vec<(String, &'static str, [usize; 1])> {
    [
        "Planning",
        "Design Review",
        "Executing",
        "Code Review",
        "Security Review",
        "Testing",
        "Staging Deploy",
        "Merge Train",
    ]
    .into_iter()
    .enumerate()
    .map(|(place, name)| (format!("lane-wide-{place}"), name, [place * 5]))
    .collect()
}

struct Conversation {
    page: Page,
    /// The row with the tabs. The list in it is what can be too narrow.
    row: Locator,
    list: Locator,
    /// The lines that say where the task came to a column.
    dividers: Locator,
}

impl Conversation {
    #[track_caller]
    fn launch(route: impl Serialize) -> Self {
        Self::launch_as(route, &[], OneAgent::default())
    }

    #[track_caller]
    fn launch_in(size: Option<(u32, u32)>, route: impl Serialize, isolated: &[&str]) -> Self {
        let how = OneAgent {
            size,
            ..OneAgent::default()
        };
        Self::launch_as(route, isolated, how)
    }

    #[track_caller]
    fn launch_to_copy() -> Self {
        let how = OneAgent {
            permissions: CLIPBOARD,
            ..OneAgent::default()
        };
        Self::launch_as(ROUTE, &[], how)
    }

    /// Takes the size and the permissions from `how`.
    #[track_caller]
    fn launch_as(route: impl Serialize, isolated: &[&str], how: OneAgent) -> Self {
        let seed = include_str!("seeds/conversation_route_tabs.js");
        let begin = format!("window.__begin({}, {});", json!(route), json!(isolated));
        let page = OneAgent {
            size: how.size,
            permissions: how.permissions,
            ..seeded(&format!("{seed}\n{begin}"))
        }
        .launch();
        let row = page.get_by_test_id("conversation-route-tabs");
        Self {
            list: row.get_by_role(&Role::of("tablist")),
            row,
            dividers: page.get_by_test_id("conversation-row-route-divider"),
            page,
        }
    }

    /// Asks for the conversation without naming a tab.
    #[track_caller]
    fn open(&self) {
        ask_for(&self.page, SESSION, &Value::Null);
        expect(&self.page.get_by_test_id("conversation-window")).to_be_visible();
    }

    /// Asks for the tab of this column, as a click on a column of the route does elsewhere in the app.
    #[track_caller]
    fn open_at(&self, column: &str) {
        ask_for(&self.page, SESSION, &json!({ "swimlaneId": column }));
        expect(&self.page.get_by_test_id("conversation-window")).to_be_visible();
    }

    /// The tab of a column, or `all`.
    fn tab(&self, column: &str) -> Locator {
        self.page
            .get_by_test_id(&format!("conversation-route-tabs-{column}"))
    }

    /// The icon that says a column had a session of its own.
    fn split_icon(&self, column: &str) -> Locator {
        self.tab(column).get_by_test_id("isolated-icon")
    }

    #[track_caller]
    fn expect_tabs(&self, names: &[&str]) {
        expect(&self.row.get_by_role(&Role::of("tab"))).to_have_texts(names);
    }

    #[track_caller]
    fn expect_selected(&self, column: &str) {
        expect(&self.tab(column)).to_have_attribute("aria-selected", "true");
    }

    #[track_caller]
    fn expect_only_icons(&self, is_so: bool) {
        expect(&self.list).to_have_attribute("data-fit-icons-only", is_so.to_string().as_str());
    }

    #[track_caller]
    fn expect_words(&self, words: &str) {
        expect(&self.page.get_by_text(words)).to_be_visible();
    }

    #[track_caller]
    fn expect_no_words(&self, words: &str) {
        expect(&self.page.get_by_text(words)).to_have_count(0);
    }

    #[track_caller]
    fn expect_one_window(&self) {
        expect(&self.page.get_by_test_id("conversation-window")).to_have_count(1);
    }

    #[track_caller]
    fn set_route(&self, route: &[Column]) {
        self.page
            .evaluate_with("(route) => { window.__setRoute(route); }", route);
    }

    /// The agent runs, and the page finds these turns when it asks the next time.
    #[track_caller]
    fn go_on(&self, revision: u64, turns: &[&str], has_isolated: bool) {
        self.page.evaluate_with(
            "([revision, turns, hasIsolated]) => { window.__goOn(revision, turns, hasIsolated); }",
            json!([revision, turns, has_isolated]),
        );
    }

    /// The task moves to its review, where the agent says something.
    #[track_caller]
    fn move_to_review(&self) {
        self.set_route(&ROUTE[..2]);
        self.go_on(2, &["turn-first", "turn-review"], false);
    }

    #[track_caller]
    fn fail_route_reads(&self) {
        self.page.evaluate("() => { window.__failRoute(); }");
    }

    #[track_caller]
    fn expect_failed_read(&self) {
        poll(|| self.page.read::<usize>("() => window.__failedReads", ()))
            .until(|reads| *reads > 0);
    }

    /// Lets a test choose how wide the list is, and first gives it room for everything. Right after the window opens the list may not
    /// be there yet.
    #[track_caller]
    fn make_room(&self) {
        expect(&self.list).to_be_visible();
        self.row.evaluate(
            r#"(row) => {
              const list = row.querySelector('[role="tablist"]');
              row.style.width = '3000px';
              const padding = row.offsetWidth - list.clientWidth;
              window.__setListWidth = (width) => {
                row.style.width = `${width + padding}px`;
                return list.clientWidth;
              };
            }"#,
        );
    }

    /// Gives the list this width, and says which one it has then.
    #[track_caller]
    fn set_list_width(&self, width: f64) -> f64 {
        self.page
            .read("(width) => window.__setListWidth(width)", width)
    }

    /// How much room all tabs take. By these properties and not by a box, which is smaller while the window grows as it comes.
    #[track_caller]
    fn width_of_tabs(&self) -> f64 {
        let width = self.row.evaluate(
            r#"(row) => {
              const tabs = [...row.querySelectorAll('[role="tab"]')];
              const last = tabs.at(-1);
              return last.offsetLeft + last.offsetWidth - tabs[0].offsetLeft;
            }"#,
        );
        width.as_f64().expect("a number of pixels")
    }

    /// Copies what the window shows, and has it.
    #[track_caller]
    fn copy(&self) -> String {
        let button = self
            .page
            .get_by_test_id("conversation-copy-markdown-button");
        button.click();
        expect(&button.locator(".lucide-check")).to_be_visible();
        clipboard(&self.page)
    }
}

fn one_tab_a_column() {
    let conversation = Conversation::launch(ROUTE);
    conversation.open();
    conversation.expect_tabs(TABS);
    conversation.expect_selected("all");
}

fn only_one_column() {
    let conversation = Conversation::launch(ROUTE);
    conversation.open();
    conversation.tab(EXECUTING).click();
    conversation.expect_selected(EXECUTING);
    conversation.expect_words("EXEC_ONE");
    conversation.expect_words("EXEC_TWO");
    conversation.expect_no_words("REVIEW_ONE");
    conversation.expect_no_words("BEFORE_THE_LOG");
    expect(&conversation.dividers).to_have_count(2);
    expect(
        &conversation
            .page
            .get_by_test_id("conversation-search-input"),
    )
    .to_have_attribute("placeholder", "Search Executing");
}

fn empty_column() {
    let conversation = Conversation::launch(ROUTE);
    conversation.open();
    conversation.tab(MERGE).click();
    let empty = conversation.page.get_by_test_id("conversation-route-empty");
    expect(&empty).to_contain_text("No conversation in Merge");
    expect(&empty).to_contain_text("The agent did not run while the task was in Merge.");
}

fn copies_a_column() {
    let conversation = Conversation::launch_to_copy();
    conversation.open_at(REVIEW);
    conversation.expect_words("REVIEW_ONE");
    let copied = conversation.copy();
    assert!(copied.contains("REVIEW_ONE"), "{copied}");
    assert!(!copied.contains("EXEC_ONE"), "{copied}");
    assert!(copied.contains("## "), "{copied}");
}

fn one_column() {
    let conversation = Conversation::launch(ONE_COLUMN);
    conversation.open();
    conversation.expect_words("EXEC_ONE");
    expect(&conversation.row).to_have_count(0);
    expect(&conversation.dividers).to_have_count(0);
}

fn switches_the_open_window() {
    let conversation = Conversation::launch(ROUTE);
    conversation.open_at(REVIEW);
    conversation.expect_selected(REVIEW);
    conversation.open_at(EXECUTING);
    conversation.expect_selected(EXECUTING);
    conversation.expect_one_window();

    // The same question once more, after somebody chose another tab by hand.
    conversation.tab("all").click();
    conversation.open_at(EXECUTING);
    conversation.expect_selected(EXECUTING);
}

fn reads_the_route_again() {
    let conversation = Conversation::launch(ONE_COLUMN);
    conversation.open();
    conversation.expect_words("EXEC_ONE");
    expect(&conversation.row).to_have_count(0);

    // The conversation is over, so no new turn makes the page ask where the task was.
    conversation.set_route(ROUTE);
    conversation.open_at(REVIEW);
    conversation.expect_selected(REVIEW);
    conversation.expect_words("REVIEW_ONE");
    conversation.expect_one_window();
}

fn gains_a_tab() {
    let conversation = Conversation::launch(ONE_COLUMN);
    conversation.go_on(1, &["turn-first"], false);
    conversation.open();
    conversation.expect_words("EXEC_ONE");
    expect(&conversation.row).to_have_count(0);

    conversation.move_to_review();
    expect(&conversation.tab(REVIEW))
        .timeout(NEWS)
        .to_be_visible();
    conversation.expect_selected("all");
    expect(&conversation.dividers).to_have_texts(&["Executing", "Code Review"]);
}

fn switches_straight() {
    let conversation = Conversation::launch(&ROUTE[..2]);
    let page = &conversation.page;
    conversation.open_at(EXECUTING);
    conversation.expect_selected(EXECUTING);

    // The task goes on to Merge, and the page has to wait a little for the answer. It writes down each tab that is ever chosen, because
    // a way through All would be over a moment later.
    conversation.set_route(ROUTE);
    page.evaluate(
        r#"() => {
          const { sessions } = window.electronAPI;
          const read = sessions.getTaskRoute.bind(sessions);
          sessions.getTaskRoute = async (...input) => {
            await new Promise((resolve) => setTimeout(resolve, 400));
            return read(...input);
          };
          window.__selectedTabs = [];
          const note = () => {
            const tab = document.querySelector('[data-testid^="conversation-route-tabs-"][aria-selected="true"]');
            const id = tab?.dataset.testid ?? 'none';
            if (window.__selectedTabs.at(-1) !== id) window.__selectedTabs.push(id);
          };
          note();
          new MutationObserver(note).observe(document.body, {
            subtree: true, childList: true, attributes: true, attributeFilter: ['aria-selected'],
          });
        }"#,
    );
    conversation.open_at(MERGE);
    conversation.expect_selected(MERGE);
    let selected: Vec<String> = page.read("() => window.__selectedTabs", ());
    assert_eq!(
        selected,
        [
            "conversation-route-tabs-lane-executing",
            "conversation-route-tabs-lane-merge"
        ]
    );
}

fn turn_of_the_search() {
    let conversation = Conversation::launch(ROUTE);
    conversation.open_at(EXECUTING);
    conversation.expect_selected(EXECUTING);
    conversation.expect_words("EXEC_ONE");
    conversation.expect_no_words("REVIEW_ONE");

    ask_for_turn(&conversation.page, SESSION, "turn-review");
    conversation.expect_selected("all");
    conversation.expect_words("REVIEW_ONE");
}

fn names_do_not_fit() {
    let conversation = Conversation::launch_in(SMALL, wide_route(), &[]);
    conversation.open_at("lane-wide-3");
    conversation.expect_only_icons(true);
    expect(&conversation.tab("lane-wide-3")).to_have_text("Code Review");
    // Without its name the tab still says what it is.
    let other = conversation.tab("lane-wide-6");
    expect(&other).to_have_text("");
    expect(&other).to_have_accessible_name("Staging Deploy");

    conversation
        .page
        .locator(r#"[data-testid^="conversation-maximize-"]"#)
        .click();
    conversation.expect_only_icons(false);
    expect(&other).to_have_text("Staging Deploy");
}

fn isolated_column() {
    let conversation = Conversation::launch_in(None, ROUTE, &[REVIEW]);
    conversation.open();
    let icon = conversation.split_icon(REVIEW);
    expect(&icon).to_have_count(1);
    expect(&icon).to_have_accessible_name("Isolated session");
    for column in ["all", EXECUTING, MERGE] {
        expect(&conversation.split_icon(column)).to_have_count(0);
    }
    // The icon adds no words.
    conversation.expect_tabs(TABS);
    let dividers = &conversation.dividers;
    expect(dividers).to_have_texts(&["Executing", "Code Review", "Executing"]);
    let icon_in = |place: usize| dividers.nth(place).get_by_test_id("isolated-icon");
    expect(&icon_in(1)).to_have_count(1);
    expect(&icon_in(0)).to_have_count(0);
    expect(&icon_in(2)).to_have_count(0);

    // In the tab of a column the lines have only a date, and the tab has the icon already.
    conversation.tab(REVIEW).click();
    expect(dividers).to_have_count(1);
    expect(&dividers.get_by_test_id("isolated-icon")).to_have_count(0);
}

fn split_icon_goes_with_the_name() {
    let conversation = Conversation::launch_in(SMALL, wide_route(), &["lane-wide-3"]);
    conversation.open_at("lane-wide-0");
    conversation.expect_only_icons(true);
    let tab = conversation.tab("lane-wide-3");
    let icon = conversation.split_icon("lane-wide-3");
    expect(&tab).to_have_text("");
    expect(&icon).to_have_count(0);

    conversation.open_at("lane-wide-3");
    expect(&tab).to_have_text("Code Review");
    expect(&icon).to_have_count(1);
}

fn split_icons_come_late() {
    // The page has to ask for news on top of all else.
    set_timeout(30_000);
    // Four icons, so that they need much more room than the names alone.
    let isolated = ["lane-wide-1", "lane-wide-3", "lane-wide-5", "lane-wide-6"];
    let conversation = Conversation::launch_in(SMALL, wide_route(), &isolated);
    conversation.go_on(1, SEEDED, false);
    conversation.open_at("lane-wide-3");
    let icon = conversation.split_icon("lane-wide-3");
    conversation.expect_selected("lane-wide-3");
    expect(&icon).to_have_count(0);

    // The names just fit. They are measured, because each computer has other fonts.
    conversation.make_room();
    conversation.expect_only_icons(false);
    let names = conversation.width_of_tabs();
    let narrow = conversation.set_list_width(names + 4.0);
    assert!(narrow >= names);
    settle_frames(&conversation.page, 6);
    conversation.expect_only_icons(false);

    // From here on the row keeps its width, so only its tabs can make it measure again.
    let with_late: Vec<&str> = SEEDED.iter().copied().chain(["turn-late"]).collect();
    conversation.go_on(2, &with_late, true);
    // The chosen tab has its name and its icon either way, so this icon says that the news has come.
    expect(&icon).timeout(NEWS).to_have_count(1);
    conversation.expect_only_icons(true);
    expect(&conversation.tab("lane-wide-6")).to_have_text("");

    // The names with their icons do need far more than the row had.
    conversation.set_list_width(3_000.0);
    conversation.expect_only_icons(false);
    assert!(conversation.width_of_tabs() > narrow + 40.0);
}

fn only_the_sessions_change() {
    set_timeout(30_000);
    let conversation = Conversation::launch_in(None, ROUTE, &[REVIEW]);
    conversation.go_on(1, SEEDED, false);
    conversation.open();
    expect(&conversation.tab(REVIEW)).to_be_visible();
    expect(&conversation.page.get_by_test_id("isolated-icon")).to_have_count(0);

    // The same turns, and one session more.
    conversation.go_on(2, SEEDED, true);
    expect(&conversation.split_icon(REVIEW))
        .timeout(NEWS)
        .to_have_count(1);
    let divider = conversation.dividers.nth(1);
    expect(&divider.get_by_test_id("isolated-icon")).to_have_count(1);
}

fn first_read_fails() {
    let conversation = Conversation::launch(ROUTE);
    conversation.fail_route_reads();
    conversation.open();
    conversation.expect_failed_read();
    for words in ["BEFORE_THE_LOG", "EXEC_ONE", "REVIEW_ONE", "EXEC_TWO"] {
        conversation.expect_words(words);
    }
    let window = conversation.page.get_by_test_id("conversation-window");
    expect(&window.locator(".animate-spin")).to_have_count(0);
    expect(&conversation.row).to_have_count(0);
    expect(&conversation.dividers).to_have_count(0);
}

fn later_read_fails() {
    let conversation = Conversation::launch(ROUTE);
    conversation.open_at(REVIEW);
    conversation.expect_tabs(TABS);
    conversation.expect_selected(REVIEW);

    conversation.fail_route_reads();
    conversation.open_at(EXECUTING);
    conversation.expect_failed_read();
    // Two frames later the page has drawn what it makes of that.
    settle_frames(&conversation.page, 2);
    conversation.expect_tabs(TABS);
    conversation.expect_selected(EXECUTING);
    conversation.expect_words("EXEC_ONE");
    conversation.expect_no_words("REVIEW_ONE");
}

fn turn_of_the_window() {
    let conversation = Conversation::launch(ROUTE);
    let page = &conversation.page;
    conversation.open_at(EXECUTING);
    conversation.expect_selected(EXECUTING);
    conversation.expect_no_words("REVIEW_ONE");

    // The knowledge graph gives the turn to the window itself, and not to the store that the search uses.
    page.evaluate_with(
        "(session) => {
          window.__zustandStores.window.getState().openWindow({
            kind: 'conversation', anchor: session, sessionId: session, title: 'Conversation', scrollToTurnUuid: 'turn-review',
          });
        }",
        SESSION,
    );
    conversation.expect_selected("all");
    conversation.expect_words("REVIEW_ONE");
    conversation.expect_one_window();
    assert_eq!(
        page.evaluate("() => window.__zustandStores.session.getState().scrollToTurnUuid"),
        Value::Null
    );
}

fn names_no_tab() {
    let conversation = Conversation::launch(ROUTE);
    let page = &conversation.page;
    // The page reports each time that it opens a conversation, also one that is open already.
    page.evaluate(
        "() => {
          window.__opens = 0;
          const { analytics } = window.electronAPI;
          const report = analytics.trackFeatureUsed.bind(analytics);
          analytics.trackFeatureUsed = (feature) => {
            if (feature === 'conversation_viewer') window.__opens += 1;
            return report(feature);
          };
        }",
    );
    let opens = || page.read::<usize>("() => window.__opens", ());
    conversation.open_at(REVIEW);
    conversation.expect_selected(REVIEW);
    poll(opens).until(|count| *count > 0);
    let before = opens();

    conversation.open();
    poll(opens).until(|count| *count > before);
    settle_frames(page, 2);
    conversation.expect_selected(REVIEW);
    conversation.expect_words("REVIEW_ONE");
    conversation.expect_no_words("EXEC_ONE");
    conversation.expect_one_window();
}

fn keeps_the_view() {
    let conversation = Conversation::launch(ONE_COLUMN);
    conversation.go_on(1, &["turn-first"], false);
    conversation.open();
    conversation.expect_words("EXEC_ONE");
    expect(&conversation.row).to_have_count(0);
    // What is typed here is in the view alone, so a view that is made anew has lost it.
    let search = conversation
        .page
        .get_by_test_id("conversation-search-input");
    search.fill("EXEC");
    expect(&search).to_have_value("EXEC");

    conversation.move_to_review();
    expect(&conversation.tab(REVIEW))
        .timeout(NEWS)
        .to_be_visible();
    conversation.expect_selected("all");
    conversation.expect_words("REVIEW_ONE");
    expect(&search).to_have_value("EXEC");
}

fn scrolls_to_the_tab() {
    let route: Vec<(String, String, [usize; 1])> = (0..14)
        .map(|place| {
            let name = format!("Stage {:02}", place + 1);
            (format!("lane-long-{place}"), name, [place * 5])
        })
        .collect();
    let conversation = Conversation::launch_in(SMALL, route, &[]);
    conversation.open_at("lane-long-0");
    // Not even fourteen icons have room in this.
    conversation
        .row
        .evaluate("(row) => { row.style.width = '360px'; }");
    conversation.expect_only_icons(true);
    let list = &conversation.list;
    poll(|| list.evaluate("(list) => list.scrollWidth > list.clientWidth")).to_be(true);

    // Neither a click nor the focus, because the browser itself would scroll to the tab then.
    conversation.open_at("lane-long-13");
    conversation.expect_selected("lane-long-13");
    conversation.expect_only_icons(true);
    // How far the tab lies outside. Two pixels are for rounding.
    let last = conversation.tab("lane-long-13");
    let outside = || -> f64 {
        let outside = last.evaluate(
            r#"(tab) => {
              const [box, list] = [tab, tab.closest('[role="tablist"]')].map((one) => one.getBoundingClientRect());
              return Math.max(list.left - box.left, box.right - list.right);
            }"#,
        );
        outside.as_f64().expect("a number of pixels")
    };
    poll(outside).until(|pixels| *pixels <= 2.0);
}

fn width_in_between() {
    let conversation = Conversation::launch_in(SMALL, wide_route(), &[]);
    let page = &conversation.page;
    conversation.open_at("lane-wide-3");
    conversation.make_room();
    conversation.expect_only_icons(false);
    let names = conversation.width_of_tabs();

    // Each change is written down. A row that goes to the names and back in one frame looks at the end as if it had not moved.
    conversation.list.evaluate(
        "(list) => {
          const read = () => list.getAttribute('data-fit-icons-only') ?? 'none';
          window.__fits = [read()];
          new MutationObserver(() => { window.__fits.push(read()); })
            .observe(list, { attributes: true, attributeFilter: ['data-fit-icons-only'] });
        }",
    );
    let fits = || page.read::<Vec<String>>("() => window.__fits", ());

    conversation.set_list_width(names - 40.0);
    conversation.expect_only_icons(true);
    settle_frames(page, 6);
    assert_eq!(fits(), ["false", "true"]);
    let icons = conversation.width_of_tabs();
    assert!(names - icons > 80.0);

    // Enough for the icons, and too little for the names.
    let width = conversation.set_list_width(((names + icons) / 2.0).round());
    assert!(width > icons + 20.0);
    assert!(width < names - 20.0);
    settle_frames(page, 6);
    conversation.expect_only_icons(true);
    assert_eq!(fits(), ["false", "true"]);

    // Four pixels more than the names need, because both measures are rounded.
    conversation.set_list_width(names + 4.0);
    conversation.expect_only_icons(false);
}

fn copies_all() {
    let conversation = Conversation::launch_to_copy();
    conversation.open();
    conversation.expect_selected("all");
    expect(&conversation.dividers).to_have_texts(&["Executing", "Code Review", "Executing"]);
    let copied = conversation.copy();

    // All turns in their order, with a heading wherever the task came to a column. A place that is not there is less than any other.
    let place = |words: &str| copied.find(words);
    let first_stay = place("## Executing");
    let review = place("## Code Review");
    let mut stays = copied.match_indices("## Executing");
    let second_stay = stays.nth(1).map(|(place, _)| place);
    assert!(place("BEFORE_THE_LOG").is_some());
    assert!(place("BEFORE_THE_LOG") < first_stay);
    assert!(first_stay < place("EXEC_ONE"));
    assert!(place("EXEC_ONE") < review);
    assert!(review < place("REVIEW_ONE"));
    assert!(place("REVIEW_ONE") < second_stay);
    assert!(second_stay < place("EXEC_TWO"));
    assert_eq!(copied.matches("## Executing").count(), 2);
    // A session that begins with a move has no heading of its own, and neither has a column without turns.
    assert!(!copied.contains("## New session"));
    assert!(!copied.contains("## Merge"));
}
