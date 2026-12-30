//! What the agent of a task said last, on the card of the task, in the place of its description.
//!
//! The words stay in the store when an agent pauses or ends. The card then shows the description again, because nothing else on it
//! would say who wrote them. The setting Card Preview chooses between the last message, the last few and the description, and the
//! density of the cards how many lines there are.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded, wait_for_sessions};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "cardPreview: agent message trail on the board card > a card prints its description with no trail yet, with no session, and once its session is paused or has exited",
        descriptions,
    ),
    (
        "cardPreview: agent message trail on the board card > a pushed trail takes the slot with the newest message wrapped to three lines, and updates live",
        pushed_trail,
    ),
    (
        "cardPreview: agent message trail on the board card > the recent-messages option lists the newest lines, newest last, at every density",
        recent_messages,
    ),
    (
        "cardPreview: agent message trail on the board card > flipping Card Preview to the description swaps the slot with no reload, and back",
        preview_of_description,
    ),
    (
        "cardPreview: agent message trail on the board card > compact density shows exactly one line, trail or description, where it showed none before",
        densities,
    ),
    (
        "cardPreview: agent message trail on the board card > a live trail renders in the terminal well, and the description never does",
        terminal_well,
    ),
]);

const RUNNING: &str = "task-agent-trail-running";
const RUNNING_DESCRIPTION: &str =
    "Spike: measure whether a static demo build of the landing page is viable.";
const IDLE: &str = "task-agent-trail-no-session";
const IDLE_DESCRIPTION: &str =
    "Board Manager has no UI for transition actions, so a team edits JSON by hand.";
const PAUSED: &str = "task-agent-trail-paused";
const PAUSED_DESCRIPTION: &str =
    "Memory graph: an Obsidian-like node view over the conversation-memory index.";
const PAUSED_LINE: &str = "Parking this until the retrieval index lands.";
/// Its card is the short one of the Done list.
const DONE: &str = "task-agent-trail-compact";
const DONE_LINE: &str = "Merged PR #641 and fast-forwarded main.";

/// What the agent says, the oldest first.
const LINES: [&str; 5] = [
    "Read task #76 on the website board.",
    "Measured the landing slot: the hero box is 1120 by 700.",
    "Building the static frame from the marketing fixture.",
    "Running the capture now.",
    "The first PNG is 4.1 MB, so I am trimming the font subset.",
];

struct Board {
    page: Page,
}

