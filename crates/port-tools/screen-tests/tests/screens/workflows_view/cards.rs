//! The cards on the canvas: their menu, which is that of the board, the color of their border, and the strip that shows how far each task
//! has come.
use serde_json::json;

use super::{
    OTHER_DONE_COLOR, OTHER_PROJECT, RUNNING, View, across_boards, running_seed, seed_with_agent,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::page_errors;

const PAUSE_FIRST: &str = "Pause the workflow to move tasks.";
const REMOVE_FIRST: &str = "Remove #414 from Usage budgets first.";
/// The color that the board gives to Executing.
const EXECUTING: &str = "#3b82f6";

impl View {
    /// Right-clicks a card, and gives back the menu.
    #[track_caller]
    fn open_menu(&self, key: &str) -> Locator {
        self.card(key).right_click();
        self.by_id("workflow-card-menu")
    }

    /// The color that the open board gives to its `todo` or its `done` column.
    #[track_caller]
    fn column_color(&self, role: &str) -> String {
        self.page.read(
            "async (role) => (await window.electronAPI.swimlanes.list()).find((lane) => lane.role === role)?.color ?? ''",
            role,
        )
    }

    #[track_caller]
    fn expect_border_width(&self, key: &str) {
        expect(&self.card(key)).to_have_css("border-top-width", "1px");
    }

    #[track_caller]
    fn expect_border_color(&self, key: &str, color: &str) {
        expect(&self.card(key)).to_have_css("border-top-color", color);
    }
}

/// The workflow alone moves a card that waits in To Do.
pub fn menu() {
    let view = View::running();
    let menu = view.open_menu("t419");
    let open_on_board = menu.get_by_test_id("workflow-card-menu-open-on-board");
    expect(&menu).to_be_visible();
    expect(&open_on_board).to_be_visible();
    // The canvas draws all links, so there is nothing to show.
    expect(&menu.get_by_test_id("context-show-workflow-links")).to_have_count(0);
    let to_review = menu
        .get_by_test_id("context-move-to")
        .having_text("Code Review");
    expect(&to_review).to_have_accessible_description(PAUSE_FIRST);
    expect(&menu.get_by_test_id("context-archive-task")).to_have_attribute("aria-disabled", "true");

    // A task in To Do opens on its form.
    open_on_board.click();
    expect(&view.by_id("workflows-page")).to_have_count(0);
    let todo = view.page.locator(r#"[data-swimlane-name="To Do"]"#);
    expect(&todo.first()).to_be_visible();
    let title = view
        .by_id("task-detail-dialog")
        .locator(r#"input[placeholder="Task title"]"#);
    expect(&title).to_have_value("Phone alert at 80 percent");
}

/// #414 is in Executing and no agent runs, so it is the user's to move.
pub fn menu_of_stopped() {
    let view = View::running();
    let menu = view.open_menu("t414");
    expect(&menu).to_be_visible();
    let move_to = |column: &str| menu.get_by_test_id("context-move-to").having_text(column);
    for column in ["Code Review", "Testing"] {
        expect(&move_to(column))
            .not()
            .to_have_attribute("aria-disabled", "true");
    }
    expect(&move_to("To Do")).to_have_accessible_description(PAUSE_FIRST);
    for id in ["context-send-to-backlog", "context-archive-task"] {
        expect(&menu.get_by_test_id(id)).to_have_accessible_description(REMOVE_FIRST);
    }
}

/// Delete ends the agent of the task first. Here that fails, as it does for a terminal that has gone already.
pub fn delete_refused() {
    let mut seed = seed_with_agent("t414");
    seed.config["skipDeleteConfirm"] = json!(true);
    let view = View::open(&seed, RUNNING);
    view.page.evaluate(
        "() => {
          window.__unhandledRejections = [];
          window.__killCalls = [];
          window.addEventListener('unhandledrejection', (event) => { window.__unhandledRejections.push(String(event.reason)); });
          const { sessions } = window.electronAPI;
          const kill = sessions.kill;
          sessions.kill = async (id) => {
            window.__killCalls.push(id);
            if (window.__killCalls.length === 1) throw new Error('The session did not stop');
            return kill(id);
          };
        }",
    );

    let menu = view.open_menu("t414");
    expect(&menu).to_be_visible();
    menu.get_by_test_id("context-delete-task").click();

    let title = "Couldn't delete task";
    let toast = view.by_id("toast").having_text(title);
    expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("\"Refuse to spawn past the hard cap\": The session did not stop.");
    // The delete asked once for the end of this session. That failed, and nothing was deleted.
    let ended = view.page.evaluate("() => window.__killCalls");
    assert_eq!(ended, json!(["sess-t414"]));
    let deletes = view
        .page
        .evaluate("() => window.__mockTaskDeleteCallCount?.t414 ?? 0");
    assert_eq!(deletes, 0);
    let is_there = view.page.evaluate(
        "async () => (await window.electronAPI.tasks.list()).some((task) => task.id === 't414')",
    );
    assert_eq!(is_there, true);
    expect(&view.card("t414")).to_be_visible();
    // The browser tells of a promise that nobody caught in another way than of an error.
    let rejections = view.page.evaluate("() => window.__unhandledRejections");
    assert_eq!(rejections, json!([]));
    assert_eq!(page_errors(), Vec::<String>::new());
}

pub fn delete_on_other_board() {
    let mut seed = across_boards();
    seed.config["skipDeleteConfirm"] = json!(true);
    let view = View::open(&seed, RUNNING);
    view.page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          const deleteTask = tasks.delete;
          window.__deletes = [];
          tasks.delete = (task, project) => {
            window.__deletes.push([task, project]);
            return deleteTask(task, project);
          };
        }",
    );
    let menu = view.open_menu("t420");
    menu.get_by_test_id("context-delete-task").click();
    let deletes = || view.page.evaluate("() => window.__deletes");
    poll(deletes).to_be(json!([["t420", OTHER_PROJECT]]));
}

