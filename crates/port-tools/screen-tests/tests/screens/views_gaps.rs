//! The pages beside the board: the monitor, search, a planned task, mentions, usage, workflows, a conversation and a new project. Without
//! these a click can open the wrong task, a late answer can fill the wrong field, or Escape can close the page a person is typing in.
use serde_json::{Value, json};

use crate::app::{fill, mark_first_output, open_app_after, settle_frames, written_to_session};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::workflows_page::{open_workflow_on_page, workflow_row};

pub const FILE: File = File::free(&[
    (
        "the monitor closes the detail of a task that is deleted while it is open",
        deleted_in_monitor,
    ),
    (
        "open on board for a task of another project switches the board and opens the window of that task",
        open_on_board,
    ),
    (
        "a quick find hit of another project switches to it and opens its own task, not the one with the same number here",
        find_in_another_project,
    ),
    (
        "choosing another project in the planned task form puts the chosen base branch and profile back to its defaults",
        planned_in_another_project,
    ),
    (
        "Escape on the usage page closes an open picker or the settings first, and only then the page",
        escape_on_usage,
    ),
    (
        "a project row of the usage page shows that project without switching the board, and one with no activity tracked draws no broken number",
        usage_of_a_row,
    ),
    (
        "a late answer for what was typed before does not replace the file list, and a path with spaces is written whole",
        late_answer,
    ),
    (
        "with no matching file, Enter in the description is swallowed by the open menu",
        no_matching_file,
    ),
    (
        "Escape in the workflows search box or in the workflow agent terminal leaves the page open",
        escape_on_workflows,
    ),
    (
        "a far scrollbar drag through turns with no time shows no date, and a page that lands after the drag came back does not replace the rows",
        far_drag,
    ),
    (
        "a folder suggestion picked with the mouse leaves the focus in the Directory field",
        folder_suggestion,
    ),
]);

/// What a case may take, in milliseconds.
const LIMIT: u64 = 45_000;
const LONG_NAME: &str = "Gap There with a very long project name that goes on and on and on past every column width there is";
/// A part of it that no other project has.
const PART_OF_LONG_NAME: &str = "very long project name";

/// Two projects that each hold a task number 3. The first one is open, and the monitor has the task of the second.
#[track_caller]
fn open() -> Page {
    open_with("Gap There", &[], &[])
}

