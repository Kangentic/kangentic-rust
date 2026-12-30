//! The questions before a workflow starts or is deleted, before a task leaves it, and the dialog that renames it.
use serde_json::json;

use super::{
    DRAFT, RUNNING, View, board_task, draft_seed, running_seed, seed_with_agent, style_of,
};
use crate::app::settle_frames;
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::workflow_seed::{WorkflowSeed, planned, planned_link};
use crate::workflows_page::close_workflows_page;

/// Three tasks of the board that have started, with their numbers, titles and the places of their columns.
const STARTED: [(u32, &str, u32); 3] = [
    (212, "Import CSV files", 2),
    (214, "Map the columns", 2),
    (215, "Show import errors", 3),
];

/// A draft in which those three wait for a task that it creates.
fn seed_that_resets() -> WorkflowSeed {
    let mut tasks = vec![planned("task-1", "Token table")];
    let mut links = Vec::new();
    for (number, title, _) in STARTED {
        let key = format!("w{number}");
        let mut task = planned(&key, title);
        task["existing_task_id"] = json!(format!("t{number}"));
        tasks.push(task);
        links.push(planned_link("task-1", &key));
    }
    let on_board = STARTED.iter().zip(100..);
    WorkflowSeed {
        tasks: on_board
            .map(|((number, title, column), place)| board_task(*number, title, *column, place))
            .collect(),
        ..draft_seed(tasks, links)
    }
}

fn button(dialog: &Locator, name: &str) -> Locator {
    dialog.get_by_role(&Role::named("button", name))
}

impl View {
    /// Presses Start in the header, and gives back the question that comes.
    #[track_caller]
    fn ask_to_start(&self) -> Locator {
        self.by_id("workflow-start").click();
        self.by_id("workflow-start-confirm")
    }

    /// Rename and Delete are in the menu of the name.
    #[track_caller]
    fn choose_in_name_menu(&self, id: &str) {
        self.by_id("workflow-name").click();
        self.by_id(id).click();
    }

    #[track_caller]
    fn ask_to_delete(&self) -> Locator {
        self.choose_in_name_menu("workflow-delete");
        self.by_id("workflow-delete-confirm")
    }

    /// Opens the dialog, and gives back its field.
    #[track_caller]
    fn open_rename(&self) -> Locator {
        self.choose_in_name_menu("workflow-rename");
        self.by_id("workflow-rename-input")
    }

    #[track_caller]
    fn expect_name(&self, name: &str) {
        expect(&self.by_id("workflow-name")).to_contain_text(name);
    }

