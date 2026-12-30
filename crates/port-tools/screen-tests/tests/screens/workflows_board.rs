//! The tasks of a workflow on the board. Without these tests a person can drag a task away while the workflow moves it, is not told why a
//! move was refused, or no longer sees on a card what it belongs to, what it waits for and how to get to its workflow.
use serde_json::{Value, json};

use crate::app::computed_color;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::workflow_seed::{PROJECT, WorkflowSeed, links};

mod cards;
mod drawn_links;
mod loading;
mod menu;
mod moves;
mod panel;
mod resting;

pub const FILE: File = File::free(&[
    (
        "Workflow tasks on the board > workflow cards on the board: the strip with its track, and what a To Do card waits for",
        cards::strip_and_footers,
    ),
    (
        "Workflow tasks on the board > the menu of a running workflow card offers its workflow and keeps its locked rows, disabled with the reason",
        menu::locked_rows,
    ),
    (
        "Workflow tasks on the board > a paused workflow's card moves by hand, To Do included, and Backlog and Archive say to remove it first",
        menu::paused_workflow,
    ),
    (
        "Workflow tasks on the board > a card whose agent stopped is the person's: a drag takes it to any column, one its route skips included",
        moves::stopped_agent,
    ),
    (
        "Workflow tasks on the board > a stopped card's menu moves it to any column but To Do, and says to pause the workflow for To Do and to remove it first for Archive",
        menu::stopped_card,
    ),
    (
        "Workflow tasks on the board > a card whose agent is still starting stays in its own column on a drag",
        moves::starting_agent,
    ),
    (
        "Workflow tasks on the board > a drag stays in its own column while the card's agent is working",
        moves::working_agent,
    ),
    (
        "Workflow tasks on the board > a drag stays in its own column while the card's agent is at a permission prompt",
        moves::asking_agent,
    ),
    (
        "Workflow tasks on the board > a canvas card's strip has no lock: the canvas draws every link",
        cards::strip_on_the_canvas,
    ),
    (
        "Workflow tasks on the board > a locked card drags only within its own column: it never reaches another, and its links stay with it",
        moves::locked_in_its_column,
    ),
    (
        "Workflow tasks on the board > a locked card reorders within its column, so a person can regroup it",
        moves::locked_card_reorders,
    ),
    (
        "Workflow tasks on the board > a refused drag stays in its column, says why in a toast that opens the workflow, and shows the card's links",
        moves::refused_drag,
    ),
    (
        "Workflow tasks on the board > main refusing a move the board allowed shows main's sentence, not a failure, and the card opens the workflow",
        moves::refused_by_the_core,
    ),
    (
        "Workflow tasks on the board > kept links draw the overlay; a press on empty board space clears them",
        drawn_links::press_clears,
    ),
    (
        "Workflow tasks on the board > the overlay draws a link as the canvas draws a selected task's: flowing, in its colors, and under the header row",
        drawn_links::look_of_a_link,
    ),
    (
        "Workflow tasks on the board > a card above the focused one growing moves the focused card's lines, with no scroll, resize or board change to say so",
        drawn_links::card_above_grows,
    ),
    (
        "Workflow tasks on the board > the overlay re-watching the cards after board changes > board changes landing inside one frame re-watch the cards once, not once per change",
        drawn_links::cards_watched_once,
    ),
    (
        "Workflow tasks on the board > the overlay re-watching the cards after board changes > a re-watch still waiting when the overlay closes is cancelled, so it never watches the cards again",
        drawn_links::cards_not_watched_after_the_end,
    ),
    (
        "Workflow tasks on the board > a card's links, by resting on it > resting anywhere on a card previews its links, and leaving the card hides them",
        resting::previews_and_hides,
    ),
    (
        "Workflow tasks on the board > a card's links, by resting on it > a previewed card keeps its lines while it is dragged, and they go when it is let go away from it",
        resting::dragged_away,
    ),
    (
        "Workflow tasks on the board > a card's links, by resting on it > a card dragged in its column keeps its links all the way through, and after the drop while the pointer stays on it",
        resting::dragged_in_its_column,
    ),
    (
        "Workflow tasks on the board > a card's links, by resting on it > kept links (a refused move's) outlast the pointer leaving, and while they are kept another card previews nothing",
        resting::kept_links_stay,
    ),
    (
        "Workflow tasks on the board > a card's links, by resting on it > a card with no links yet previews nothing",
        resting::no_links,
    ),
    (
        "Workflow tasks on the board > a card's links, by resting on it > the overlay fades in and out, and switches at once with motion off",
        resting::fades,
    ),
    (
        "Workflow tasks on the board > a board drag clears the overlay as it starts",
        drawn_links::drag_clears,
    ),
    (
        "Workflow tasks on the board > a clear while a workflow is still loading > Escape during the first load cancels it, so its answer draws nothing",
        loading::escape_in_first_load,
    ),
    (
        "Workflow tasks on the board > a clear while a workflow is still loading > a press on empty board space during the first load cancels it, so its answer draws nothing",
        loading::press_in_first_load,
    ),
    (
        "Workflow tasks on the board > a clear while a workflow is still loading > a board drag that starts during the first load cancels it, so its answer never lands under the drag",
        loading::drag_in_first_load,
    ),
    (
        "Workflow tasks on the board > a clear while a workflow is still loading > Escape clears the overlay, and the answer that lands afterwards does not bring it back",
        loading::escape_in_second_load,
    ),
    (
        "Workflow tasks on the board > a clear while a workflow is still loading > a press on empty board space clears the overlay, and the answer that lands afterwards does not bring it back",
        loading::press_in_second_load,
    ),
    (
        "Workflow tasks on the board > a clear while a workflow is still loading > an answer nothing cleared draws the overlay when it lands",
        loading::nothing_clears,
    ),
    (
        "Workflow tasks on the board > a link another path already covers is left out, as the canvas leaves it out",
        drawn_links::implied_link,
    ),
    (
        "Workflow tasks on the board > a related card pushed out of the Done column's list draws no line",
        drawn_links::card_out_of_the_list,
    ),
    (
        "Workflow tasks on the board > a task the workflow replaced at Start says so under its Done row, in the workflow's color",
        cards::superseded,
    ),
    (
        "Workflow tasks on the board > the line stays once the workflow has finished and the summaries the board loads leave it out",
        cards::superseded_by_a_finished_one,
    ),
    (
        "Workflow tasks on the board > flags the tasks a running workflow stalled on, on the board and the canvas",
        cards::stalled_flags,
    ),
    (
        "Workflow tasks on the board > shows the working ring, not the flag, on a stalled task whose agent is working",
        cards::stalled_and_working,
    ),
    (
        "Workflow tasks on the board > flags no task while the workflow is paused, which its state already says",
        cards::stalled_and_paused,
    ),
    (
        "Workflow tasks on the board > the flag goes once the workflow no longer stalls on the task, and stays with the toast switched off",
        cards::flag_goes,
    ),
    (
        "Workflow tasks on the board > a workflow name too long for its card is cut beside a whole track, and its tip has all of it",
        cards::long_name,
    ),
    (
        "Workflow tasks on the board > a card in a workflow is not offered a new one, and one whose workflow is gone gets neither entry",
        menu::workflow_entries,
    ),
    (
        "Workflow tasks on the board > an open Workflow panel keeps its route while the workflow cannot be read, and drops it once it is deleted",
        panel::unreadable_then_deleted,
    ),
    (
        "Workflow tasks on the board > Open workflow opens the Workflows page on that task",
        menu::open_workflow,
    ),
    (
        "Workflow tasks on the board > Open workflow on a card whose workflow lives on another board opens it on the page, with no project switch",
        menu::open_workflow_of_another_board,
    ),
    (
        "Workflow tasks on the board > Open workflow from a task window over the Agent Monitor names the Monitor, and its crumb reopens it with that window",
        panel::from_the_monitor_and_back,
    ),
    (
        "Workflow tasks on the board > task detail's Workflow panel edits the task's own route and links, with the same guards",
        panel::edits_the_route,
    ),
    (
        "Workflow tasks on the board > a running task's header puts the Workflow toggle last among its pills, after Conversation",
        panel::order_in_the_header,
    ),
    (
        "Workflow tasks on the board > a To Do task opens in the form, and its Workflow panel is there too",
        panel::beside_the_form,
    ),
    (
        "Workflow tasks on the board > a task whose workflow was deleted gets a Workflow panel that says so, not one that loads forever",
        panel::deleted_before,
    ),
    (
        "Workflow tasks on the board > a task whose workflow cannot be read right now gets a Workflow panel that says so, not \"gone\" or a load that never ends, and the next change brings the workflow back",
        panel::unreadable_at_first,
    ),
    (
        "Workflow tasks on the board > a task in its own window keeps its open Workflow panel on the step an agent moves it to",
        panel::own_window_follows,
    ),
    (
        "Workflow tasks on the board > a move the workflow refuses from a task window says why, and the task stays where it is",
        panel::own_window_refusal,
    ),
    (
        "Workflow tasks on the board > a task window reads the workflow list only once its Workflow panel opens, and the panel chip shows that list's state",
        panel::own_window_reads_late,
    ),
    (
        "Workflow tasks on the board > New workflow on an ordinary To Do card opens a new workflow from it",
        menu::new_workflow,
    ),
    (
        "Workflow tasks on the board > a workflow card's menu opened low in a short window stays inside it, its last item showing",
        menu::stays_in_the_window,
    ),
]);