impl Board {
    #[track_caller]
    fn open() -> Self {
        let page = launch_seeded(&fill(
            include_str!("seeds/task_card_agent_trail.js"),
            &[
                ("RUNNING", RUNNING),
                ("RUNNING_DESCRIPTION", RUNNING_DESCRIPTION),
                ("IDLE", IDLE),
                ("IDLE_DESCRIPTION", IDLE_DESCRIPTION),
                ("PAUSED", PAUSED),
                ("PAUSED_DESCRIPTION", PAUSED_DESCRIPTION),
                ("PAUSED_LINE", PAUSED_LINE),
                ("DONE", DONE),
                ("DONE_LINE", DONE_LINE),
            ],
        ));
        page.locator(r#"[data-swimlane-name="Executing"]"#)
            .wait_visible(15_000);
        // Their answer brings the words of all agents, and would take away what a test sends before it.
        wait_for_sessions(&page);
        Self { page }
    }

    /// The agent that runs has said all five.
    #[track_caller]
    fn open_with_trail() -> Self {
        let board = Self::open();
        board.say(&LINES);
        board.trail().wait_visible(5_000);
        board
    }

    fn card(&self, task: &str) -> Locator {
        self.page.locator(&format!(r#"[data-task-id="{task}"]"#))
    }

    fn trail(&self) -> Locator {
        trail_of(&self.card(RUNNING))
    }

    /// The core sends all that an agent has said each time, and the card asks for nothing.
    #[track_caller]
    fn say(&self, lines: &[&str]) {
        self.page.evaluate_with(
            "([session, texts]) => {
              window.__mockFireMessageTrail(session, texts.map((text, place) => ({ uuid: `a${place}`, ts: place + 1, text })));
            }",
            json!([format!("session-{RUNNING}"), lines]),
        );
    }

    /// Writes settings the way the Task tab does.
    #[track_caller]
    fn configure(&self, settings: &Value) {
        self.page.evaluate_with(
            "(settings) => window.__zustandStores.config.getState().updateConfig(settings)",
            settings,
        );
    }
}

fn trail_of(card: &Locator) -> Locator {
    card.get_by_test_id("task-card-trail")
}

fn description_of(card: &Locator) -> Locator {
    card.get_by_test_id("task-card-description")
}

/// The lines lie in a box of a fixed height, and that one in the frame.
fn lines_of(trail: &Locator) -> Locator {
    trail.locator("> div > div")
}

#[track_caller]
fn expect_line_count(trail: &Locator, count: &str) {
    expect(trail).to_have_attribute("data-lines", count);
}

/// How far the slot begins below the row of the title.
#[track_caller]
fn gap_under_title(card: &Locator, slot: &str) -> f64 {
    let gap = card.evaluate_with(
        "(card, slot) => {
          const slotElement = card.querySelector(`[data-testid=\"${slot}\"]`);
          // The words of an agent have a box around them that keeps the gap.
          const box = slot === 'task-card-trail' ? slotElement.parentElement : slotElement;
          return box.getBoundingClientRect().top - card.querySelector('[data-card-title-row]').getBoundingClientRect().bottom;
        }",
        slot,
    );
    gap.as_f64().expect("a number of pixels")
}

fn descriptions() {
    let board = Board::open();
    let running = board.card(RUNNING);
    expect(&running).to_be_visible();
    expect(&description_of(&running)).to_have_text(RUNNING_DESCRIPTION);
    expect(&trail_of(&running)).to_have_count(0);

    let idle = board.card(IDLE);
    expect(&description_of(&idle)).to_have_text(IDLE_DESCRIPTION);
    expect(&trail_of(&idle)).to_have_count(0);

    // The store has the words, so it is the card that leaves them out.
    let held: Vec<String> = board.page.read(
        "(session) => (window.__zustandStores.session.getState().sessionMessageTrails[session] ?? []).map((entry) => entry.text)",
        format!("session-{PAUSED}"),
    );
    assert!(held.iter().any(|text| text == PAUSED_LINE), "{held:?}");
    let paused = board.card(PAUSED);
    expect(&paused).to_be_visible();
    expect(&trail_of(&paused)).to_have_count(0);
    expect(&description_of(&paused)).to_have_text(PAUSED_DESCRIPTION);

    expect(&board.page.locator(r#"[data-swimlane-name="Done"]"#))
        .timeout(10_000)
        .to_be_visible();
    let done = board.card(DONE);
    expect(&done.get_by_test_id("compact-title")).to_be_visible();
    expect(&trail_of(&done)).to_have_count(0);
    expect(&description_of(&done)).to_be_visible();
    expect(&done).not().to_contain_text(DONE_LINE);
}

fn pushed_trail() {
    let board = Board::open();
    let (card, trail) = (board.card(RUNNING), board.trail());
    board.say(&LINES[..4]);
    expect(&trail).to_be_visible();
    expect(&trail).to_have_attribute("data-mode", "latest");
    expect_line_count(&trail, "3");
    expect(&lines_of(&trail)).to_have_texts(&[LINES[3]]);
    expect(&lines_of(&trail)).to_have_class(pattern("line-clamp-3", ""));
    expect(&description_of(&card)).to_have_count(0);
    let gap = gap_under_title(&card, "task-card-trail");
    assert!(gap > 5.0, "{gap}");
    assert!(gap < 7.5, "{gap}");

    board.say(&LINES);
    expect(&lines_of(&trail)).to_have_texts(&[LINES[4]]);
}

fn recent_messages() {
    let board = Board::open_with_trail();
    let trail = board.trail();
    board.configure(&json!({ "cardPreview": "agent-messages" }));
    expect(&trail).to_have_attribute("data-mode", "lines");
    expect_line_count(&trail, "3");
    expect(&lines_of(&trail)).to_have_texts(&LINES[2..]);

    board.configure(&json!({ "cardDensity": "comfortable" }));
    expect_line_count(&trail, "5");
    expect(&lines_of(&trail)).to_have_count(5);
    board.configure(&json!({ "cardDensity": "compact" }));
    expect_line_count(&trail, "1");
    expect(&lines_of(&trail)).to_have_texts(&[LINES[4]]);

    // A task without an agent keeps its description with this preview too.
    expect(&trail).to_have_attribute("data-mode", "lines");
    let idle = board.card(IDLE);
    expect(&description_of(&idle)).to_have_text(IDLE_DESCRIPTION);
    expect(&trail_of(&idle)).to_have_count(0);

    board.configure(&json!({ "cardDensity": "default" }));
    board.configure(&json!({ "cardPreview": "agent-latest-message" }));
    expect(&trail).to_have_attribute("data-mode", "latest");
}

fn preview_of_description() {
    let board = Board::open_with_trail();
    let (card, trail) = (board.card(RUNNING), board.trail());
    expect(&trail).to_be_visible();
    board.configure(&json!({ "cardPreview": "description" }));
    expect(&description_of(&card)).to_have_text(RUNNING_DESCRIPTION);
    expect(&trail).to_have_count(0);
    board.configure(&json!({ "cardPreview": "agent-latest-message" }));
    expect(&trail).to_be_visible();
    expect(&description_of(&card)).to_have_count(0);
}

fn densities() {
    let board = Board::open_with_trail();
    let trail = board.trail();
    board.configure(&json!({ "cardDensity": "compact" }));
    expect_line_count(&trail, "1");
    expect(&lines_of(&trail)).to_have_texts(&[LINES[4]]);
    expect(&lines_of(&trail)).to_have_class(pattern("truncate", ""));

    let idle = board.card(IDLE);
    expect(&description_of(&idle)).to_have_text(IDLE_DESCRIPTION);
    expect(&description_of(&idle)).to_have_class(pattern("truncate", ""));
    let gap = gap_under_title(&idle, "task-card-description");
    assert!(gap > 3.0, "{gap}");
    assert!(gap < 5.0, "{gap}");

    board.configure(&json!({ "cardDensity": "comfortable" }));
    expect_line_count(&trail, "5");
    expect(&lines_of(&trail)).to_have_class(pattern("line-clamp-5", ""));
    board.configure(&json!({ "cardDensity": "default" }));
    expect_line_count(&trail, "3");
    expect(&lines_of(&trail)).to_have_class(pattern("line-clamp-3", ""));
}

/// The frame and the letters are what tells the words of the agent from those of the task.
fn terminal_well() {
    let board = Board::open_with_trail();
    let trail = board.trail();
    expect(&trail).to_be_visible();
    expect(&trail).to_have_attribute("data-terminal", "true");
    expect(&trail).to_have_class(pattern("font-mono", ""));
    expect(&trail).to_have_class(pattern(r"bg-surface-hover\/50", ""));
    expect(&trail).to_have_css("font-family", pattern("mono", "i"));

    let description = description_of(&board.card(IDLE));
    expect(&description)
        .not()
        .to_have_class(pattern("font-mono", ""));
    expect(&description)
        .not()
        .to_have_class(pattern("bg-surface-hover", ""));
}