    fn on_board(&self, number: u32) -> Locator {
        self.page.locator(&format!(r#"[data-task-id="t{number}"]"#))
    }

    /// Closes the page, and waits for the board.
    #[track_caller]
    fn go_to_board(&self) {
        close_workflows_page(&self.page);
        expect(&self.page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
    }
}

pub fn start() {
    let view = View::draft();
    expect(&view.by_id("workflow-start")).to_be_enabled();
    expect(&view.by_id("workflow-progress-pill"))
        .to_have_accessible_name("0 of 3 tasks done, 0 working");
    let question = view.ask_to_start();
    expect(&question).to_contain_text("Start Theme tokens?");
    expect(&question).to_contain_text(
        "Creates 3 tasks. They start automatically in the order this workflow sets.",
    );
    // The button has the mark of Start in the header, and Cancel has none.
    let start = button(&question, "Start workflow");
    expect(&start.get_by_test_id("workflow-start-confirm-icon")).to_have_count(1);
    expect(&button(&question, "Cancel").locator("svg")).to_have_count(0);
    start.click();
    expect(&view.by_id("workflow-pause")).to_be_visible();
    expect(&view.by_id("workflow-progress-count")).to_have_text("0/3");
}

pub fn start_pressed_twice() {
    let view = View::draft();
    view.page.evaluate(
        "() => {
          const { workflows } = window.electronAPI;
          const start = workflows.start;
          window.__workflowStarts = 0;
          workflows.start = (...input) => {
            window.__workflowStarts += 1;
            return start(...input);
          };
        }",
    );
    let question = view.ask_to_start();
    button(&question, "Start workflow").dblclick();
    expect(&question).to_have_count(0);
    expect(&view.by_id("workflow-pause")).to_be_visible();
    settle_frames(&view.page, 2);
    let starts = view.page.evaluate("() => window.__workflowStarts");
    assert_eq!(starts, 1);
}

pub fn start_one_task() {
    let seed = draft_seed(vec![planned("task-1", "Token table")], Vec::new());
    let view = View::open(&seed, DRAFT);
    expect(&view.ask_to_start()).to_contain_text("Creates 1 task. It starts automatically.");
}

pub fn start_resets() {
    let view = View::open(&seed_that_resets(), DRAFT);
    let question = view.ask_to_start();
    expect(&question).to_contain_text("Resets 3 running tasks. Any progress will be lost.");
    expect(&question.get_by_role(&Role::of("listitem"))).to_have_texts(&[
        "Task #212",
        "Task #214",
        "Task #215",
    ]);
    expect(&question).not().to_contain_text("Creates");

    button(&question, "Start workflow").click();
    expect(&view.by_id("workflow-pause")).to_be_visible();
    let columns: Vec<String> = view.page.read(
        "async (numbers) => (await window.electronAPI.tasks.list())
          .filter((task) => numbers.includes(task.display_id)).map((task) => task.swimlane_id)",
        STARTED.map(|(number, ..)| number),
    );
    assert_eq!(columns, ["lane-0", "lane-0", "lane-0"]);
}

pub fn start_without_tasks() {
    let view = View::open(&draft_seed(Vec::new(), Vec::new()), DRAFT);
    let start = view.by_id("workflow-start");
    expect(&start).to_be_disabled();
    expect(&start).to_have_accessible_description("This workflow has no tasks yet.");
    expect(&view.by_id("workflow-run-order")).to_contain_text("No tasks yet.");
    expect(&view.by_id("workflow-inspector-title")).to_have_count(0);
    expect(&view.by_id("workflow-inspector-prompt")).to_have_count(0);
}

pub fn rename() {
    let view = View::draft();
    let input = view.open_rename();
    let pencil = view.by_id("workflow-rename-icon");
    expect(&pencil).to_have_count(1);
    assert_eq!(style_of(&pencil, "color"), view.color("fg-muted"));
    expect(&input).to_have_value(DRAFT);
    let selection =
        || input.evaluate("(element) => [element.selectionStart, element.selectionEnd]");
    poll(selection).to_be(json!([0, DRAFT.len()]));
    expect(&view.by_id("workflow-rename-confirm")).to_be_enabled();
    view.page.type_text("Design tokens");
    view.page.press("Enter");
    view.expect_name("Design tokens");
}

pub fn rename_by_save_key() {
    let view = View::draft();
    let input = view.open_rename();
    expect(&input).to_have_value(DRAFT);
    input.fill("Design tokens");
    view.page.press("Control+S");
    expect(&view.by_id("workflow-rename-dialog")).to_have_count(0);
    view.expect_name("Design tokens");
}

pub fn rename_unchanged() {
    let view = View::draft();
    expect(&view.open_rename()).to_have_value(DRAFT);
    view.page.press("Control+S");
    expect(&view.by_id("workflow-rename-dialog")).to_have_count(0);
    view.expect_name(DRAFT);
}

pub fn rename_empty() {
    let view = View::draft();
    let input = view.open_rename();
    let dialog = view.by_id("workflow-rename-dialog");
    input.fill("   ");
    expect(&view.by_id("workflow-rename-confirm")).to_be_disabled();

    // It says false when the page has taken the key. Else the browser would offer to save the page.
    let is_left_to_browser = input.evaluate(
        "(element) => element.dispatchEvent(new KeyboardEvent('keydown', {
          key: 's', code: 'KeyS', ctrlKey: true, bubbles: true, cancelable: true,
        }))",
    );
    assert_eq!(is_left_to_browser, false);
    settle_frames(&view.page, 2);
    let_any_close_finish(&view.page);
    expect(&dialog).to_be_visible();
    view.expect_name(DRAFT);

    // With a name the same key renames.
    input.fill("Design tokens");
    view.page.press("Control+S");
    expect(&dialog).to_have_count(0);
    view.expect_name("Design tokens");
}