const WORKFLOW: &str = "wf-usage";
/// The title of task 414, which most cases are about.
const TITLE: &str = "Refuse to spawn past the hard cap";
const LOCKED: &str = "#414 is locked while Usage budgets runs.";
const PAUSE_TO_MOVE: &str = "Pause the workflow to move tasks.";
const REMOVE_FIRST: &str = "Remove #414 from Usage budgets first.";

/// A task with its number, its title and the place of its column. Its id is the number after a `t`.
fn task(number: u32, title: &str, lane: u32, workflow: Option<&str>) -> Value {
    json!({
        "id": format!("t{number}"), "display_id": number, "title": title, "swimlane_id": format!("lane-{lane}"),
        "description": "Planned by the workflow agent.", "workflow_id": workflow, "automations_disabled": false,
    })
}

/// A workflow that runs: two of its tasks are done, one is in Merge, 414 is in Executing, and five are in To Do. A task of nobody is beside
/// them. No task has an agent, so a person may move the ones that have started.
fn usual() -> WorkflowSeed {
    let member = |number, title, lane| task(number, title, lane, Some(WORKFLOW));
    WorkflowSeed {
        tasks: vec![
            member(413, "Roll session cost up to its task", 5),
            member(414, TITLE, 2),
            member(415, "Budget in the card footer", 0),
            member(416, "MCP budgets in board summary", 0),
            member(417, "Suspend a task past its cap", 0),
            member(418, "Docs for budgets", 0),
            member(419, "Phone alert at 80 percent", 0),
            task(500, "Split the settings search index", 0, None),
        ],
        completed: vec![
            member(411, "Budgets table and repository", 6),
            member(412, "Budget settings tab", 6),
        ],
        workflows: vec![json!({
            "id": WORKFLOW, "title": "Usage budgets", "state": "running", "color_slot": 5, "source_task_id": null,
        })],
        links: links(&[
            ("t411", "t413"),
            ("t412", "t414"),
            ("t413", "t415"),
            ("t413", "t416"),
            ("t414", "t417"),
            ("t415", "t418"),
            ("t416", "t418"),
            ("t417", "t418"),
            ("t419", "t418"),
        ]),
        size: Some((1700, 950)),
        ..WorkflowSeed::default()
    }
}

