//! Pause, resume, edit and move for a task: from its card on the Workflows canvas, its window in the Agent Monitor and its card on the
//! board. Without these tests they could reach the wrong project, a board could show what is no longer true, and a pause that was refused
//! could look like one that was made.
use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::app::fill;
use crate::board::{open_context_menu_on, toast_count_right_now};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::monitor_writes::{
    self, Asked, OTHER_PROJECT_ID, PROJECT_ID, Task, board_card, board_reads, calls, card_in_lane,
    fail_suspend_after_commit, forget_call_counts, hold_next_suspend, is_suspend_held,
    move_projects, open_monitor, release_suspend, session_id_of, switch_to_project,
    visit_other_board_and_back,
};
use crate::page::Page;
use crate::runner::File;
use crate::values::Soft;
use crate::workflow_seed::canvas_card;
use crate::workflows_page::{close_workflows_page, open_workflow_on_page};

pub const FILE: File = File::free(&[
    (
        "Task menu session row on the Workflows canvas > Pause session on a card of this board pauses the task with the open project",
        pause_on_this_board,
    ),
    (
        "Task menu session row on the Workflows canvas > Pause session on a card of another board is stamped with that board's project",
        pause_on_another_board,
    ),
    (
        "Task menu session row on the Workflows canvas > Pause session on a card of another board reloads that board when it is open by the time the pause lands",
        pause_while_its_board_opens,
    ),
    (
        "Task menu session row on the Workflows canvas > Pause session on a card of this board drops its snapshot when the user left the board before the pause lands",
        pause_after_leaving,
    ),
    (
        "Task menu session row on the Workflows canvas > Pause session on a card of another board that commits and then fails still drops that board snapshot",
        pause_that_fails_late,
    ),
    (
        "Move to on a Workflows canvas card of another board > switching to that board afterwards shows the card in its new column",
        move_then_switch,
    ),
    (
        "Move to on a Workflows canvas card of another board > a move that lands and then fails still reaches that board",
        move_that_fails_late,
    ),
    (
        "Move to on a Workflows canvas card of another board > switching to that board while the move is in flight reloads it when the move lands",
        move_while_its_board_opens,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > the mount-time reconcile probe carries the task's project",
        probe_as_the_window_opens,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > opening the task asks main to resume it, stamped with the task's project",
        open_asks_to_resume,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > opening the task's edit form from the row menu does not ask main to resume it",
        edit_does_not_ask_to_resume,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > Edit from the row menu reaches a detail that is already open, and only that once",
        edit_in_an_open_window,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > the header Resume is stamped with the task's project",
        resume_from_the_header,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > picking a command from the kebab pauses and resumes with the task's project",
        command_from_the_kebab,
    ),
    (
        "Task detail session writes in the Agent Monitor for a task of another project > Reset session after a failed resume is stamped with the task's project",
        reset_after_a_failed_resume,
    ),
    (
        "Task menu session row outcomes on the board > a pause main refuses toasts the reason and leaves the card reading as running",
        refused_pause,
    ),
    (
        "Task menu session row outcomes on the board > a resume that hands back the session the card already showed says it reconnected",
        resume_of_a_live_session,
    ),
    (
        "Task menu session row outcomes on the board > a resume that starts a new session does not say it reconnected",
        resume_with_a_new_session,
    ),
]);

const TASK: &str = "task-session-hosts";
/// A task of the open project whose agent runs.
const RUNNING: Task = Task {
    id: TASK,
    display_id: 81,
    title: "Workflow task",
    lane: "Executing",
    worktree: false,
    session: true,
    session_status: None,
    archived: false,
    other_project: false,
};
const RUNNING_ELSEWHERE: Task = Task {
    other_project: true,
    ..RUNNING
};
const PAUSED: Task = Task {
    session_status: Some("suspended"),
    ..RUNNING
};
const PAUSED_ELSEWHERE: Task = Task {
    other_project: true,
    ..PAUSED
};

#[track_caller]
fn launch(task: Task) -> Page {
    monitor_writes::launch(&[task], false, "")
}

/// The same with the task in a workflow, which is `running` or `paused`.
#[track_caller]
fn launch_in_workflow(task: Task, state: &str) -> Page {
    let workflow = fill(
        include_str!("seeds/task_menu_session_toggle_hosts.js"),
        &[("PROJECT", PROJECT_ID), ("STATE", state), ("TASK", TASK)],
    );
    monitor_writes::launch(&[task], false, &workflow)
}