/// The answer of the core is held, so that the task is seen waiting before the project fails to open.
pub fn other_board_stays_shut() {
    let view = View::open(&across_boards(), RUNNING);
    let waiting_task = || {
        view.page
            .evaluate("() => window.__zustandStores.session.getState()._pendingOpenTaskId")
    };
    view.page.evaluate(
        "() => {
          window.electronAPI.projects.open = () => new Promise((_resolve, reject) => {
            window.__refuseOpen = () => reject(new Error('The project folder is locked'));
          });
        }",
    );
    view.open_menu("t420");
    view.by_id("workflow-card-menu-open-on-board").click();
    poll(waiting_task).to_be("t420");
    view.page.evaluate("() => { window.__refuseOpen(); }");
    poll(waiting_task).to_be(json!(null));
}

pub fn planned_has_no_menu() {
    let view = View::draft();
    let menu = view.open_menu("task-1");
    view.expect_selected("task-1", true);
    expect(&menu).to_have_count(0);
}

pub fn borders() {
    let view = View::running();
    let done = view.column_color("done");
    assert_ne!(done, "");
    let done = view.computed(&done);
    let selected = view.color("accent");

    // The workflow opens on #411. The border is all that says it is selected.
    view.expect_selected("t411", true);
    view.expect_border_width("t411");
    view.expect_border_color("t411", &selected);
    expect(&view.card("t411")).to_have_css("box-shadow", "none");
    view.expect_border_width("t412");
    view.expect_border_color("t412", &done);
    view.expect_border_color("t415", &view.color("edge"));

    // Another selection takes the border along.
    view.card("t414").click();
    view.expect_selected("t414", true);
    view.expect_border_color("t414", &selected);
    view.expect_border_width("t414");
    expect(&view.card("t414")).to_have_css("box-shadow", "none");
    view.expect_border_width("t411");
    view.expect_border_color("t411", &done);
}

/// The board shows such a column as a dot in its color, and so does the phone.
pub fn column_without_icon() {
    let mut seed = running_seed();
    seed.columns = json!({ "Executing": { "icon": null } });
    let view = View::open(&seed, RUNNING);
    let strip = |key: &str| view.card(key).get_by_test_id("workflow-card-strip");
    let dot = strip("t414")
        .get_by_test_id("workflow-step-marker")
        .get_by_test_id("column-glyph-dot");
    expect(&dot).to_have_count(1);
    // It is a dot of 8 pixels in a box as wide as an icon.
    expect(&dot).to_have_css("width", "12px");
    expect(&dot.locator("span")).to_have_css("width", "8px");
    expect(&dot.locator("span")).to_have_css("background-color", view.computed(EXECUTING));

    // #413 is in Merge, which has an icon.
    let merge = strip("t413");
    expect(&merge.get_by_test_id("column-glyph-dot")).to_have_count(0);
    expect(&merge.locator("svg").first()).to_be_visible();

    // The route in the inspector does the same.
    view.card("t414").click();
    let dot_in_route = |column: &str| view.route_row(column).get_by_test_id("column-glyph-dot");
    expect(&dot_in_route("Executing")).to_have_count(1);
    expect(&dot_in_route("Merge")).to_have_count(0);
}

