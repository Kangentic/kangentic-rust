//! Without these a user can copy the wrong task number, make a task in the wrong place, lose a half typed form, look at a stale
//! board after a drag, or click a notice and get an empty window.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the card menu copies Task and its number, says so, and Edit opens the form of that task",
        copy_and_edit,
    ),
    (
        "a card menu too tall for the room under the press stays inside the window and a press outside closes it",
        tall_menu,
    ),
    (
        "Mod+N opens the form for the To Do column, and a second press keeps what was typed",
        new_task_key,
    ),
    (
        "New Task in the backlog opens the backlog form and the task stays off the board",
        new_task_in_backlog,
    ),
    (
        "Mod+N with no project open shows no form",
        new_task_key_without_project,
    ),
    (
        "a move made while a card is in the air waits for the drop and then shows",
        move_during_drag,
    ),
    (
        "a board left in the middle of a drag comes back with the held move and no gap",
        board_left_during_drag,
    ),
    (
        "text typed in a To Do form is saved when an agent session arrives",
        session_arrives,
    ),
    (
        "a To Do card with a running session opens its terminal, not the form",
        session_is_there,
    ),
    (
        "a double click or a second click on an open card makes no second window, and a new one opens in front",
        one_window_each,
    ),
    (
        "the button of a notice runs without opening the task, and the card of the notice opens it",
        notice_button_and_card,
    ),
    (
        "a notice about a task that was deleted opens no window",
        notice_of_deleted_task,
    ),
]);

/// The project of the seed.
const PROJECT: &str = "proj-gaps-cards";
const SIZE: (u32, u32) = (1600, 900);

#[track_caller]
fn open_with(size: (u32, u32), scripts: &[&str]) -> Page {
    let how = Open {
        size: Some(size),
        ..Open::default()
    };
    let page = open_app(&how, scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// A board with two cards in To Do and one in Planning, which stands before it.
#[track_caller]
fn open() -> Page {
    open_in(SIZE)
}

#[track_caller]
fn open_in(size: (u32, u32)) -> Page {
    let page = open_with(size, &[include_str!("seeds/board_gaps_cards.js")]);
    expect(&card(&page, "task-first")).to_be_visible();
    page
}

fn lane(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        "[data-testid=\"swimlane\"][data-swimlane-name=\"{name}\"]"
    ))
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(
        "[data-testid=\"swimlane\"] [data-task-id=\"{task}\"]"
    ))
}

fn title_input(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

fn window_of(page: &Page, task: &str) -> Locator {
    page.locator(&format!(
        "[data-testid=\"task-detail-dialog\"][data-detail-task-id=\"{task}\"]"
    ))
}

fn copy_and_edit() {
    let page = open();
    // What is copied is the number a person reads, and not the internal id.
    card(&page, "task-second").right_click();
    page.get_by_test_id("context-copy-task-id").click();
    poll(|| page.evaluate("() => window.__copied")).to_be(json!(["Task #42"]));
    let toast = page.get_by_test_id("toast");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Task ID copied");
    expect(&toast.get_by_test_id("toast-body")).to_have_text("#42");
    expect(&page.get_by_test_id("task-context-menu")).to_have_count(0);

    card(&page, "task-second").right_click();
    page.get_by_test_id("context-edit-task").click();
    expect(&page.get_by_test_id("task-detail-edit-scroll")).to_be_visible();
    expect(&title_input(&page)).to_have_value("Second card");
}

fn tall_menu() {
    let page = open_in((1100, 420));
    let (_, press_y) = card(&page, "task-first").bounding_box().middle();
    card(&page, "task-first").right_click();
    let menu = page.get_by_test_id("task-context-menu");
    expect(&menu).to_be_visible();
    // The window is so low that the menu cannot fit under the press, so it has to move up.
    let is_too_tall = || {
        menu.evaluate_with(
            "(node, y) => y + node.scrollHeight > window.innerHeight",
            press_y,
        )
    };
    poll(is_too_tall).to_be(true);
    let is_inside = || {
        menu.evaluate(
            "(node) => {
              const box = node.getBoundingClientRect();
              return box.left >= 0 && box.top >= 0
                && box.right <= window.innerWidth && box.bottom <= window.innerHeight;
            }",
        )
    };
    poll(is_inside).to_be(true);
    page.mouse_click(5.0, 300.0);
    expect(&menu).to_have_count(0);
}

