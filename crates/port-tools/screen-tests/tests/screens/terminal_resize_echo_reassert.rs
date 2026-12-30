//! An agent draws for the size that its terminal has in the core. When that changes behind the back of the window that shows it, each line
//! wraps in the wrong place until the user pulls at the window. So the core says each new size, and the window that has the terminal
//! asks for its own back and loads the screen anew, without asking for ever.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, mark_first_output, open_app};
use crate::expect::{expect, poll};
use crate::layout_change::read_terminal_trace;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::fire_session_data;
use crate::values::{assert_matches, matches};

pub const FILE: File = File::free(&[
    (
        "Terminal width-drift echo re-assert > a disagreeing echo makes the mounted owner re-assert its grid once and repair the frame",
        repairs_the_screen,
    ),
    (
        "Terminal width-drift echo re-assert > a divergence that lands while a replay is in flight is healed once that replay settles",
        while_it_loads,
    ),
    (
        "Terminal width-drift echo re-assert > a divergence that lands while the terminal is parked is healed on reveal",
        while_it_is_hidden,
    ),
    (
        "Terminal width-drift echo re-assert > a divergence judged while visible then parked inside the re-assert debounce is healed on reveal",
        hidden_before_it_asks,
    ),
    (
        "Terminal width-drift echo re-assert > the echo of the terminal own grid is skipped in-sync: no resize, no replay",
        its_own_size,
    ),
    (
        "Terminal width-drift echo re-assert > repeated echoes of one divergence are bounded by the re-assert budget",
        asks_only_so_often,
    ),
    (
        "Terminal width-drift echo re-assert > main refusing a re-assert arms a time-stamped hold that skips every later echo",
        refused,
    ),
]);

const FIRST_SCREEN: &str = "INITIAL-SCROLLBACK-FRAME";
const REPAIRED_SCREEN: &str = "REPAIRED-AT-OWNER-WIDTH";
/// The rows of each wrong size.
const WRONG_ROWS: u32 = 15;

/// A size that the page asked the core for.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Resize {
    session_id: String,
    cols: u32,
    rows: u32,
}

/// The window of a task whose agent runs.
struct Owner {
    page: Page,
    dialog: Locator,
    /// The size that the terminal has in this window.
    size: Resize,
}

impl Owner {
    /// Opens it, and waits until nothing about its size is still to come.
    #[track_caller]
    fn open() -> Self {
        let agent = OneAgent {
            lane: Some("Code Review"),
            task: json!({ "base_branch": "main" }),
            ..OneAgent::default()
        };
        let how = Open {
            switches: TERMINAL_TEXT,
            size: Some(WINDOW),
            ..Open::default()
        };
        let page = open_app(&how, &[&agent.seed()]);
        page.wait_for_selector("text=Kangentic", 15_000);
        let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
        lane.wait_visible(15_000);

        // The core has a screen to load, which a test can change. It counts how often it is loaded, and can be made to wait.
        mark_first_output(&page, SESSION);
        page.evaluate_with(
            r"(screen) => {
              window.__screen = screen + '\r\n';
              window.__screenReads = 0;
              window.electronAPI.sessions.getScrollback = async () => {
                window.__screenReads += 1;
                await window.__screenGate;
                return window.__screen;
              };
            }",
            FIRST_SCREEN,
        );
        lane.locator("text=The one task").first().click();
        let dialog = page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(5_000);
        dialog
            .locator(".xterm-helper-textarea")
            .first()
            .wait_attached(10_000);

        let of_this_session = || {
            let mut sizes = asked_sizes(&page);
            sizes.retain(|size| size.session_id == SESSION);
            sizes
        };
        poll(|| text(&dialog))
            .timeout(10_000)
            .until(|text| text.contains(FIRST_SCREEN));
        poll(|| of_this_session().len()).until(|count| *count > 0);
        let size = of_this_session()
            .pop()
            .expect("the terminal has asked for its size");
        assert!(size.cols > 10, "{size:?}");
        assert!(size.rows > 5, "{size:?}");