/// The strip has the same stops for the whole life of a task: To Do, its route, and Done. The one where the task is has the mark of its
/// column. Those behind are grey, and those ahead have the colors of their columns.
pub fn journey() {
    let view = View::running();
    let strip = view.card("t414").get_by_test_id("workflow-card-strip");
    expect(&strip).not().to_contain_text("Executing");
    let marker = strip.get_by_test_id("workflow-step-marker");
    expect(&marker).to_have_attribute("data-step-state", "current");
    expect(&marker).to_have_attribute("aria-label", "Executing: now");
    let tint = view.computed(&format!("color-mix(in srgb, {EXECUTING} 18%, transparent)"));
    expect(&marker).to_have_css("background-color", tint);
    expect(&marker.locator("svg")).to_have_css("color", view.computed(EXECUTING));
    // To Do and Planning are behind it.
    let passed = strip.locator(r#"[data-step-state="done"]"#);
    expect(&passed).to_have_count(2);
    expect(&passed.first()).to_have_attribute("data-step-end", "todo");
    let faint = view.color("fg-faint");
    for place in 0..2 {
        let stop = passed.nth(place);
        expect(&stop).to_have_css("background-color", &faint);
        expect(&stop).to_have_css("opacity", "0.55");
    }
    let ahead = strip.locator(r#"[data-step-state="ahead"]"#);
    expect(&ahead.last()).to_have_attribute("data-step-end", "done");
    let done = view.column_color("done");
    let done_ahead = view.computed(&format!("color-mix(in srgb, {done} 45%, transparent)"));
    expect(&ahead.last()).to_have_css("background-color", done_ahead);

    // This one has all of it ahead.
    let track = view.card("t415").get_by_test_id("workflow-step-track");
    let marker = track.get_by_test_id("workflow-step-marker");
    expect(&marker).to_have_attribute("data-step-end", "todo");
    expect(&marker).to_have_attribute("aria-label", "To Do: now");
    let todo = view.computed(&view.column_color("todo"));
    expect(&marker.locator("svg")).to_have_css("color", todo);
    expect(&track.locator(r#"[data-step-state="done"]"#)).to_have_count(0);
    expect(&track.locator("[data-step-state]").last()).to_have_attribute("data-step-end", "done");
    expect(&view.card("t415").get_by_test_id("workflow-card-strip"))
        .not()
        .to_contain_text("To Do");

    // And this one has nothing ahead.
    let track = view.card("t411").get_by_test_id("workflow-step-track");
    let marker = track.get_by_test_id("workflow-step-marker");
    expect(&marker).to_have_attribute("data-step-end", "done");
    expect(&marker).to_have_attribute("aria-label", "Done: now");
    expect(&marker.locator("svg")).to_have_css("color", view.computed(&done));
    expect(&track.locator(r#"[data-step-state="ahead"]"#)).to_have_count(0);
}

pub fn done_on_other_board() {
    let view = View::open(&across_boards(), RUNNING);
    let home = view.column_color("done");
    assert_ne!(home, OTHER_DONE_COLOR);
    let other = view.computed(OTHER_DONE_COLOR);
    let home = view.computed(&home);
    // #411 is selected. #412 is done here, and #420 on the other board.
    view.expect_selected("t411", true);
    view.expect_border_width("t420");
    view.expect_border_color("t420", &other);
    view.expect_border_color("t412", &home);

    // The route in the inspector ends in the Done of the same board.
    let mark = view
        .by_id("workflow-route-done")
        .locator(".lucide-circle-check-big");
    for (key, color) in [("t420", &other), ("t412", &home)] {
        view.card(key).click();
        expect(&mark).to_have_css("color", color);
    }
}
