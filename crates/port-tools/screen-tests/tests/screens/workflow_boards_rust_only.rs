//! A workflow's task goes on any board of its project. Without this the form plans it on the first board without a word, and the page
//! does not say which board a task is on. 0.74.0 has one board in each project.
use serde_json::json;

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::values::matches;
use crate::workflow_seed::{PROJECT, WorkflowSeed, planned};
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[(
    "a planned task goes on the board that was picked, and opens on it again",
    planned_on_the_picked_board,
)]);

const OTHER_PROJECT: &str = "project-mobile";
const WORKFLOW: &str = "wf-draft";

/// Only the other project has two boards.
const BEFORE: &str = "
window.__mockProjectBoards = { 'project-mobile': [{ id: 'mobile-main', name: 'Default' }, { id: 'mobile-bugs', name: 'Bugfix' }] };
window.__mockGitBranchesByProject = { 'project-mobile': ['trunk', 'release/phone'] };
window.__mockBoardProfilesByProject = { 'project-mobile': [{ id: 'profile-phone', name: 'Phone', columns: {} }] };
";

/// The columns of both boards have the same names.
const AFTER: &str = "
window.__mockPreConfigure((state) => {
  state.projectConfigs['/mock/kangentic-mobile'] = { git: { defaultBaseBranch: 'trunk' } };
  for (const board of ['mobile-main', 'mobile-bugs']) {
    state.DEFAULT_SWIMLANES.forEach((template, position) => {
      state.swimlanes.push({
        ...template, id: `${board}-${position}`, board_id: board, projectId: 'project-mobile', position,
        created_at: new Date().toISOString(),
      });
    });
  }
});
";

/// Opens the one list of the form and takes an option. The list lies outside of the form.
#[track_caller]
fn choose(page: &Page, list: &Locator, id: &str, option: &str) {
    list.click();
    page.get_by_test_id(&format!("{id}-option-{option}"))
        .click();
}

fn planned_on_the_picked_board() {
    let seed = WorkflowSeed {
        other_projects: vec![json!({
            "id": OTHER_PROJECT, "name": "kangentic-mobile", "default_agent": "claude",
        })],
        workflows: vec![json!({
            "id": WORKFLOW, "title": "Theme tokens", "state": "draft", "color_slot": 2,
            "draft": { "tasks": [planned("task-1", "Token table")] },
        })],
        starts_agent: true,
        before: BEFORE.to_owned(),
        after: AFTER.to_owned(),
        size: Some((1700, 1000)),
        ..WorkflowSeed::default()
    };
    let page = seed.launch();
    open_workflow_on_page(&page, Some("Theme tokens"));
    page.get_by_test_id("workflow-add-task").click();
    let form = page.get_by_test_id("new-task-dialog");
    let project = form.locator(r#"input[data-testid="workflow-task-project"]"#);
    let board = form.locator(r#"input[data-testid="workflow-task-board"]"#);
    expect(&project).to_have_value("kangentic");
    expect(&board).to_have_count(0);

    choose(&page, &project, "workflow-task-project", OTHER_PROJECT);
    expect(&board).to_have_value("Default");
    let branch = form.get_by_test_id("branch-picker-chip");
    branch.click();
    page.get_by_test_id("branch-picker-dropdown")
        .locator("button")
        .having_text("release/phone")
        .click();
    let profile = form.get_by_test_id("task-profile-select");
    profile.select_option("profile-phone");

    // Another board of the same project keeps what is the project's.
    choose(&page, &board, "workflow-task-board", "mobile-bugs");
    expect(&board).to_have_value("Bugfix");
    expect(&branch).to_contain_text("release/phone");
    expect(&profile).to_have_value("profile-phone");
    form.get_by_placeholder("Task title")
        .fill("Crash on launch");
    form.get_by_role(&Role::named("button", "Create")).click();
    expect(&form).to_have_count(0);

    let saved = || {
        page.evaluate_with(
            "async ([project, workflow]) => {
              const { tasks } = await window.electronAPI.workflows.get(project, workflow);
              return tasks.find((task) => task.title === 'Crash on launch')?.planned ?? null;
            }",
            [PROJECT, WORKFLOW],
        )
    };
    let wanted = json!({
        "project_id": OTHER_PROJECT, "board_id": "mobile-bugs", "base_branch": "release/phone",
        "profile_id": "profile-phone",
    });
    poll(saved).until(|seen| matches(seen, &wanted));
    let card = page
        .get_by_test_id("workflow-canvas-card")
        .having_text("Crash on launch");
    expect(&card.get_by_test_id("workflow-card-project")).to_have_text("kangentic-mobile > Bugfix");

    card.dblclick();
    expect(&board).to_have_value("Bugfix");
}