        let owner = Self { page, dialog, size };
        owner.settle();
        owner.forget_sizes();
        owner
    }

    /// Waits until the page writes nothing more down about this terminal. As the window opens, its terminal still loads and the window
    /// still tells its size, and what the core says in that time is passed over.
    #[track_caller]
    fn settle(&self) {
        let mut before = None;
        let mut same = 0;
        let looks_that_agree = || {
            let count: usize = self.page.read(
                "(session) => window.__kangenticTerminalTrace().filter((one) => one.sessionId === session).length",
                SESSION,
            );
            same = if before == Some(count) { same + 1 } else { 0 };
            before = Some(count);
            same
        };
        poll(looks_that_agree)
            .timeout(10_000)
            .pauses(&[250])
            .until(|same| *same >= 2);
    }

    /// The window tells its own size now and then, which looks like asking for it back.
    #[track_caller]
    fn forget_sizes(&self) {
        self.page
            .evaluate("() => { window.electronAPI.sessions.__resizeCalls.length = 0; }");
    }

    #[track_caller]
    fn asked(&self) -> Vec<Resize> {
        asked_sizes(&self.page)
    }

    /// The core says that the terminal has another size.
    #[track_caller]
    fn say_size(&self, cols: u32, rows: u32) {
        self.page.evaluate_with(
            "([session, cols, rows]) => { window.__mockFirePtyResized(session, cols, rows, 'desktop'); }",
            json!([SESSION, cols, rows]),
        );
    }

    /// What the page wrote down of this kind, the oldest first. It shows that the page has dealt with a size also where it does nothing.
    #[track_caller]
    fn trace(&self, kind: &str) -> Vec<Value> {
        read_terminal_trace(&self.page, 0, &[kind])
            .into_iter()
            .filter(|event| event.session_id.as_deref() == Some(SESSION))
            .map(|event| event.detail)
            .collect()
    }

    /// What it made of each size that the core said.
    #[track_caller]
    fn echoes(&self) -> Vec<Value> {
        self.trace("pty-resize-echo")
    }

    /// Why it passed over each of them, or what it did.
    #[track_caller]
    fn decisions(&self) -> Vec<String> {
        let told = |echo: &Value| {
            let word = echo["reason"].as_str().or(echo["action"].as_str());
            word.unwrap_or_default().to_owned()
        };
        self.echoes().iter().map(told).collect()
    }

    #[track_caller]
    fn last_echo(&self) -> Value {
        self.echoes().pop().unwrap_or_default()
    }

    /// How often the terminal has loaded its screen.
    #[track_caller]
    fn screen_reads(&self) -> usize {
        self.page.read("() => window.__screenReads", Value::Null)
    }

    /// Back to the board, where the window shows again. The terminal judges what it passed over before, and asks for its own size.
    #[track_caller]
    fn show_and_expect_repair(&self, wrong_cols: u32) {
        self.page.get_by_test_id("view-toggle-board").click();
        expect(&self.dialog).to_be_visible();
        poll(|| self.last_echo())
            .timeout(10_000)
            .until(|echo| matches(echo, &judged_after_loading(wrong_cols)));
        poll(|| self.asked())
            .timeout(10_000)
            .until(|sizes| sizes.contains(&self.size));
    }
}

#[track_caller]
fn asked_sizes(page: &Page) -> Vec<Resize> {
    page.read(
        "() => window.electronAPI.sessions.__resizeCalls",
        Value::Null,
    )
}

#[track_caller]
fn text(dialog: &Locator) -> String {
    dialog.locator(".xterm").first().inner_text()
}

/// The line for a wrong size that is judged once more, as the terminal has loaded.
fn judged_after_loading(cols: u32) -> Value {
    json!({ "action": "reassert", "trigger": "replay-settle", "cols": cols, "rows": WRONG_ROWS })
}

fn repairs_the_screen() {
    let owner = Owner::open();
    let page = &owner.page;
    let wrong = owner.size.cols + 80;

    // The agent draws a line as wide as the wrong size. Its end lands in a row of its own, which is the fault that a user sees. What comes
    // while the terminal loads is dropped, so it is sent with each look.
    let start = format!("RULER-{wrong}-");
    let width = wrong as usize - 4;
    let ruler = format!("{start:.<width$}#END\r\n");
    let is_torn = || {
        fire_session_data(page, SESSION, &ruler);
        let text = text(&owner.dialog);
        let end = text.lines().find(|row| row.contains("#END"));
        end.is_some_and(|row| !row.contains("RULER-"))
    };
    poll(is_torn).timeout(10_000).pauses(&[250]).to_be(true);

    page.evaluate_with(
        r"(screen) => { window.__screen = screen + '\r\n'; }",
        REPAIRED_SCREEN,
    );
    owner.say_size(wrong, WRONG_ROWS);

    // Once, and its own size. To take the wrong one would also end the difference.
    poll(|| owner.asked())
        .timeout(10_000)
        .to_be(std::slice::from_ref(&owner.size));
    poll(|| text(&owner.dialog))
        .timeout(10_000)
        .until(|text| text.contains(REPAIRED_SCREEN));
    let text = text(&owner.dialog);
    assert!(!text.contains("#END"), "{text}");
}

/// The core says no size twice. One that comes at the wrong moment and is forgotten leaves the terminal wrong for good.
fn while_it_loads() {
    let owner = Owner::open();
    let page = &owner.page;
    page.evaluate(
        "() => { window.__screenGate = new Promise((resolve) => { window.__openScreenGate = resolve; }); }",
    );
    let reads_before = owner.screen_reads();

    // The first wrong size is mended as always, and the terminal then loads until the test lets it go on.
    owner.say_size(owner.size.cols + 80, WRONG_ROWS);
    poll(|| owner.screen_reads()).until(|reads| *reads > reads_before);
    assert_eq!(owner.asked(), std::slice::from_ref(&owner.size));

    let wrong = owner.size.cols + 40;
    owner.say_size(wrong, WRONG_ROWS);
    poll(|| owner.decisions()).to_be(["reassert", "replay-in-flight"]);

    page.evaluate("() => { window.__openScreenGate(); }");
    poll(|| owner.asked())
        .timeout(10_000)
        .to_be([owner.size.clone(), owner.size.clone()]);
    assert_matches(&owner.last_echo(), &judged_after_loading(wrong));
}