#[track_caller]
fn open_card_menu(page: &Page) -> Locator {
    card_in_lane(page, "Executing", TASK).right_click();
    let menu = page.get_by_test_id("task-context-menu");
    menu.wait_visible(10_000);
    menu
}

/// Opens the workflow, and the menu of the task's card on its canvas.
#[track_caller]
fn open_canvas_menu(page: &Page) -> Locator {
    open_workflow_on_page(page, Some("Session toggle"));
    canvas_card(page, TASK).right_click();
    let menu = page.get_by_test_id("workflow-card-menu");
    menu.wait_visible(10_000);
    menu
}

/// The row with Pause session or Resume session.
fn session_row(menu: &Locator) -> Locator {
    menu.get_by_test_id("context-toggle-session")
}

/// The title of the task's row in the Agent Monitor.
fn monitor_row_title(page: &Page) -> Locator {
    let row = format!(r#"[data-session-id="{}"]"#, session_id_of(TASK));
    page.get_by_test_id("monitor-page")
        .locator(&row)
        .get_by_test_id("monitor-card-title")
}

/// The windows over the Agent Monitor.
fn monitor_window(page: &Page) -> Locator {
    page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#)
}

/// Opens the Agent Monitor, and the window of the task there.
#[track_caller]
fn open_in_monitor(page: &Page) -> Locator {
    open_monitor(page);
    monitor_row_title(page).click();
    let window = monitor_window(page);
    expect(&window).to_have_count(1);
    window
}

fn toast(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("toast").having_text(words)
}

/// One call for the task, with this project.
fn once(project: &str) -> Vec<(String, Option<String>)> {
    vec![(TASK.to_owned(), Some(project.to_owned()))]
}

/// Waits until the core was asked for it once, with this project.
#[track_caller]
fn expect_asked_once(page: &Page, asked: Asked, project: &str) {
    poll(|| calls(page, asked)).to_be(once(project));
}

/// What the page asked the core to resume because the task was opened.
#[track_caller]
fn resumes_on_open(page: &Page) -> Value {
    page.evaluate("() => window.__mockResumeOnOpenCalls ?? []")
}

/// Which board is open. The mock shows a task without a project on each of them, so a card does not say it.
#[track_caller]
fn expect_open(page: &Page, name: &str) {
    expect(&page.get_by_test_id("titlebar-project-name")).to_have_text(name);
}

/// Opens the board of the task and comes back, so that it is kept as it is now. A board that was never open is read when it opens, and
/// then shows the truth whatever the menu did.
#[track_caller]
fn keep_other_board(page: &Page) {
    switch_to_project(page, OTHER_PROJECT_ID);
    expect(&card_in_lane(page, "Executing", TASK)).to_be_visible();
    switch_to_project(page, PROJECT_ID);
    expect(&board_card(page, TASK)).to_have_count(0);
}

/// Leaves the Workflows page first, because it lies over the list of projects.
#[track_caller]
fn show_other_board(page: &Page) {
    close_workflows_page(page);
    switch_to_project(page, OTHER_PROJECT_ID);
}

/// Picks Code Review under Move to. Done would put the card away, and To Do is refused.
#[track_caller]
fn move_from_canvas(page: &Page) {
    open_canvas_menu(page)
        .get_by_test_id("context-move-to")
        .having_text("Code Review")
        .click();
}

/// The board of the other project is kept, and its task is in a workflow that is paused. A running one locks most moves by hand.
#[track_caller]
fn launch_for_a_move() -> Page {
    let task = Task {
        session: false,
        ..RUNNING_ELSEWHERE
    };
    let page = launch_in_workflow(task, "paused");
    keep_other_board(&page);
    page
}

fn pause_on_this_board() {
    let page = launch_in_workflow(RUNNING, "running");
    let menu = open_canvas_menu(&page);
    let row = session_row(&menu);
    expect(&row).to_have_text("Pause session");
    expect(&row).to_have_attribute("data-session-state", "active");

    row.click();
    expect(&menu).to_have_count(0);
    expect_asked_once(&page, Asked::Suspend, PROJECT_ID);
}

fn pause_on_another_board() {
    let page = launch_in_workflow(RUNNING_ELSEWHERE, "running");
    let menu = open_canvas_menu(&page);
    let row = session_row(&menu);
    expect(&row).to_have_text("Pause session");

    row.click();
    expect(&menu).to_have_count(0);
    expect_asked_once(&page, Asked::Suspend, OTHER_PROJECT_ID);
}

/// The kept board is shown before the pause is over, so it still has the old session. It has to be read again when the pause ends.
fn pause_while_its_board_opens() {
    let page = launch_in_workflow(RUNNING_ELSEWHERE, "running");
    keep_other_board(&page);
    hold_next_suspend(&page);
    session_row(&open_canvas_menu(&page)).click();
    poll(|| is_suspend_held(&page)).to_be(true);

    show_other_board(&page);
    expect(&card_in_lane(&page, "Executing", TASK)).to_be_visible();
    forget_call_counts(&page);
    release_suspend(&page);
    expect_asked_once(&page, Asked::Suspend, OTHER_PROJECT_ID);
    poll(|| board_reads(&page)).until(|reads| *reads > 0);
}

/// The other way round: this board is kept when the user leaves it, and the pause that ends later has to throw the kept one away.
fn pause_after_leaving() {
    let page = launch_in_workflow(RUNNING, "running");
    visit_other_board_and_back(&page);
    hold_next_suspend(&page);
    session_row(&open_canvas_menu(&page)).click();
    poll(|| is_suspend_held(&page)).to_be(true);

    show_other_board(&page);
    expect_open(&page, "Monitor Writes Other");
    release_suspend(&page);
    expect_asked_once(&page, Asked::Suspend, PROJECT_ID);

    forget_call_counts(&page);
    switch_to_project(&page, PROJECT_ID);
    expect_open(&page, "Monitor Writes Test");
    expect(&card_in_lane(&page, "Executing", TASK)).to_be_visible();
    poll(|| board_reads(&page)).until(|reads| *reads > 0);
}

/// The core takes the session off the task before it stops the agent. So a pause that fails has changed the task all the same.
fn pause_that_fails_late() {
    let page = launch_in_workflow(RUNNING_ELSEWHERE, "running");
    keep_other_board(&page);
    fail_suspend_after_commit(&page, "PTY did not stop after the pause committed");
    session_row(&open_canvas_menu(&page)).click();

    let toast = toast(&page, "Couldn't pause session");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("PTY did not stop after the pause committed.");
    assert_eq!(calls(&page, Asked::Suspend), once(OTHER_PROJECT_ID));

    // What the way back to this board reads is not counted, only what the other one does.
    close_workflows_page(&page);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    forget_call_counts(&page);
    switch_to_project(&page, OTHER_PROJECT_ID);
    expect_open(&page, "Monitor Writes Other");
    poll(|| board_reads(&page)).until(|reads| *reads > 0);
}

fn move_then_switch() {
    let page = launch_for_a_move();
    move_from_canvas(&page);
    poll(|| move_projects(&page)).to_be(vec![Some(OTHER_PROJECT_ID.to_owned())]);
    // The move is over while this board is still the open one.
    let moved = toast(&page, r#""Workflow task" is now in Code Review."#);
    expect(&moved).to_have_count(1);
    expect(&moved.get_by_test_id("toast-title")).to_have_text("Task moved");

    show_other_board(&page);
    expect(&card_in_lane(&page, "Code Review", TASK)).to_be_visible();
}

/// The core can write the move and then fail to start the agent of the new column. The card is in that column all the same.
fn move_that_fails_late() {
    let page = launch_for_a_move();
    page.evaluate("() => { window.__mockMoveRejectAfterCommit = 'Agent failed to start'; }");
    move_from_canvas(&page);
    let failure = toast(&page, "Couldn't move task");
    expect(&failure.get_by_test_id("toast-body"))
        .to_have_text(r#""Workflow task": Agent failed to start."#);

    show_other_board(&page);
    expect(&card_in_lane(&page, "Code Review", TASK)).to_be_visible();
}

fn move_while_its_board_opens() {
    let page = launch_for_a_move();
    page.evaluate("() => { window.__mockTaskMoveDeferred = true; }");
    move_from_canvas(&page);
    poll(|| move_projects(&page)).to_be(vec![Some(OTHER_PROJECT_ID.to_owned())]);

    show_other_board(&page);
    expect(&card_in_lane(&page, "Executing", TASK)).to_be_visible();

    page.evaluate(
        "() => {
          if (!window.__mockTaskMoveResolve) throw new Error('the mock is not holding a move');
          window.__mockTaskMoveResolve();
        }",
    );
    expect(&card_in_lane(&page, "Code Review", TASK)).to_be_visible();
}

/// A window that opens on a paused task asks the core whether its agent runs after all.
fn probe_as_the_window_opens() {
    let page = launch(PAUSED_ELSEWHERE);
    open_in_monitor(&page);
    // How often it asks is not what matters, only for which project.
    let asked_for = || -> BTreeSet<Option<String>> {
        calls(&page, Asked::Reconcile)
            .into_iter()
            .filter(|(task, _)| task == TASK)
            .map(|(_, project)| project)
            .collect()
    };
    poll(asked_for).to_be(BTreeSet::from([Some(OTHER_PROJECT_ID.to_owned())]));
}

fn open_asks_to_resume() {
    let page = launch(PAUSED_ELSEWHERE);
    open_in_monitor(&page);
    poll(|| resumes_on_open(&page))
        .to_be(json!([{ "taskId": TASK, "projectId": OTHER_PROJECT_ID }]));
}

/// The form is not the agent, so a paused task stays paused behind it.
fn edit_does_not_ask_to_resume() {
    let page = launch(PAUSED_ELSEWHERE);
    open_monitor(&page);
    monitor_row_title(&page).right_click();
    page.get_by_test_id("context-edit-task").click();
    expect(&monitor_window(&page)).to_have_count(1);

    // The page asks before the window opens, so a wrong one would be there by now.
    assert_eq!(resumes_on_open(&page), json!([]));
}

/// The menu of the task's row, from the row itself, because the open window can lie over it.
#[track_caller]
fn edit_from_the_row(page: &Page) {
    open_context_menu_on(&monitor_row_title(page));
    page.get_by_test_id("context-edit-task").click();
}

/// Closes the windows over the Agent Monitor through the store, which does not ask about what was typed.
#[track_caller]
fn close_monitor_windows(page: &Page) {
    page.evaluate(
        "() => {
          const state = window.__zustandStores.monitorWindows.getState();
          for (const id of Object.keys(state.windows)) state.closeWindow(id);
        }",
    );
    expect(&monitor_window(page)).to_have_count(0);
}

/// The window of a task shows the task and not its form.
#[track_caller]
fn expect_no_form(window: &Locator) {
    expect(&window.get_by_test_id("task-detail-dialog")).to_be_visible();
    expect(&window.get_by_test_id("task-detail-edit-scroll")).to_have_count(0);
}

/// Edit is for one opening. However the core answers to it, the next plain click on the row shows the task and not its form.
fn edit_in_an_open_window() {
    let page = launch(RUNNING);
    let window = open_in_monitor(&page);
    let form = window.get_by_test_id("task-detail-edit-scroll");
    let body = window.get_by_test_id("task-detail-body-slot");
    expect_no_form(&window);

    // The core says that the window is already open. The form takes the place of the body, because no browser is open in it.
    edit_from_the_row(&page);
    let mut soft = Soft::default();
    soft.check(|| expect(&form).to_be_visible());
    soft.check(|| expect(&body).to_have_count(0));
    soft.end();
    close_monitor_windows(&page);
    monitor_row_title(&page).click();
    expect_no_form(&window);
    expect(&body).to_have_count(1);

    // The core has not heard of the window yet, as with two quick requests, and says to open it here.
    page.evaluate_with(
        "(suffix) => {
          const owners = window.electronAPI.taskDetailOwnership.__owners;
          for (const key of Object.keys(owners)) if (key.endsWith(suffix)) delete owners[key];
        }",
        format!(":{TASK}"),
    );
    edit_from_the_row(&page);
    expect(&form).to_be_visible();
    close_monitor_windows(&page);
    monitor_row_title(&page).click();
    expect_no_form(&window);

    // The core refuses once, so nothing opens.
    close_monitor_windows(&page);
    page.evaluate(
        "() => {
          const ownership = window.electronAPI.taskDetailOwnership;
          const requestOpen = ownership.requestOpen;
          ownership.requestOpen = () => {
            ownership.requestOpen = requestOpen;
            return Promise.reject(new Error('main refused the open'));
          };
        }",
    );
    edit_from_the_row(&page);
    expect(&window).to_have_count(0);
    monitor_row_title(&page).click();
    expect_no_form(&window);
}

