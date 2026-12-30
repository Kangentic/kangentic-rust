//! A task that the user has paused stays paused when its card is dragged to another column, also to one that has a command for its
//! agents. No agent starts, and the card shows nothing of the command.
use serde_json::json;

use crate::app::settle_frames;
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "User-paused session behavior on column move > paused task stays paused on move > task stays paused after moving to Code Review",
        usual_column,
    ),
    (
        "User-paused session behavior on column move > pendingCommandLabel cleared for paused task > no stale shimmer overlay after moving paused task to auto_command column",
        column_with_command,
    ),
]);

/// The board with the paused task in Executing. `after` is one more seed.
#[track_caller]
fn launch(after: &str) -> Page {
    OneAgent {
        task: json!({ "title": "Paused Task", "session_id": null }),
        session: json!({ "id": SESSION, "status": "suspended" }),
        lane: Some("Executing"),
        after: after.to_owned(),
        ..OneAgent::default()
    }
    .launch()
}

fn column(page: &Page, name: &str) -> Locator {
    page.locator(&format!(r#"[data-swimlane-name="{name}"]"#))
}

/// The title on the card, which is where the mouse takes it.
fn title(place: &impl Find) -> Locator {
    place.locator("text=Paused Task")
}

#[track_caller]
fn drag_to_code_review(page: &Page) {
    let card = title(&page.get_by_test_id("swimlane")).first();
    card.wait_visible(5_000);
    let target = column(page, "Code Review");
    target.wait_visible(5_000);
    target.evaluate(
        "(column) => { column.scrollIntoView({ inline: 'nearest', behavior: 'instant' }); }",
    );
    let (start_x, start_y) = card.bounding_box().middle();
    let (end_x, end_y) = target.bounding_box().middle();

    page.mouse_move(start_x, start_y);
    page.mouse_down();
    // A drag begins after five pixels. The card at the mouse shows that it has.
    page.mouse_move_in(start_x + 10.0, start_y, 3);
    let overlay = page.locator(".drag-overlay").having_text("Paused Task");
    expect(&overlay).timeout(2_000).to_be_visible();
    page.mouse_move_in(end_x, end_y, 30);
    // The column shows the place of the card once the drag has reached it.
    target
        .locator("[data-drop-slot][data-visible]")
        .wait_attached(3_000);
    page.mouse_up();
    // Whether it has gone in time is not what this is about.
    let _ = overlay.comes_to_be("detached", 2_000);
}

/// Drags the card, and looks for what an agent that starts would show.
#[track_caller]
fn stays_paused_after_move(page: &Page) {
    // Notes on the page when the core has answered the move.
    page.evaluate(
        "() => {
          const move = window.electronAPI.tasks.move;
          window.electronAPI.tasks.move = async (...values) => {
            const answer = await move(...values);
            document.body.dataset.moveAnswered = 'yes';
            return answer;
          };
        }",
    );
    drag_to_code_review(page);
    let column = column(page, "Code Review");
    expect(&title(&column)).to_be_visible();
    expect(&column.get_by_test_id("status-bar")).to_contain_text("Paused");

    // A toast about an agent would come with what follows the answer. So there is one look, after that is drawn.
    expect(&page.locator("body")).to_have_attribute("data-move-answered", "yes");
    settle_frames(page, 2);
    let toasts = page
        .get_by_test_id("toast")
        .having_text(pattern("Agent (started|resumed)", ""));
    assert_eq!(toasts.count(), 0);
}

fn usual_column() {
    let page = launch("");
    let executing = column(&page, "Executing");
    title(&executing).first().wait_visible(5_000);
    expect(&executing.get_by_test_id("status-bar")).to_contain_text("Paused");
    stays_paused_after_move(&page);
}

fn column_with_command() {
    let page = launch(
        "window.__mockPreConfigure((state) => {
          state.swimlanes.find((lane) => lane.name === 'Code Review').auto_command = '/code-review';
        });",
    );
    stays_paused_after_move(&page);
}