/// An agent that runs for a task, as `thinking`, `permission` or `idle`. Unless it is idle, only the workflow moves the task.
fn agent(id: &str, activity: &str) -> Value {
    json!({ "taskId": id, "activity": activity })
}

/// An agent that was paused because it had nothing to do.
fn idle_agent(id: &str) -> Value {
    json!({ "taskId": id, "status": "suspended", "suspendedBy": "auto", "pid": null })
}

/// Makes the workflow stand still at these tasks.
fn stall_at(seed: &mut WorkflowSeed, ids: &[&str]) {
    let reasons: Value = ids
        .iter()
        .map(|id| ((*id).to_owned(), json!("the step check could not run.")))
        .collect();
    seed.after = format!("window.__mockWorkflowStalls = {reasons};");
}

fn pause_workflow(seed: &mut WorkflowSeed) {
    seed.workflows[0]["state"] = json!("paused");
}

/// Task 414 has stopped in Code Review, which starts no agent here. So a person may move it anywhere but to To Do.
fn stop_in_review(seed: &mut WorkflowSeed) {
    seed.columns = json!({ "Code Review": { "auto_spawn": false } });
    let mut tasks = seed.tasks.iter_mut();
    let stopped = tasks.find(|task| task["id"] == "t414");
    stopped.expect("it is on the board")["swimlane_id"] = json!("lane-3");
}

/// One more task in To Do, before the one of nobody, as its number says.
fn add_to_do(seed: &mut WorkflowSeed, number: u32, title: &str, workflow: &str) {
    let place = seed.tasks.len() - 1;
    let added = task(number, title, 0, Some(workflow));
    seed.tasks.insert(place, added);
}

/// Task 421 still says that it is in a workflow that somebody deleted. The tasks in Done keep that, and this one was moved back.
fn add_orphan(seed: &mut WorkflowSeed) {
    add_to_do(seed, 421, "Left by a deleted workflow", "wf-deleted");
}

/// Opens the usual board with a change, and waits until the cards know their workflow.
#[track_caller]
fn launch_with(change: impl FnOnce(&mut WorkflowSeed)) -> Page {
    let mut seed = usual();
    change(&mut seed);
    let page = seed.launch();
    strip_of(&page, "t414").wait_visible(10_000);
    page
}

#[track_caller]
fn launch() -> Page {
    launch_with(|_| {})
}

