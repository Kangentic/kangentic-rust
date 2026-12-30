//! The cover over a Command Terminal that starts. It stays until the core says that the agent is on screen, so nobody sees the prompt of
//! the shell before it. The terminal lies below it from the start, because its size has to be right before the agent draws.
//!
//! The mock has nothing that was said before, so all that a terminal shows here was written to it live.
use serde_json::json;

use super::command_terminal_rail::launch_project;
use crate::app::{mark_first_output, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::{fire_session_data, open_command_terminal, usual_window};

pub const FILE: File = File::free(&[
    (
        "the overlay holds through the usage seed and the shell, and lifts on first output",
        lifts_on_first_output,
    ),
    (
        "the window draws the overlay while the spawn is in flight, then the pane takes it over",
        while_it_starts,
    ),
    (
        "a pane that mounts with the agent already on screen never draws the overlay and replays once",
        agent_was_there_first,
    ),
]);

/// The session that the seed gives.
const SESSION: &str = "session-launch-overlay";
const COVER: &str = r#"[data-testid="launch-overlay"]"#;
const LABEL: &str = "Starting Command Terminal...";
/// The fill of a terminal as the app comes, and not that of the theme.
const TERMINAL_FILL: &str = "rgb(12, 12, 12)";
/// What the shell prints below the cover.
const SHELL_PROMPT: &str = r"PS C:\Users\dev\project> ";
/// What the agent prints. It shares no word with the prompt.
const AGENT_OUTPUT: &str = "agent frame ready";
/// What the start of a terminal may take.
const START: u64 = 8_000;

struct App {
    page: Page,
    window: Locator,
    /// The part of the window with the terminal. It is there once there is a session.
    pane: Locator,
    /// The text in the terminal.
    rows: Locator,
}

impl App {
    /// Opens the panel. With `is_held` its terminal does not start before `release_start`.
    #[track_caller]
    fn open(is_held: bool) -> Self {
        let how = Open {
            switches: TERMINAL_TEXT,
            ..usual_window()
        };
        let hold = format!("window.__holdSpawn = {is_held};");
        let seed = include_str!("seeds/command_terminal_launch_overlay.js");
        let page = launch_project(&how, &[&hold, seed]);
        open_command_terminal(&page);
        let window = page.get_by_test_id("command-terminal-window");
        expect(&window).to_be_visible();
        let pane = window.get_by_test_id("command-bar-terminal-pane");
        Self {
            page,
            rows: pane.locator(".xterm-rows"),
            window,
            pane,
        }
    }

    #[track_caller]
    fn release_start(&self) {
        self.page.evaluate("() => { window.__releaseSpawn(); }");
    }

    #[track_caller]
    fn expect_session(&self) {
        expect(&self.pane)
            .timeout(START)
            .to_have_attribute("data-session-id", SESSION);
    }

    /// The terminal is there, and has told the core its size.
    #[track_caller]
    fn wait_for_terminal(&self) {
        expect(&self.pane.locator(".xterm-helper-textarea").first())
            .timeout(START)
            .to_be_attached();
        let has_size = || {
            self.page.evaluate_with(
                "(session) => window.electronAPI.sessions.__resizeCalls.some((call) => call.sessionId === session)",
                SESSION,
            )
        };
        poll(has_size).timeout(START).to_be(true);
    }

    #[track_caller]
    fn print(&self, text: &str) {
        fire_session_data(&self.page, SESSION, text);
    }

    /// The bytes that the page is done with, whether it wrote them or dropped them.
    #[track_caller]
    fn acked_bytes(&self) -> usize {
        self.page
            .read("(session) => window.__ackedBytes[session] ?? 0", SESSION)
    }

    /// How often the page asked what the terminal had said before, to draw it again.
    #[track_caller]
    fn replays(&self) -> usize {
        self.page.read(
            "(session) => (window.__mockScrollbackCalls ?? []).filter((call) => call.sessionId === session).length",
            SESSION,
        )
    }

    #[track_caller]
    fn is_agent_marked(&self) -> bool {
        self.page.read(
            "(session) => window.__zustandStores.session.getState().sessionFirstOutput[session] === true",
            SESSION,
        )
    }

    /// Counts from now on each cover that comes into the pane or leaves it, also one that is there for a single frame.
    #[track_caller]
    fn watch_covers(&self) {
        self.page.evaluate_with(
            "([pane, cover]) => {
              let count = 0;
              const holds = (node, selector) => node instanceof Element
                && (node.matches(selector) || node.querySelector(selector) !== null);
              const inspect = (records) => {
                for (const { target, addedNodes, removedNodes } of records) {
                  const isInPane = target instanceof Element && target.closest(pane) !== null;
                  for (const node of addedNodes) {
                    if (holds(node, isInPane ? cover : pane + ' ' + cover)) count += 1;
                  }
                  for (const node of isInPane ? removedNodes : []) {
                    if (holds(node, cover)) count += 1;
                  }
                }
              };
              const observer = new MutationObserver(inspect);
              observer.observe(document.body, { childList: true, subtree: true });
              window.__coversSeen = () => {
                inspect(observer.takeRecords());
                return count;
              };
            }",
            json!([r#"[data-testid="command-bar-terminal-pane"]"#, COVER]),
        );
    }

    #[track_caller]
    fn covers_seen(&self) -> usize {
        self.page.read("() => window.__coversSeen()", ())
    }
}

/// The one cover, with its words.
#[track_caller]
fn expect_cover(cover: &Locator) {
    expect(cover).to_be_visible();
    expect(cover).to_contain_text(LABEL);
    expect(cover).to_have_count(1);
}

#[track_caller]
fn expect_terminal_fill(cover: &Locator) {
    let fill = cover.evaluate("(element) => getComputedStyle(element).backgroundColor");
    assert_eq!(fill, TERMINAL_FILL);
}

fn lifts_on_first_output() {
    let app = App::open(false);
    app.expect_session();
    let cover = app.pane.locator(COVER);
    expect(&cover).to_be_visible();
    app.wait_for_terminal();

    // A start already knows its model. That it is on screen shows that the window has drawn since.
    app.page.evaluate_with(
        "([session, usage]) => { window.__zustandStores.session.getState().updateUsage(session, usage); }",
        json!([SESSION, {
            "model": { "id": "claude-haiku", "displayName": "Haiku" },
            "contextWindow": {
                "usedPercentage": 0, "usedTokens": 0, "cacheTokens": 0,
                "totalInputTokens": 0, "totalOutputTokens": 0, "contextWindowSize": 200_000,
            },
            "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
        }]),
    );
    expect(&app.window.get_by_test_id("usage-bar")).to_contain_text("Haiku");
    expect(&cover).to_be_visible();

    // The prompt of the shell is dropped. The look comes only after the page is done with it and has drawn, else it would find nothing
    // in any case.
    app.print(SHELL_PROMPT);
    poll(|| app.acked_bytes()).until(|bytes| *bytes >= SHELL_PROMPT.len());
    settle_frames(&app.page, 2);
    expect(&cover).to_be_visible();
    expect(&app.rows).not().to_contain_text("PS C:");
    // Below the cover the terminal does not ask what was said before. It does so as the cover lifts.
    let replays = app.replays();
    assert_eq!(replays, 0);

    mark_first_output(&app.page, SESSION);
    expect(&cover).to_be_hidden();
    expect(&app.window.locator(COVER)).to_have_count(0);
    poll(|| app.replays()).until(|count| *count > replays);
    settle_frames(&app.page, 2);
    expect(&app.rows).not().to_contain_text("PS C:");

    // From now on nothing is dropped.
    app.print(AGENT_OUTPUT);
    expect(&app.rows).to_contain_text(AGENT_OUTPUT);
}

fn while_it_starts() {
    let app = App::open(true);
    // Without a session there is no pane, so the cover is the window's.
    let in_window = app.window.locator(COVER);
    expect_cover(&in_window);
    expect(&app.pane).to_have_count(0);
    expect_terminal_fill(&in_window);

    app.watch_covers();
    app.release_start();

    // Now the pane has it, and there is still only one.
    app.expect_session();
    let in_pane = app.pane.locator(COVER);
    expect_cover(&in_pane);
    expect_terminal_fill(&in_pane);
    expect(&in_window).to_have_count(1);
    // So the watch does see a cover, and its zero in the next case means something.
    assert!(app.covers_seen() > 0);
}

fn agent_was_there_first() {
    let app = App::open(true);
    // The core can say that the agent is on screen before it has answered the start.
    expect(&app.pane).to_have_count(0);
    mark_first_output(&app.page, SESSION);
    assert!(app.is_agent_marked());

    app.watch_covers();
    app.release_start();
    app.expect_session();
    app.wait_for_terminal();
    assert!(app.is_agent_marked());
    expect(&app.pane.locator(COVER)).to_have_count(0);
    expect(&app.window.locator(COVER)).to_have_count(0);

    // What comes while the terminal asks what was said before is kept until that is drawn. So with this text on screen, a second
    // question would have been counted.
    app.print(AGENT_OUTPUT);
    expect(&app.rows).to_contain_text(AGENT_OUTPUT);
    assert_eq!(app.replays(), 1);
    assert_eq!(app.covers_seen(), 0);
}
