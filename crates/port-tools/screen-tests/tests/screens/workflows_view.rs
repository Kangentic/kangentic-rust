//! An open workflow: its header, its canvas and its inspector, the dialogs that start, rename and delete it, and its row in the list.
//! Without these tests a control can stay live where the core refuses it, a dialog can hide which tasks it hits, or a word can fall off a
//! narrow window.
use serde_json::{Value, json};

use crate::app::computed_color;
use crate::expect::expect;
use crate::locator::{Click, Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::workflow_seed::{WorkflowSeed, canvas_card, links, planned, planned_link};
use crate::workflows_page::open_workflow_on_page;

mod blockers;
mod cards;
mod dialogs;
mod header;
mod inspector;
mod list;
mod tools;

pub const FILE: File = File::free(&[
    (
        "Workflows header > the rail item's mark shows working while a workflow runs and goes plain when it pauses",
        header::rail_mark,
    ),
    (
        "Workflows header > the mark shows working while any one workflow runs, and the list holds every unfinished one",
        header::mark_of_any,
    ),
    (
        "Workflows header > a running workflow shows Running, its progress, and pauses and resumes in place",
        header::running,
    ),
    (
        "Workflows header > the list row's Activity names the task waiting on you, with every running task in its tip",
        list::activity,
    ),
    (
        "Workflows header > Start confirms with what it creates, then the workflow runs",
        dialogs::start,
    ),
    (
        "Workflows header > a second press on the confirm's Start starts the workflow once",
        dialogs::start_pressed_twice,
    ),
    (
        "Workflows header > Start's confirm reads right for a workflow of one task",
        dialogs::start_one_task,
    ),
    (
        "Workflows header > Start names the running tasks it resets, and resets them",
        dialogs::start_resets,
    ),
    (
        "Workflows header > Start stays disabled, with the reason, on a workflow with no tasks",
        dialogs::start_without_tasks,
    ),
    (
        "Workflows header > an empty workflow's canvas shows the three steps until its first cards land, selected from the run order",
        tools::welcome,
    ),
    (
        "Workflows header > Rename opens with the name selected and renames on Enter",
        dialogs::rename,
    ),
    (
        "Workflows header > Ctrl+S renames as the Rename button does",
        dialogs::rename_by_save_key,
    ),
    (
        "Workflows header > Ctrl+S with the name unchanged closes the dialog and renames nothing, as Rename does",
        dialogs::rename_unchanged,
    ),
    (
        "Workflows header > Ctrl+S with an empty name is consumed and renames nothing; a name lifts that",
        dialogs::rename_empty,
    ),
    (
        "Workflows header > Rename's footer is the confirms' own: a bordered Cancel, and Rename in the accent's text color",
        dialogs::rename_footer,
    ),
    (
        "Workflows header > Delete confirms with what goes, and the page falls back to its list",
        dialogs::delete,
    ),
    (
        "Workflows header > Delete on a running workflow offers its tasks that never started, off by default, and deletes only those when ticked",
        dialogs::delete_never_started,
    ),
    (
        "Workflows header > Delete on a running workflow that leaves the offered box unticked deletes no task",
        dialogs::delete_unticked,
    ),
    (
        "Workflows header > Delete on a workflow not started offers no task deletion of its own",
        dialogs::delete_draft,
    ),
    (
        "Workflows header > Delete on a workflow whose tasks are all done says they stay, and counts no unfinished tasks",
        dialogs::delete_all_done,
    ),
    (
        "Workflows header > the list holds each unfinished workflow with its state, and a row switches the canvas",
        list::rows,
    ),
    (
        "Workflows header > a paused workflow reads paused on the list, and Resume and Pause move its row",
        list::paused,
    ),
    (
        "Workflows header > a running workflow whose every working task is paused reads Paused, and Resume wakes them",
        list::every_task_paused,
    ),
    (
        "Workflows header > the header holds at every width from the floor up: nothing past its edge, one height",
        header::every_width,
    ),
    (
        "Workflows header > the breadcrumb sheds the project word, then Workflows, and a hidden word moves to its tip",
        header::breadcrumb_words,
    ),
    (
        "Workflows header > opened from the list, the first crumb is the open board's project: it leaves for the board, and Workflows goes to the list",
        header::first_crumb,
    ),
    (
        "Workflows inspector plan approval > a plan step's Wait is the plan approval: checked is Manual, clearing it stores Automatic, and checking it goes back",
        inspector::plan_approval,
    ),
    (
        "Workflows inspector plan approval > Run off clears and locks a plan step's Wait with nothing below moving; past it and in Done it locks",
        inspector::plan_step_locks,
    ),
    (
        "Workflows inspector wait marks > the title chip draws the selected task's wait and names it, and a finished turn stays the envelope named Idle",
        inspector::title_chip,
    ),
    (
        "Workflows inspector wait marks > the run-order row draws the task's wait mark under Waiting for you, and a finished turn stays the envelope",
        inspector::row_mark,
    ),
    (
        "Workflows inspector > opens on the first task in the run order; cleared, it shows the run order, and a row selects its card",
        inspector::first_task,
    ),
    (
        "Workflows inspector > a started task locks what it has reached and says why",
        inspector::reached_steps,
    ),
    (
        "Workflows inspector > a step's Wait checkbox waits apart from Run, locks where Run or the board decides, and says why",
        inspector::wait_boxes,
    ),
    (
        "Workflows inspector > a link row names its task at weight 500 and its number in monospace, over a footer with no rule",
        inspector::link_rows,
    ),
    (
        "Workflows inspector > a card's right-click menu is the board's, with Open on board and the locked rows disabled",
        cards::menu,
    ),
    (
        "Workflows inspector > a stopped card's menu on the canvas is unlocked: Move to rows enabled, Backlog and Archive say to remove it first",
        cards::menu_of_stopped,
    ),
    (
        "Workflows inspector > Delete from a card whose session will not stop warns, keeps the task, and raises no unhandled rejection",
        cards::delete_refused,
    ),
    (
        "Workflows inspector > Delete from the menu of a card on another board names that board",
        cards::delete_on_other_board,
    ),
    (
        "Workflows inspector > Open on board for a project that will not open leaves no task waiting to open",
        cards::other_board_stays_shut,
    ),
    (
        "Workflows inspector > a column name too long for the route is cut, and its tip has all of it",
        inspector::long_column_name,
    ),
    (
        "Workflows inspector > a planned card has no board menu",
        cards::planned_has_no_menu,
    ),
    (
        "Workflows inspector > a task in Done cannot be removed, and says why",
        inspector::done_task_stays,
    ),
    (
        "Workflows inspector > the route list is the card's whole journey: To Do first and Done last, both locked on",
        inspector::whole_route,
    ),
    (
        "Workflows inspector > a Done card wears the Done column's color, and every card the accent border when selected",
        cards::borders,
    ),
    (
        "Workflows inspector > Add blocker lists only what the task can wait for, and links it",
        blockers::choices,
    ),
    (
        "Workflows inspector > a blocker whose project cannot be read holds its task, in the card's plain words",
        blockers::unreadable,
    ),
    (
        "Workflows inspector > a blocker that is gone holds nothing: its task reads as queued",
        blockers::gone,
    ),
    (
        "Workflows inspector > Add blocker says no task is left once neither list has one",
        blockers::none_left,
    ),
    (
        "Workflows inspector > Add blocker takes in a task on the board that is already started",
        blockers::from_the_board,
    ),
    (
        "Workflows inspector > Add blocker Find matches by title or bare number, reports no match, and resets on reopen",
        blockers::find,
    ),
    (
        "Workflows inspector > a column with no icon is a dot in its color on the card strip and the route rail; a column with one keeps it",
        cards::column_without_icon,
    ),
    (
        "Workflows inspector > a canvas card draws its whole journey, To Do to Done, with its column as the marker",
        cards::journey,
    ),
    (
        "Workflows inspector > Remove confirms with the outcome, and the card leaves the canvas",
        dialogs::remove,
    ),
    (
        "Workflows across boards > a Done card on another board wears that board's Done color, and the open board's keep its own",
        cards::done_on_other_board,
    ),
    (
        "Workflows canvas tools and search > a planned task opens in the task form, and Save writes into the workflow",
        tools::planned_task_form,
    ),
    (
        "Workflows canvas tools and search > drawing a link says what a release does over each card, and links on release",
        tools::draw_link,
    ),
    (
        "Workflows canvas tools and search > a task that waits for nothing sits in the column just before the task that waits on it",
        tools::column_of_free_task,
    ),
    (
        "Workflows canvas tools and search > Auto layout stays disabled until a card is moved by hand",
        tools::auto_layout,
    ),
    (
        "Workflows canvas tools and search > Auto layout slides a moved card home, then the slide ends",
        tools::slide,
    ),
    (
        "Workflows canvas tools and search > with reduced motion, Auto layout puts the card home without a slide",
        tools::no_slide,
    ),
    (
        "Workflows canvas tools and search > the draft workflow's buttons: the view tools are one width, and only Start is filled",
        tools::buttons,
    ),
    (
        "Workflows canvas tools and search > at every width the view tools stay clear of Add task, giving up their words below 480px of canvas",
        tools::tools_at_each_width,
    ),
    (
        "Workflows canvas tools and search > Find a task hides the cards that do not match, and the run order lists the rest",
        tools::find_task,
    ),
]);

/// The titles of the workflow that runs and of the one that has not started.
const RUNNING: &str = "Usage budgets";
const DRAFT: &str = "Theme tokens";

/// The number of each task of the running workflow, its title, and the place of its column: two are done, one is in Merge, one in Executing
/// and five are in To Do.
const TASKS: [(u32, &str, u32); 9] = [
    (411, "Budgets table and repository", 6),
    (412, "Budget settings tab", 6),
    (413, "Roll session cost up to its task", 5),
    (414, "Refuse to spawn past the hard cap", 2),
    (419, "Phone alert at 80 percent", 0),
    (415, "Budget in the card footer", 0),
    (416, "MCP budgets in board summary", 0),
    (417, "Suspend a task past its cap", 0),
    (418, "Docs for budgets", 0),
];
const LINKS: [(&str, &str); 9] = [
    ("t411", "t413"),
    ("t412", "t414"),
    ("t413", "t415"),
    ("t413", "t416"),
    ("t414", "t417"),
    ("t415", "t418"),
    ("t416", "t418"),
    ("t417", "t418"),
    ("t419", "t418"),
];

const OTHER_PROJECT: &str = "project-mobile";
/// The Done column of the other board has a color of its own.
const OTHER_DONE_COLOR: &str = "#a855f7";
const NO_FILL: &str = "rgba(0, 0, 0, 0)";

fn usual() -> WorkflowSeed {
    WorkflowSeed {
        config: json!({ "sidebar": { "width": 240 }, "sidebarVisible": true }),
        starts_agent: true,
        ..WorkflowSeed::default()
    }
}

fn board_task(number: u32, title: &str, column: u32, position: usize) -> Value {
    json!({
        "id": format!("t{number}"), "display_id": number, "title": title,
        "swimlane_id": format!("lane-{column}"), "position": position,
    })
}

fn running_seed() -> WorkflowSeed {
    let tasks = TASKS.iter().enumerate();
    WorkflowSeed {
        tasks: tasks
            .map(|(position, (number, title, column))| {
                let mut task = board_task(*number, title, *column, position);
                task["description"] = json!("Planned by the workflow agent.");
                task["workflow_id"] = json!("wf-usage");
                task
            })
            .collect(),
        workflows: vec![
            json!({ "id": "wf-usage", "title": RUNNING, "state": "running", "color_slot": 5 }),
        ],
        links: links(&LINKS),
        ..usual()
    }
}

/// A workflow that has not started, with these tasks and links.
fn draft_seed(tasks: Vec<Value>, links: Vec<Value>) -> WorkflowSeed {
    WorkflowSeed {
        workflows: vec![json!({
            "id": "wf-draft", "title": DRAFT, "state": "draft", "color_slot": 2,
            "draft": { "tasks": tasks, "links": links },
        })],
        ..usual()
    }
}

/// Three planned tasks, each waiting for the one before.
fn chain_seed() -> WorkflowSeed {
    draft_seed(
        vec![
            planned("task-1", "Token table"),
            planned("task-2", "Token picker"),
            planned("task-3", "Token docs"),
        ],
        vec![
            planned_link("task-1", "task-2"),
            planned_link("task-2", "task-3"),
        ],
    )
}

/// The running workflow and the one that has not started.
fn both_seed() -> WorkflowSeed {
    let mut seed = running_seed();
    seed.workflows.extend(chain_seed().workflows);
    seed
}

/// The running workflow with an agent on this task.
fn seed_with_agent(task: &str) -> WorkflowSeed {
    WorkflowSeed {
        sessions: vec![json!({ "id": format!("sess-{task}"), "taskId": task, "pid": 9414 })],
        ..running_seed()
    }
}

/// Adds a session for a task, and leaves the `session_id` of the task empty.
fn add_session(seed: &mut WorkflowSeed, task: &str, mut session: Value) {
    session["taskId"] = json!(task);
    seed.sessions.push(session);
    for row in &mut seed.tasks {
        if row["id"] == task {
            row["session_id"] = Value::Null;
        }
    }
}

/// An agent works on #414 in Executing, and the one of #413 in Merge has asked a question.
fn one_works_one_asks() -> WorkflowSeed {
    let mut seed = running_seed();
    for (task, activity) in [("t414", "thinking"), ("t413", "permission")] {
        let session = json!({ "id": format!("live-{task}"), "pid": 9500, "activity": activity });
        add_session(&mut seed, task, session);
    }
    seed.after = more(&json!({ "questions": ["live-t413"] }));
    seed
}

/// The running workflow with one more task, #420, in Done on another board.
fn across_boards() -> WorkflowSeed {
    let mut seed = running_seed();
    seed.other_projects = vec![json!({ "id": OTHER_PROJECT, "name": "kangentic-mobile" })];
    seed.tasks.push(json!({
        "id": "t420", "display_id": 420, "title": "Budgets on the phone",
        "description": "Planned by the workflow agent.", "swimlane_id": "mobile-done", "position": 0,
        "archived_at": 0, "workflow_id": "wf-usage", "projectId": OTHER_PROJECT,
    }));
    seed.after = more(&json!({
        "columns": [{
            "like": 6, "id": "mobile-done", "position": 6, "color": OTHER_DONE_COLOR,
            "projectId": OTHER_PROJECT,
        }],
    }));
    seed
}

/// Seeds what `WorkflowSeed` has no field for. The parameters of `seeds/workflows_view.js` are the keys that `values` can have.
fn more(values: &Value) -> String {
    let function = include_str!("seeds/workflows_view.js").trim_end();
    format!("({function})({values});")
}

/// One style of an element, as the browser computes it.
#[track_caller]
fn style_of(element: &Locator, property: &str) -> String {
    let style = element.evaluate_with(
        "(element, property) => getComputedStyle(element)[property]",
        property,
    );
    style.as_str().expect("a style is a text").to_owned()
}

/// The width with its fractions, also while a parent cuts it off.
#[track_caller]
fn width_of(element: &Locator) -> f64 {
    let width = element.evaluate("(element) => element.getBoundingClientRect().width");
    width.as_f64().expect("a width is a number")
}

/// An open workflow.
struct View {
    page: Page,
}

impl View {
    #[track_caller]
    fn open(seed: &WorkflowSeed, title: &str) -> Self {
        let page = seed.launch();
        open_workflow_on_page(&page, Some(title));
        Self { page }
    }

    #[track_caller]
    fn running() -> Self {
        Self::open(&running_seed(), RUNNING)
    }

    #[track_caller]
    fn draft() -> Self {
        Self::open(&chain_seed(), DRAFT)
    }

    fn by_id(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    fn card(&self, key: &str) -> Locator {
        canvas_card(&self.page, key)
    }

    fn cards(&self) -> Locator {
        self.by_id("workflow-canvas-card")
    }

    fn selected_card(&self) -> Locator {
        self.page
            .locator(r#"[data-testid="workflow-canvas-card"][data-selected="true"]"#)
    }

    #[track_caller]
    fn expect_selected(&self, key: &str, is_selected: bool) {
        let state = if is_selected { "true" } else { "false" };
        expect(&self.card(key)).to_have_attribute("data-selected", state);
    }

    /// A click near the corner of the canvas, where no card is, takes the selection away.
    #[track_caller]
    fn click_empty_canvas(&self) {
        self.page.locator(".react-flow__pane").click_with(Click {
            position: Some((8.0, 8.0)),
            ..Click::default()
        });
    }

    fn run_order_row(&self, key: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="workflow-run-order-row"][data-task-key="{key}"]"#
        ))
    }

    /// The row of a task that the selected one waits for, or that waits for it.
    fn link_row(&self, key: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="workflow-link-row"][data-task-key="{key}"]"#
        ))
    }

    /// The step of a column in the route of the selected task.
    fn route_row(&self, column: &str) -> Locator {
        self.by_id("workflow-route-row").having_text(column)
    }

    /// A color as the page computes it, so that it compares with the style of an element.
    #[track_caller]
    fn computed(&self, color: &str) -> String {
        let color = computed_color(&self.page, color);
        color.as_str().expect("a style is a text").to_owned()
    }

    /// A color of the theme.
    #[track_caller]
    fn color(&self, name: &str) -> String {
        self.computed(&format!("var(--color-{name})"))
    }
}