fn new_task_key() {
    let page = open();
    page.press("Control+N");
    title_input(&page).fill("Typed before the second press");
    page.press("Control+N");
    // Typing after the second press is surely later than anything the press did.
    title_input(&page).press("End");
    title_input(&page).press_sequentially(" and after");
    let title = "Typed before the second press and after";
    expect(&title_input(&page)).to_have_count(1);
    expect(&title_input(&page)).to_have_value(title);
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    expect(&title_input(&page)).to_have_count(0);
    expect(&lane(&page, "To Do").get_by_text(title)).to_be_visible();
    expect(&lane(&page, "Planning").get_by_text(title)).to_have_count(0);
}

fn new_task_in_backlog() {
    let page = open();
    page.press("Control+Shift+B");
    let backlog = page.get_by_test_id("backlog-view");
    expect(&backlog).to_be_visible();
    page.get_by_role(&Role::exactly("button", "New Task"))
        .first()
        .click();
    let dialog = page.get_by_test_id("new-backlog-task-dialog");
    expect(&dialog).to_be_visible();
    let title = dialog.get_by_test_id("backlog-task-title");
    title.fill("Only for later");
    title.press("Enter");
    expect(&dialog).to_have_count(0);
    expect(&backlog.get_by_text("Only for later")).to_be_visible();
    page.press("Control+Shift+B");
    expect(&card(&page, "task-first")).to_be_visible();
    let on_board = page
        .get_by_test_id("swimlane")
        .get_by_text("Only for later");
    expect(&on_board).to_have_count(0);
}

fn new_task_key_without_project() {
    let page = open_with(SIZE, &[]);
    let welcome = page.get_by_test_id("welcome-open-project");
    expect(&welcome).to_be_visible();
    page.press("Control+N");
    // Opening a project afterwards is surely later than anything the press did.
    welcome.click();
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
    expect(&title_input(&page)).to_have_count(0);
}

/// How often the page asked the core for the tasks since the card was lifted.
#[track_caller]
fn board_reads(page: &Page) -> u64 {
    page.read("() => window.__getIpcCallCounts()['tasks.list'] ?? 0", ())
}

/// Lifts the first card. Then an automation moves another one while the pointer holds it.
#[track_caller]
fn lift_and_move_another(page: &Page) {
    let (x, y) = card(page, "task-first").bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 14.0, y, 4);
    expect(&page.locator(".drag-overlay")).to_be_visible();
    // The last push is held back by nothing. Its words on a card show that the one before it has been handled.
    page.evaluate_with(
        "async (project) => {
          window.__resetIpcCallCounts();
          await window.electronAPI.tasks.move({
            taskId: 'task-mover', targetSwimlaneId: 'lane-Testing', targetPosition: 0,
          });
          window.__mockFireTaskAutoMoved('task-mover', 'lane-Testing', 'Moved elsewhere', project);
          window.__mockFireSpawnProgress('task-second', 'Preparing the second card');
        }",
        PROJECT,
    );
    let label = card(page, "task-second").get_by_text("Preparing the second card");
    expect(&label).to_be_visible();
}

fn mover_in(page: &Page, name: &str) -> Locator {
    lane(page, name).locator(r#"[data-task-id="task-mover"]"#)
}

fn move_during_drag() {
    let page = open();
    lift_and_move_another(&page);
    expect(&mover_in(&page, "Planning")).to_be_visible();
    expect(&page.locator(".drag-overlay")).to_be_visible();
    assert_eq!(
        board_reads(&page),
        0,
        "the board was read again during the drag"
    );
    page.mouse_up();
    poll(|| board_reads(&page)).until(|count| *count > 0);
    expect(&mover_in(&page, "Testing")).to_be_visible();
    expect(&mover_in(&page, "Planning")).to_have_count(0);
}

fn board_left_during_drag() {
    let page = open();
    lift_and_move_another(&page);
    page.press("Control+Shift+B");
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    page.mouse_up();
    page.press("Control+Shift+B");
    expect(&mover_in(&page, "Testing")).to_be_visible();
    expect(&page.locator(".drag-overlay")).to_have_count(0);
    expect(&lane(&page, "To Do").locator("[data-task-id]")).to_have_count(2);
}

/// Tells the page that an agent runs for the first card.
#[track_caller]
fn fire_session(page: &Page, id: &str) {
    page.evaluate_with(
        "({ id, project }) => {
          window.__mockFireStatus(id, {
            id, taskId: 'task-first', projectId: project, pid: 4343, status: 'running', shell: 'bash',
            cwd: '/mock/card-gaps', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
            agentSessionId: 'agent-' + id,
          });
        }",
        json!({ "id": id, "project": PROJECT }),
    );
}