fn resume_from_the_header() {
    let page = launch(PAUSED_ELSEWHERE);
    let window = open_in_monitor(&page);
    let button = window.get_by_test_id("header-toggle-session-btn");
    expect(&button).to_have_attribute("data-session-state", "suspended");

    button.click();
    expect_asked_once(&page, Asked::Resume, OTHER_PROJECT_ID);
}

/// A command starts the agent again: a pause, and a resume that has the command as its prompt.
fn command_from_the_kebab() {
    let page = launch(RUNNING_ELSEWHERE);
    let window = open_in_monitor(&page);
    // The mock keeps the project of a resume and not its prompt.
    page.evaluate(
        "() => {
          window.__resumePrompts = [];
          const { agent, sessions } = window.electronAPI;
          agent.listCommands = async () => [{
            name: 'hosts-check', displayName: '/hosts-check', description: 'Run from the detail kebab', argumentHint: '', source: 'command',
          }];
          const resume = sessions.resume;
          sessions.resume = async (task, prompt, project) => {
            window.__resumePrompts.push(prompt);
            return resume(task, prompt, project);
          };
        }",
    );

    window.locator(r#"button[aria-label="Actions"]"#).click();
    // The pointer alone opens the list, and a click would close it again. It lies outside of the window.
    page.get_by_test_id("kebab-commands-button").hover();
    page.locator("[data-command-item]")
        .having_text("/hosts-check")
        .click();

    expect_asked_once(&page, Asked::Suspend, OTHER_PROJECT_ID);
    expect_asked_once(&page, Asked::Resume, OTHER_PROJECT_ID);
    let prompts = page.evaluate("() => window.__resumePrompts");
    assert_eq!(prompts, json!(["/hosts-check"]));
}

