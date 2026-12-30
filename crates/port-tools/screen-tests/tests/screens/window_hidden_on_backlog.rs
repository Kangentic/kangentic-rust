//! A task window belongs to the board. Without this it would lie over the backlog, or be torn down with its terminal when the user
//! only looks at the backlog.
use serde_json::json;

use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Window layer: hidden over Backlog, restored on Board > task-detail window stays attached but hidden on Backlog, and reappears on Board",
    hides_and_comes_back,
)]);

fn hides_and_comes_back() {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "title": "Live Agent Task",
            "worktree_path": "/mock/worktrees/window-backlog-hide",
            "branch_name": "feature/window-backlog-hide",
            "base_branch": "main",
        }),
        ..OneAgent::default()
    }
    .launch();
    let column = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    column.locator("text=Live Agent Task").first().click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    expect(&window).to_be_visible();

    page.get_by_test_id("view-toggle-backlog").click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    expect(&column).not().to_be_visible();
    expect(&window).to_be_attached();

    // `visibility: hidden` would stop the page in a Browser pane from drawing, and an agent could take no picture of it. So the layer
    // is only transparent, which counts as visible, and `inert` is what keeps the pointer away.
    let overlay = page.get_by_test_id("window-overlay");
    expect(&overlay).to_have_css("opacity", "0");
    expect(&overlay).to_have_attribute("inert", "");
    expect(&overlay).to_have_css("visibility", "visible");
    let takes_the_pointer = window.evaluate(
        "(element) => {
          const box = element.getBoundingClientRect();
          const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
          return hit !== null && element.contains(hit);
        }",
    );
    assert_eq!(takes_the_pointer, false);

    let still_runs = page.evaluate_with(
        "(id) => {
          const sessions = window.__zustandStores.session.getState().sessions;
          return sessions.find((session) => session.id === id)?.status === 'running';
        }",
        SESSION,
    );
    assert_eq!(still_runs, true);

    page.get_by_test_id("view-toggle-board").click();
    expect(&column).to_be_visible();
    expect(&overlay).to_have_css("opacity", "1");
    expect(&overlay).not().to_have_attribute("inert", "");
    expect(&window).to_be_visible();
}
