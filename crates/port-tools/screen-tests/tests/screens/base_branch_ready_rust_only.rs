//! What a task starts from is fetched before it starts: when its card is picked up, and when somebody opens New Task. The core decides
//! whether it really fetches, and has tests of its own. 0.74.0 begins that fetch when the card is dropped.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Page, unexpected_errors};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a card that is picked up and an opened New Task say that a task will start",
    says_what_will_start,
)]);

fn asked(page: &Page) -> Value {
    page.evaluate("() => window.__mockReadyBaseBranchCalls ?? []")
}

fn says_what_will_start() {
    let page = launch_page();
    create_project(&page, "Ready");
    create_task(&page, "Starts soon", "");
    let [project, task] = [
        "project.getState().currentProject",
        "board.getState().tasks[0]",
    ]
    .map(|part| page.evaluate(&format!("() => window.__zustandStores.{part}.id")));
    // The form that made the card was opened once.
    let of_form = json!({ "projectId": project, "taskId": null });
    poll(|| asked(&page)).timeout(2_000).to_be(json!([of_form]));

    let card = page
        .locator(r#"[data-swimlane-name="To Do"] [data-task-id]"#)
        .having_text("Starts soon");
    let place = card.bounding_box();
    let (x, y) = (place.x + place.width / 2.0, place.y + place.height / 2.0);
    page.mouse_move(x, y);
    page.mouse_down();
    // A press alone opens the task and starts nothing.
    assert_eq!(asked(&page), json!([of_form]));
    page.mouse_move_in(x + 12.0, y, 3);
    let held = page.locator(".drag-overlay").having_text("Starts soon");
    expect(&held).timeout(2_000).to_be_visible();
    let of_card = json!({ "projectId": project, "taskId": task });
    poll(|| asked(&page))
        .timeout(2_000)
        .to_be(json!([of_form, of_card]));
    page.mouse_up();
    held.wait_detached(15_000);
    assert_eq!(unexpected_errors(), [""; 0]);
}