fn board_card(page: &Page, id: &str) -> Locator {
    page.locator(&format!(r#"[data-board-lanes] [data-task-id="{id}"]"#))
}

fn column(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        r#"[data-board-lanes] [data-testid="swimlane"][data-swimlane-name="{name}"]"#
    ))
}

/// The card of task 414, if it is in this column.
fn in_column(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        r#"[data-swimlane-name="{name}"] [data-task-id="t414"]"#
    ))
}

/// The line on a card with the name of its workflow and the steps of its way.
fn strip_of(page: &Page, id: &str) -> Locator {
    board_card(page, id).get_by_test_id("workflow-card-strip")
}

/// What a card in To Do says it waits for.
fn footer(page: &Page, id: &str) -> Locator {
    board_card(page, id).get_by_test_id("workflow-status-bar")
}

fn menu_of_card(page: &Page) -> Locator {
    page.get_by_test_id("task-context-menu")
}

#[track_caller]
fn open_menu(page: &Page, id: &str) -> Locator {
    board_card(page, id).right_click();
    let menu = menu_of_card(page);
    menu.wait_visible(15_000);
    menu
}

fn view(page: &Page) -> Locator {
    page.get_by_test_id("workflows-view")
}

fn inspector_title(page: &Page) -> Locator {
    page.get_by_test_id("workflow-inspector-title")
}

/// A color of the theme, as the page computes it.
#[track_caller]
fn color(page: &Page, name: &str) -> String {
    let color = computed_color(page, &format!("var(--color-{name})"));
    color.as_str().expect("a style is a text").to_owned()
}

/// The ids of the cards in To Do, from the top.
#[track_caller]
fn order_in_to_do(page: &Page) -> Vec<String> {
    let cards = page.locator(r#"[data-board-lanes] [data-swimlane-name="To Do"] [data-task-id]"#);
    let ids =
        cards.evaluate_all("(cards) => cards.map((card) => card.getAttribute('data-task-id'))");
    serde_json::from_value(ids).expect("each card has an id")
}

/// Says that the workflow has changed, as the core does.
#[track_caller]
fn say_changed(page: &Page) {
    page.evaluate_with(
        "([projectId, workflowId]) => { window.__mockFireWorkflowChanged({ projectId, workflowId }); }",
        [PROJECT, WORKFLOW],
    );
}

/// The lines that show on the board what a card waits for and what waits for it.
fn overlay(page: &Page) -> Locator {
    page.get_by_test_id("workflow-links-overlay")
}

/// The line to a task that waits for the card (`out:t417`), or from one that the card waits for (`in:t411`).
fn line(page: &Page, link: &str) -> Locator {
    overlay(page).locator(&format!(r#"[data-link="{link}"]"#))
}

#[track_caller]
fn expect_links_of(page: &Page, id: &str) {
    expect(&overlay(page)).to_have_attribute("data-focus-task-id", id);
}

/// The lines are there, and not on their way in or out.
#[track_caller]
fn expect_shown(page: &Page) {
    expect(&overlay(page)).to_have_attribute("data-phase", "shown");
}

#[track_caller]
fn expect_no_links(page: &Page) {
    expect(&overlay(page)).to_have_count(0);
}

/// Shows the links of a card until something clears them, as a refused move does. It does not wait for them, because the answer of the
/// core may be held.
#[track_caller]
fn keep_links(page: &Page, id: &str) {
    page.evaluate_with(
        "([task, project, workflow]) => {
          void window.__zustandStores.workflow.getState().showLinks(task, project, workflow);
        }",
        [id, PROJECT, WORKFLOW],
    );
}

#[track_caller]
fn expect_dragging(page: &Page) {
    expect(&page.locator(".drag-overlay"))
        .timeout(2_000)
        .to_be_visible();
}

/// Presses on the middle of a card and moves until the drag has begun. Gives back where it pressed.
#[track_caller]
fn pick_up(page: &Page, id: &str) -> (f64, f64) {
    let (x, y) = board_card(page, id).bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 12.0, y, 3);
    expect_dragging(page);
    (x, y)
}

/// Clicks the middle of Testing, which has no card. The board may have scrolled to a card at its end.
#[track_caller]
fn press_on_empty_board(page: &Page) {
    let testing = column(page, "Testing");
    testing.scroll_into_view();
    let (x, y) = testing.bounding_box().middle();
    page.mouse_click(x, y);
}

/// Lets this time go by in the page, for something that must not happen in it. The timers of the page that were due have rung after it, also
/// on a busy computer.
#[track_caller]
fn let_time_pass(page: &Page, milliseconds: u32) {
    page.evaluate_with(
        "(time) => new Promise((resolve) => setTimeout(resolve, time))",
        milliseconds,
    );
}