pub fn rename_footer() {
    let view = View::draft();
    view.open_rename();
    let dialog = view.by_id("workflow-rename-dialog");
    let confirm = view.by_id("workflow-rename-confirm");
    expect(&dialog).to_be_visible();
    // The width and not the style, because every element has a border of 0 pixels.
    let cancel = view.by_id("workflow-rename-cancel");
    let border =
        cancel.evaluate("(element) => parseFloat(getComputedStyle(element).borderTopWidth)");
    assert!(border.as_f64() > Some(0.0), "{border}");
    let line = cancel.evaluate(
        "(element) => {
          const footer = element.closest('.border-t');
          return footer ? parseFloat(getComputedStyle(footer).borderTopWidth) : 0;
        }",
    );
    assert!(line.as_f64() > Some(0.0), "{line}");
    assert_eq!(style_of(&confirm, "color"), view.color("accent-on"));

    // The same name renames nothing.
    confirm.click();
    expect(&dialog).to_have_count(0);
    view.expect_name(DRAFT);

    view.open_rename().fill("   ");
    expect(&confirm).to_be_disabled();
}

pub fn delete() {
    let view = View::draft();
    let question = view.ask_to_delete();
    expect(&question).to_contain_text("Delete Theme tokens?");
    expect(&question).to_contain_text(
        "Deletes its 3 planned tasks and the agent conversation. Nothing else changes.",
    );
    button(&question, "Delete").click();
    // It was the only one.
    expect(&view.by_id("workflows-empty")).to_be_visible();
    expect(&view.by_id("workflows-create-first")).to_be_visible();
}

/// Of the five tasks in To Do one has had an agent, so four never started.
pub fn delete_never_started() {
    let view = View::open(&seed_with_agent("t415"), RUNNING);
    let question = view.ask_to_delete();
    let never_started = view.by_id("workflow-delete-never-started");
    expect(&question).to_contain_text("Also delete its 4 tasks that never started");
    expect(&never_started).not().to_be_checked();
    expect(&question)
        .to_contain_text("Its 7 unfinished tasks stay where they are, as ordinary tasks.");

    // Now the first line counts only what stays.
    never_started.check();
    expect(&question).to_contain_text(
        "Its 3 other unfinished tasks stay where they are, as ordinary tasks. The agent conversation is deleted.",
    );
    button(&question, "Delete").click();
    expect(&view.by_id("workflows-empty")).to_be_visible();

    view.go_to_board();
    for gone in [419, 416, 417, 418] {
        expect(&view.on_board(gone)).to_have_count(0);
    }
    for stays in [415, 414, 413] {
        expect(&view.on_board(stays).first()).to_be_visible();
    }
}

pub fn delete_unticked() {
    let view = View::open(&seed_with_agent("t415"), RUNNING);
    let question = view.ask_to_delete();
    expect(&question).to_contain_text("Also delete its 4 tasks that never started");
    expect(&view.by_id("workflow-delete-never-started"))
        .not()
        .to_be_checked();
    button(&question, "Delete").click();
    expect(&view.by_id("workflows-empty")).to_be_visible();

    view.go_to_board();
    // A task that was deleted by mistake would leave the board only a moment later. So the board is read anew first.
    view.page
        .evaluate("async () => { await window.__zustandStores.board.getState().loadBoard(); }");
    for stays in [419, 416, 417, 418, 415, 414, 413] {
        expect(&view.on_board(stays).first()).to_be_visible();
    }
}

pub fn delete_draft() {
    let view = View::draft();
    expect(&view.ask_to_delete()).to_be_visible();
    expect(&view.by_id("workflow-delete-never-started")).to_have_count(0);
}

pub fn delete_all_done() {
    let mut seed = running_seed();
    for task in &mut seed.tasks {
        task["swimlane_id"] = json!("lane-6");
    }
    let view = View::open(&seed, RUNNING);
    // It is done, and still in the list.
    expect(&view.by_id("workflow-progress-count")).to_have_text("9/9");
    let question = view.ask_to_delete();
    expect(&question).to_contain_text("Delete Usage budgets?");
    expect(&question).to_contain_text(
        "Its tasks are done and stay where they are. The agent conversation is deleted.",
    );
    expect(&question).not().to_contain_text("unfinished");
    expect(&view.by_id("workflow-delete-never-started")).to_have_count(0);
}

pub fn remove() {
    let view = View::running();
    view.card("t417").click();
    view.by_id("workflow-remove-task").click();
    let question = view.by_id("workflow-remove-confirm");
    expect(&question).to_contain_text("Remove #417 from Usage budgets?");
    expect(&question).to_contain_text("It stays where it is, as an ordinary task.");
    button(&question, "Remove").click();
    expect(&view.card("t417")).to_have_count(0);
    // The first task of the run is selected in its place.
    view.expect_selected("t411", true);
    expect(&view.by_id("workflow-inspector-title")).to_contain_text("Budgets table and repository");
    expect(&view.by_id("workflow-inspector-prompt")).to_have_count(0);
}