/// `there` is the name of the second project. `first` runs before the mock, and `more` after its seed.
#[track_caller]
fn open_with(there: &str, first: &[&str], more: &[&str]) -> Page {
    set_timeout(LIMIT);
    let how = Open {
        size: Some((1700, 1000)),
        ..Open::default()
    };
    let name = json!(there).to_string();
    let seed = fill(
        include_str!("seeds/views_gaps.js"),
        &[("THERE_NAME", &name)],
    );
    let mut scripts = vec![seed.as_str()];
    scripts.extend(more);
    let page = open_app_after(&how, first, &scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
    page
}

/// The card of the task of the open project, and that of the other one.
fn cards(page: &Page) -> (Locator, Locator) {
    (
        page.locator(r#"[data-task-id="task-here"]"#),
        page.locator(r#"[data-task-id="task-there"]"#),
    )
}

/// Opens the monitor, and gives back the title in the row of the other project's task.
#[track_caller]
fn open_monitor(page: &Page) -> Locator {
    page.get_by_test_id("agent-monitor-button").click();
    expect(&page.get_by_test_id("monitor-grid")).to_be_visible();
    page.locator(r#"[data-session-id="sess-there"]"#)
        .get_by_test_id("monitor-card-title")
}

/// The window of the other project's task is open.
#[track_caller]
fn expect_far_window(page: &Page) {
    expect(&page.get_by_test_id("task-detail-dialog"))
        .to_have_attribute("data-detail-task-id", "task-there");
}

fn deleted_in_monitor() {
    let page = open();
    open_monitor(&page).click();
    expect_far_window(&page);
    page.evaluate(
        "() => {
          window.electronAPI.monitor.getTaskDetail = async () => null;
          const rows = window.__mockMonitorRows.map((row) => ({ ...row, taskTitle: 'Far side task gone' }));
          window.__mockFireMonitorChanged(rows);
        }",
    );
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(0);
    expect(&page.get_by_test_id("monitor-page")).to_be_visible();
}

fn open_on_board() {
    let page = open();
    open_monitor(&page).right_click();
    page.get_by_text("Open on board").click();
    expect_far_window(&page);
    expect(&page.get_by_test_id("monitor-page")).to_have_count(0);
    let (here, there) = cards(&page);
    expect(&there).to_be_visible();
    expect(&here).to_have_count(0);
}

fn find_in_another_project() {
    let page = open();
    let (here, there) = cards(&page);
    expect(&here).to_be_visible();
    page.press("Control+Shift+F");
    page.get_by_test_id("search-palette-input").fill("far");
    page.locator(r#"[data-result-kind="task"]"#).click();
    expect_far_window(&page);
    expect(&there).to_be_visible();
    expect(&here).to_have_count(0);
}

fn planned_in_another_project() {
    let page = open_with(
        "Gap There",
        &["window.__mockBoardProfiles = [{ id: 'profile-heavy', name: 'Heavy', columns: {} }];"],
        &[include_str!("seeds/views_gaps_plan.js")],
    );
    open_workflow_on_page(&page, Some("Gap plan"));
    page.locator(r#"[data-testid="workflow-canvas-card"][data-workflow-task-key="task-1"]"#)
        .dblclick();
    let dialog = page.get_by_test_id("new-task-dialog");
    let branch = dialog.get_by_test_id("branch-picker-chip");
    let profile = dialog.get_by_test_id("task-profile-select");
    branch.click();
    page.get_by_test_id("branch-picker-dropdown")
        .get_by_role(&Role::named("button", "develop"))
        .click();
    profile.select_option("profile-heavy");
    expect(&branch).to_contain_text("develop");

    // Neither of the two is there in the other project.
    dialog
        .locator(r#"input[data-testid="workflow-task-project"]"#)
        .click();
    page.get_by_test_id("workflow-task-project-option-proj-gap-phone")
        .click();
    expect(&branch).to_contain_text("trunk");
    expect(&profile).to_have_value("");
    expect(&profile.locator("option")).to_have_texts(&["Default", "Phone"]);
}

fn escape_on_usage() {
    let page = open();
    page.get_by_test_id("usage-stats-button").click();
    let usage = page.get_by_test_id("stats-page");
    expect(&usage).to_be_visible();
    for (button, opened) in [
        ("stats-scope-trigger", "stats-scope-option-all"),
        ("stats-custom-trigger", "stats-custom-from"),
        ("settings-button", "settings-panel"),
    ] {
        let opened = page.get_by_test_id(opened);
        page.get_by_test_id(button).click();
        expect(&opened).to_be_visible();
        page.press("Escape");
        expect(&opened).to_have_count(0);
        let_any_close_finish(&page);
        expect(&usage).to_be_visible();
    }
    page.press("Escape");
    expect(&usage).to_have_count(0);
}

fn usage_of_a_row() {
    let page = open_with(LONG_NAME, &[], &[]);
    // The second row is of the other project, and nobody has followed the activity of its agents.
    page.evaluate_with(
        "(longName) => {
          const usage = window.electronAPI.usage;
          const original = usage.getDashboardStats.bind(usage);
          usage.getDashboardStats = async (...given) => {
            const stats = await original(...given);
            if (stats.perProject.length > 1) {
              const untracked = { ...stats.perProject[1], projectId: 'proj-gap-there', projectName: longName };
              for (const field of ['activeMs', 'waitingMs', 'activeSessionsCovered']) delete untracked[field];
              stats.perProject = [stats.perProject[0], untracked];
            }
            return stats;
          };
        }",
        LONG_NAME,
    );
    page.get_by_test_id("usage-stats-button").click();
    let scope = page.get_by_test_id("stats-scope-trigger");
    scope.click();
    page.get_by_test_id("stats-scope-option-all").click();
    let table = page.get_by_test_id("per-project-table");
    let rows = page.get_by_test_id("per-project-row");
    let untracked = rows.having_text(PART_OF_LONG_NAME);
    expect(&untracked).to_have_count(1);
    expect(&table).not().to_contain_text("NaN");
    let average = table.locator("th").having_text("Avg Active");
    average.click();
    expect(&rows.last()).to_contain_text(PART_OF_LONG_NAME);
    average.click();
    expect(&rows.first()).to_contain_text(PART_OF_LONG_NAME);

    untracked.click();
    expect(&table).to_have_count(0);
    expect(&scope).to_contain_text(PART_OF_LONG_NAME);
    page.get_by_test_id("app-rail-projects").click();
    let (here, there) = cards(&page);
    expect(&here).to_be_visible();
    expect(&there).to_have_count(0);
}

/// Opens the form for a new task, and gives back its description.
#[track_caller]
fn open_description(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .get_by_text("Add task")
        .click();
    page.get_by_test_id("task-description")
}

fn late_answer() {
    let page = open();
    let description = open_description(&page);
    let items = page.get_by_test_id("description-mention-item");
    // Each search for files waits until the test answers it.
    page.evaluate(
        "() => {
          window.__fileSearches = {};
          window.electronAPI.projects.searchEntries = ({ query }) => new Promise((resolve) => {
            window.__fileSearches[query] = resolve;
          });
        }",
    );
    let wait_for_search = |query: &str| {
        page.wait_for_function("(query) => query in window.__fileSearches", query, LIMIT);
    };
    let answer = |query: &str, paths: &[&str]| {
        wait_for_search(query);
        page.evaluate_with(
            "({ query, paths }) => {
              const entries = paths.map((path) => ({ path, kind: 'file' }));
              window.__fileSearches[query]({ entries, truncated: false });
            }",
            json!({ "query": query, "paths": paths }),
        );
    };

    description.fill("see @al");
    wait_for_search("al");
    description.fill("see @alpha");
    answer("alpha", &["docs/alpha notes été.md"]);
    expect(&items).to_have_count(1);
    answer("al", &["old/answer.ts", "old/other.ts"]);
    // By then the page has dealt with the late answer.
    settle_frames(&page, 2);
    expect(&items).to_have_count(1);
    expect(&items).to_contain_text("alpha notes");
    description.press("Enter");
    expect(&description).to_have_value("see @docs/alpha notes été.md ");
}

fn no_matching_file() {
    let page = open();
    let description = open_description(&page);
    description.fill("see @zzzqqq");
    expect(&page.get_by_test_id("description-mention-menu"))
        .to_contain_text("No matching files or folders.");
    description.press("Enter");
    description.press("x");
    expect(&description).to_have_value("see @zzzqqqx");
}

fn escape_on_workflows() {
    let page = open_with(
        "Gap There",
        &[],
        &[include_str!("seeds/views_gaps_escape.js")],
    );
    page.press("Control+Shift+L");
    let workflows = page.get_by_test_id("workflows-page");
    let search = page.get_by_test_id("workflows-search");
    search.fill("Esc");
    search.press("Escape");
    // Typing on is later than anything Escape did, and it opens no page that is closed.
    search.press_sequentially("ape");
    expect(&search).to_have_value("Escape");
    let_any_close_finish(&page);
    expect(&workflows).to_be_visible();

    workflow_row(&page, "Escape plan")
        .get_by_test_id("workflows-row-name")
        .click();
    let workflow = page.get_by_test_id("workflows-view");
    expect(&workflow).to_be_visible();
    page.wait_for_function(
        r#"() => document.querySelector('[data-testid="workflow-agent-terminal-pane"]')?.getAttribute('data-session-id')"#,
        (),
        LIMIT,
    );
    let terminal = page.get_by_test_id("workflow-agent-terminal-pane");
    let session = terminal
        .get_attribute("data-session-id")
        .expect("the terminal has its session by now");
    mark_first_output(&page, &session);
    let input = terminal.locator(".xterm-helper-textarea");
    input.focus();
    input.press("Escape");
    input.press("Escape");
    // Once the agent has this key, it is surely later than anything the other two did.
    input.press("x");
    poll(|| written_to_session(&page, &session)).until(|written| written.contains('x'));
    expect(&input).to_be_focused();
    let_any_close_finish(&page);
    // Escape could also go back to the list, so the workflow itself has to be there.
    expect(&workflow).to_be_visible();
    expect(&workflows).to_be_visible();
}

fn far_drag() {
    let page = open_with(
        "Gap There",
        &[],
        &[include_str!("seeds/views_gaps_conversation.js")],
    );
    page.evaluate(
        "() => { window.__zustandStores.session.getState().setConversationSessionId('sess-conv-gap'); }",
    );
    let newest = page.get_by_text("PAGED_TURN_199");
    expect(&newest).to_be_visible();
    // The view keeps itself at the end until somebody turns the wheel.
    page.get_by_test_id("conversation-scroll-container")
        .evaluate(
            "(element) => { element.dispatchEvent(new WheelEvent('wheel', { deltaY: 0 })); }",
        );
    // The window grows as it opens, and the scrollbar moves with it.
    page.get_by_test_id("conversation-view").evaluate(
        r#"async (element) => {
          const frame = element.closest('[data-testid^="window-frame-"]');
          await Promise.allSettled((frame?.getAnimations() ?? []).map((animation) => animation.finished));
        }"#,
    );

    let rail = page
        .get_by_test_id("conversation-scrollbar-rail")
        .bounding_box();
    let thumb = page.get_by_test_id("conversation-scrollbar-thumb");
    let skeleton = page.get_by_test_id("conversation-skeleton");
    thumb.hover();
    let (across, down) = thumb.bounding_box().middle();
    page.mouse_down();
    page.mouse_move(across, rail.y + rail.height * 0.25);
    expect(&skeleton).to_be_visible();
    // The turns have no time, so there is no date to show.
    expect(&page.get_by_test_id("conversation-scrollbar-bubble")).to_have_count(0);
    page.wait_for_function("() => '__releasePage' in window", Value::Null, LIMIT);

    // The page that the drag asked for comes when the pointer is back at the end.
    page.mouse_move(across, down);
    expect(&skeleton).to_have_count(0);
    page.evaluate("() => { window.__releasePage(); }");
    page.mouse_up();
    settle_frames(&page, 2);
    expect(&newest).to_be_visible();
    expect(&skeleton).to_have_count(0);
}

fn folder_suggestion() {
    let page = open();
    page.evaluate(
        "async () => {
          await window.electronAPI.ssh.addHost({
            name: 'Build server', destination: 'dev@host.example.test', signIn: { method: 'config' },
            expectedFingerprint: 'SHA256:x',
          });
        }",
    );
    page.get_by_test_id("sidebar-new-project-button").click();
    page.get_by_test_id("add-project-host").click();
    let field = page.get_by_test_id("add-remote-project-folder");
    field.fill("~/co");
    page.get_by_test_id("add-remote-project-suggestion")
        .having_text("code")
        .click();
    expect(&field).to_have_value("~/code/");
    expect(&field).to_be_focused();
    page.type_text("we");
    expect(&field).to_have_value("~/code/we");
}
