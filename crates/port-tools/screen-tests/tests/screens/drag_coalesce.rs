//! While a card is in the hand, the other cards go on telling what their agents do. None of them may change its height then, because
//! that alone makes the drag measure the column again.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "spawn-progress updates apply to another card DURING an active board drag",
    applies_during_a_drag,
)]);

const DRAGGED: &str = "Drag me smoothly";
const STARTING: &str = "Starting task";

#[track_caller]
fn id_of(page: &Page, title: &str) -> String {
    page.read(
        "(title) => window.__zustandStores.board.getState().tasks.find((task) => task.title === title).id",
        title,
    )
}

fn applies_during_a_drag() {
    let page = launch_page();
    create_project(&page, "Two cards");
    create_task(&page, DRAGGED, "");
    create_task(&page, STARTING, "");
    let starting = id_of(&page, STARTING);
    let say = |step: &str| {
        page.evaluate_with(
            "({ task, step }) => { window.__mockFireSpawnProgress(task, step); }",
            json!({ "task": starting, "step": step }),
        );
    };
    // The card is drawn from this.
    let shown = || -> Value {
        page.evaluate_with(
            "(task) => window.__zustandStores.session.getState().spawnProgress[task] ?? null",
            &starting,
        )
    };

    say("Creating worktree...");
    poll(shown).timeout(2_000).to_be("Creating worktree...");

    let dragged = page.locator(&format!("[data-task-id=\"{}\"]", id_of(&page, DRAGGED)));
    let place = dragged.bounding_box();
    let (x, y) = (place.x + place.width / 2.0, place.y + place.height / 2.0);
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 12.0, y, 3);
    let held = page.locator(".drag-overlay").having_text(DRAGGED);
    expect(&held).timeout(2_000).to_be_visible();

    let card = page.locator(&format!("[data-task-id=\"{starting}\"]"));
    let before = card.bounding_box().height;
    assert!(before > 0.0, "the card has no height");
    say("Starting agent...");
    poll(shown).timeout(2_000).to_be("Starting agent...");
    let during = card.bounding_box().height;
    assert!((during - before).abs() <= 1.0, "{before}, then {during}");
    expect(&held).to_be_visible();

    page.mouse_up();
    held.wait_detached(15_000);
    assert_eq!(shown(), "Starting agent...");
}