/// Reset session is there only after a resume has failed.
fn reset_after_a_failed_resume() {
    let page = launch(PAUSED_ELSEWHERE);
    let window = open_in_monitor(&page);
    page.evaluate(
        "() => {
          window.electronAPI.sessions.resume = async () => { throw new Error('Session could not be revived'); };
        }",
    );

    window.get_by_test_id("header-toggle-session-btn").click();
    window
        .get_by_role(&Role::named("button", "Reset session"))
        .click();
    expect_asked_once(&page, Asked::Reset, OTHER_PROJECT_ID);
}

/// The card shows the pause before the core has answered. When the core refuses, the page asks it for the session that still runs.
fn refused_pause() {
    let page = launch(RUNNING);
    page.evaluate(
        "() => {
          window.electronAPI.sessions.suspend = async () => { throw new Error('PTY refused to stop'); };
        }",
    );
    let menu = open_card_menu(&page);
    session_row(&menu).click();
    expect(&menu).to_have_count(0);
    let toast = toast(&page, "Couldn't pause session");
    expect(&toast.get_by_test_id("toast-body")).to_have_text("PTY refused to stop.");

    // The toast comes after the card was put right, so the menu shows how it is now.
    let row = session_row(&open_card_menu(&page));
    expect(&row).to_have_text("Pause session");
    expect(&row).to_have_attribute("data-session-state", "active");
    assert_eq!(calls(&page, Asked::Reconcile), once(PROJECT_ID));
}