fn session_arrives() {
    let page = open();
    card(&page, "task-first").click();
    let form = page.get_by_test_id("task-detail-edit-scroll");
    expect(&form).to_be_visible();
    form.get_by_test_id("task-description")
        .fill("Written while nobody was running it");
    fire_session(&page, "session-arrived");
    expect(&form).to_have_count(0);
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
    let description = || {
        page.evaluate(
            "async () => (await window.electronAPI.tasks.list())
              .find((task) => task.id === 'task-first')?.description",
        )
    };
    poll(description).to_be("Written while nobody was running it");
}

fn session_is_there() {
    let page = open();
    poll(|| page.evaluate("() => typeof window.__mockFireStatus")).to_be("function");
    fire_session(&page, "session-early");
    card(&page, "task-first").click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    expect(&dialog.get_by_test_id("terminal-tab-container")).to_be_visible();
    expect(&dialog.get_by_test_id("task-detail-edit-scroll")).to_have_count(0);
}

fn one_window_each() {
    let page = open();
    // The task whose window is on top where the first two lie over each other.
    let in_front = || -> Value {
        let second = window_of(&page, "task-second").try_bounding_box();
        let first = window_of(&page, "task-first").try_bounding_box();
        let (Some(second), Some(first)) = (second, first) else {
            return Value::Null;
        };
        let x = f64::midpoint(second.x.max(first.x), second.right().min(first.right()));
        let y = f64::midpoint(second.y.max(first.y), second.bottom().min(first.bottom()));
        page.evaluate_with(
            "([x, y]) => document.elementFromPoint(x, y)
              ?.closest('[data-detail-task-id]')?.getAttribute('data-detail-task-id') ?? null",
            [x, y],
        )
    };
    // An open window can cover the other cards, so those hear the click through the page.
    let click_covered = |task: &str| card(&page, task).dispatch_event("click", &Value::Null);

    card(&page, "task-first").dblclick();
    expect(&window_of(&page, "task-first")).to_have_count(1);
    click_covered("task-second");
    expect(&window_of(&page, "task-second")).to_have_count(1);
    poll(in_front).to_be("task-second");
    click_covered("task-first");
    click_covered("task-first");
    // A third window is surely later than anything the second click did.
    click_covered("task-mover");
    expect(&window_of(&page, "task-mover")).to_have_count(1);
    expect(&window_of(&page, "task-first")).to_have_count(1);
    expect(&window_of(&page, "task-second")).to_have_count(1);
}

/// Tells the page that an automation of this task failed, and gives back the notice about it.
#[track_caller]
fn fail_automation(page: &Page, task: &str) -> Locator {
    poll(|| page.evaluate("() => typeof window.__mockFireAutomationRunFailed")).to_be("function");
    page.evaluate_with(
        "({ task, project }) => {
          window.__mockFireAutomationRunFailed({
            runId: 'run-1', automationId: 'automation-1', automationName: 'Notify', columnName: 'Planning',
            taskId: task, taskTitle: 'Failed card', projectId: project, status: 'failed',
            detail: 'Webhook returned 500',
          });
        }",
        json!({ "task": task, "project": PROJECT }),
    );
    let toast = page.get_by_test_id("toast").having_text("Failed card");
    expect(&toast).to_be_visible();
    toast
}

fn notice_button_and_card() {
    let page = open();
    page.evaluate(
        "() => {
          window.electronAPI.automations.runAgain = () => (
            Promise.resolve({ ok: true, status: 'succeeded', detail: '' })
          );
        }",
    );
    let toast = fail_automation(&page, "task-second");
    toast.get_by_test_id("toast-action").click();
    expect(&page.get_by_test_id("toast").having_text("Ran again")).to_be_visible();
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(0);

    let again = fail_automation(&page, "task-first");
    again.get_by_test_id("toast-body").click();
    expect(&window_of(&page, "task-first")).to_be_visible();
}

fn notice_of_deleted_task() {
    let page = open();
    let toast = fail_automation(&page, "task-gone");
    toast.get_by_test_id("toast-body").click();
    // The window of a real card is surely later than anything the notice did.
    card(&page, "task-second").click();
    expect(&page.locator(r#"[data-detail-task-id="task-second"]"#)).to_be_visible();
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(1);
    // An empty window would have no dialog in it, so the windows are counted too.
    expect(&page.locator(r#"[data-testid^="window-frame-"]"#)).to_have_count(1);
}