/// A terminal that nobody sees must not change its size in the core.
fn while_it_is_hidden() {
    let owner = Owner::open();
    let page = &owner.page;
    page.get_by_test_id("view-toggle-backlog").click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    owner.settle();
    owner.forget_sizes();

    let wrong = owner.size.cols + 80;
    owner.say_size(wrong, WRONG_ROWS);
    poll(|| owner.decisions()).to_be(["parked"]);
    let asked = owner.asked();
    assert!(asked.is_empty(), "{asked:?}");

    owner.show_and_expect_repair(wrong);
}

/// The terminal waits a moment before it asks. When it is hidden in that moment, it asks for nothing and must not forget it.
fn hidden_before_it_asks() {
    let owner = Owner::open();
    let page = &owner.page;
    let wrong = owner.size.cols + 80;
    // Both in one turn of the page, so that no timer can ring in between.
    page.evaluate_with(
        r#"([session, cols, rows]) => {
          window.__mockFirePtyResized(session, cols, rows, 'desktop');
          document.querySelector('[data-testid="view-toggle-backlog"]').click();
        }"#,
        json!([SESSION, wrong, WRONG_ROWS]),
    );
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();

    // It was still seen when the core said the size, and hidden when the time to ask came.
    let judged_at_once = json!([
        { "action": "reassert", "trigger": "echo", "cols": wrong, "rows": WRONG_ROWS },
    ]);
    poll(|| Value::Array(owner.echoes())).until(|echoes| matches(echoes, &judged_at_once));
    poll(|| owner.trace("echo-reassert-deferred")).to_be([json!({ "reason": "parked" })]);
    let asked = owner.asked();
    assert!(asked.is_empty(), "{asked:?}");

    owner.show_and_expect_repair(wrong);
}

fn its_own_size() {
    let owner = Owner::open();
    let reads_before = owner.screen_reads();
    let Resize { cols, rows, .. } = owner.size;
    owner.say_size(cols, rows);
    let passed_over =
        json!([{ "action": "skip", "reason": "in-sync", "cols": cols, "rows": rows }]);
    poll(|| Value::Array(owner.echoes())).until(|echoes| matches(echoes, &passed_over));

    let asked = owner.asked();
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(owner.screen_reads(), reads_before);
}

/// Two windows that both want their size would else take it from each other for ever.
fn asks_only_so_often() {
    let owner = Owner::open();
    // All in one turn of the page, so that no timer can ring in between. The two that count then ask once together.
    owner.page.evaluate_with(
        "([session, cols, rows]) => {
          for (let count = 0; count < 4; count += 1) window.__mockFirePtyResized(session, cols, rows, 'desktop');
        }",
        json!([SESSION, owner.size.cols + 80, WRONG_ROWS]),
    );
    let actions = || -> Vec<String> {
        let echoes = owner.echoes();
        let told = echoes.iter().map(|echo| echo["action"].as_str());
        // One without an action counts too.
        told.map(|action| action.unwrap_or_default().to_owned())
            .collect()
    };
    poll(actions).to_be(["reassert", "reassert", "skip", "skip"]);
    let decisions = owner.decisions();
    let capped = decisions.iter().filter(|why| *why == "attempt-cap").count();
    assert_eq!(capped, 2, "{decisions:?}");
    poll(|| owner.asked()).to_be(std::slice::from_ref(&owner.size));
}

/// The core refuses while a phone has the terminal in a small size. Then the window leaves it alone for a while, whatever sizes come.
fn refused() {
    let owner = Owner::open();
    // Only now, because the core would answer this to the first size of the window too.
    owner
        .page
        .evaluate("() => { window.__mockResizeResult = { colsChanged: false, refused: true }; }");
    let reads_before = owner.screen_reads();
    let refusals = || owner.trace("echo-reassert-refused");

    owner.say_size(owner.size.cols + 80, WRONG_ROWS);
    poll(|| refusals().len()).to_be(1_usize);
    let asked = owner.asked();
    assert_eq!(asked, std::slice::from_ref(&owner.size));
    let its_size = json!({ "cols": asked[0].cols, "rows": asked[0].rows });
    assert_eq!(refusals(), [its_size]);
    // There is nothing to load, because the terminal has the size of the phone still.
    assert_eq!(owner.screen_reads(), reads_before);

    let another = owner.size.cols + 40;
    owner.say_size(another, WRONG_ROWS);
    let held = json!([
        { "action": "reassert" },
        { "action": "skip", "reason": "refused-hold", "cols": another, "rows": WRONG_ROWS },
    ]);
    poll(|| Value::Array(owner.echoes())).until(|echoes| matches(echoes, &held));
    assert_eq!(owner.asked().len(), 1);
}