/// The core found the agent still at work and started none, so it gives back the session that the card had.
fn resume_of_a_live_session() {
    let page = launch(PAUSED);
    page.evaluate_with(
        "({ id, taskId, projectId }) => {
          window.electronAPI.sessions.resume = async () => ({
            id, taskId, projectId, pid: 9001, status: 'running', shell: 'bash', cwd: '/mock/monitor-writes',
            startedAt: new Date().toISOString(), exitCode: null, resuming: false,
          });
        }",
        json!({ "id": session_id_of(TASK), "taskId": TASK, "projectId": PROJECT_ID }),
    );
    let row = session_row(&open_card_menu(&page));
    expect(&row).to_have_text("Resume session");
    row.click();

    let toast = toast(&page, "Reconnected");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Reconnected");
    expect(&toast.get_by_test_id("toast-body")).to_have_text("The session was already running.");
}

fn resume_with_a_new_session() {
    let page = launch(PAUSED);
    session_row(&open_card_menu(&page)).click();
    expect_asked_once(&page, Asked::Resume, PROJECT_ID);

    // A toast would come before the menu can offer a pause again.
    let menu = open_card_menu(&page);
    expect(&session_row(&menu)).to_have_text("Pause session");
    assert_eq!(toast_count_right_now(&page, "Reconnected"), 0);
}
