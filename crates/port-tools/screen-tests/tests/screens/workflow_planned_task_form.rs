//! The form of a task that is only planned in a workflow. Without these tests it loses what a user or the workflow agent chose, saves while
//! the agent works on the same plan, or shows the branches, profiles and agent of the wrong board.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::values::matches;
use crate::workflow_seed::{PROJECT, WorkflowSeed, agent_session, canvas_card, planned};
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[
    (
        "a planned task opens with the pencil, the project, Base branch and the run choice it holds",
        opens_as_planned,
    ),
    (
        "choosing Agent Override and saving writes the draft, and the task reopens with it",
        saves_override,
    ),
    (
        "Save waits with the reason while the workflow agent works",
        save_waits,
    ),
    (
        "Add task shows the same rows, and Create stores the board, the placement and the run choice",
        adds_task,
    ),
    (
        "on another board the form reads that board: its branches, base branch, Worktrees switch, agent and profiles",
        reads_other_board,
    ),
    (
        "a planned task on another board opens on that board, with the profile the agent set shown as itself",
        opens_on_other_board,
    ),
    (
        "a profile its board has since deleted shows as removed, and the select moves off it",
        removed_profile,
    ),
]);

const OTHER_PROJECT: &str = "project-mobile";
const WORKFLOW: &str = "wf-draft";

/// The profiles of the open board, and what the other one has of its own. The mock reads the first as it loads.
const BEFORE: &str = "
window.__mockBoardProfiles = [{ id: 'profile-heavy', name: 'Heavy', columns: {} }];
window.__mockGitBranchesByProject = { 'project-mobile': ['trunk', 'release/phone'] };
window.__mockBoardProfilesByProject = { 'project-mobile': [{ id: 'profile-phone', name: 'Phone', columns: {} }] };
";

/// The other board begins its branches at `trunk`, and has its Worktrees switch off.
const AFTER: &str = "
window.__mockPreConfigure((state) => {
  state.projectConfigs['/mock/kangentic-mobile'] = { git: { defaultBaseBranch: 'trunk', worktreesEnabled: false } };
});
";

/// A planned task with these choices.
fn planned_with(key: &str, title: &str, choices: Value) -> Value {
    let mut task = planned(key, title);
    let Value::Object(choices) = choices else {
        panic!("the choices are an object");
    };
    for (name, choice) in choices {
        task[name] = choice;
    }
    task
}

/// A page with an open workflow that has not started. Its own agent has planned it.
struct Plan {
    page: Page,
    form: Locator,
}

impl Plan {
    #[track_caller]
    fn open() -> Self {
        let tasks = [
            planned("task-1", "Token table"),
            // An agent of its own, in the folder of the project.
            planned_with(
                "task-2",
                "Token picker",
                json!({
                    "base_branch": "develop", "use_worktree": 0, "run_mode": "agent_override",
                    "profile_id": null, "agent_override": "claude", "model_override": null,
                    "effort_override": "high", "permission_mode": "plan",
                }),
            ),
            // On the other board, with a profile of that board.
            planned_with(
                "task-3",
                "Token picker on the phone",
                json!({
                    "project_id": OTHER_PROJECT, "base_branch": "release/phone",
                    "run_mode": "column_settings", "profile_id": "profile-phone",
                }),
            ),
            // With a profile that is gone.
            planned_with(
                "task-4",
                "Token audit",
                json!({ "run_mode": "column_settings", "profile_id": "profile-gone" }),
            ),
        ];
        let seed = WorkflowSeed {
            other_projects: vec![json!({
                "id": OTHER_PROJECT, "name": "kangentic-mobile", "default_agent": "codex",
            })],
            workflows: vec![json!({
                "id": WORKFLOW, "title": "Theme tokens", "state": "draft", "color_slot": 2,
                "draft": { "tasks": tasks },
            })],
            starts_agent: true,
            before: BEFORE.to_owned(),
            after: AFTER.to_owned(),
            size: Some((1700, 1000)),
            ..WorkflowSeed::default()
        };
        let page = seed.launch();
        open_workflow_on_page(&page, Some("Theme tokens"));
        let form = page.get_by_test_id("new-task-dialog");
        Self { page, form }
    }

    #[track_caller]
    fn edit(&self, key: &str) {
        canvas_card(&self.page, key).dblclick();
    }

    #[track_caller]
    fn add(&self) {
        self.page.get_by_test_id("workflow-add-task").click();
    }

    fn part(&self, id: &str) -> Locator {
        self.form.get_by_test_id(id)
    }

    /// A field in which one types to choose. The box around it has the same id.
    fn field(&self, id: &str) -> Locator {
        self.form.locator(&format!(r#"input[data-testid="{id}"]"#))
    }

    fn button(&self, name: &str) -> Locator {
        self.form.get_by_role(&Role::named("button", name))
    }

    fn profile(&self) -> Locator {
        self.part("task-profile-select")
    }

    #[track_caller]
    fn choose(&self, field: &str, option: &str) {
        self.field(field).click();
        // The list lies outside of the form.
        self.page
            .get_by_test_id(&format!("{field}-option-{option}"))
            .click();
    }

    #[track_caller]
    fn write_title(&self, title: &str) {
        self.form.get_by_placeholder("Task title").fill(title);
    }

    #[track_caller]
    fn finish_with(&self, button: &str) {
        self.button(button).click();
        expect(&self.form).to_have_count(0);
    }

    /// Waits until the core has the planned task with this title as `wanted` says.
    #[track_caller]
    fn expect_saved(&self, title: &str, wanted: &Value) {
        let saved = || {
            self.page.evaluate_with(
                "async ([project, workflow, title]) => {
                  const { tasks } = await window.electronAPI.workflows.get(project, workflow);
                  return tasks.find((task) => task.title === title)?.planned ?? null;
                }",
                [PROJECT, WORKFLOW, title],
            )
        };
        poll(saved).until(|seen| matches(seen, wanted));
    }

    /// Says what the workflow agent does now.
    #[track_caller]
    fn set_agent(&self, session: &str, activity: &str) {
        self.page.evaluate_with(
            "([session, activity, project, workflow]) => {
              window.__mockFireActivity(session, activity, null, project, workflow);
            }",
            [session, activity, PROJECT, WORKFLOW],
        );
    }
}

fn opens_as_planned() {
    let plan = Plan::open();
    plan.edit("task-2");
    expect(&plan.form).to_contain_text("Edit Task");
    expect(&plan.part("new-task-dialog-edit-icon")).to_have_count(1);
    expect(&plan.field("workflow-task-project")).to_have_value("kangentic");
    expect(&plan.part("workflow-task-project-divider")).to_have_count(1);
    // The row of the form on the board, without the name of the branch.
    expect(&plan.part("task-branch-row")).to_be_visible();
    expect(&plan.part("custom-branch-name-input")).to_have_count(0);
    expect(&plan.part("task-branch-row")).to_contain_text("develop");
    expect(&plan.part("worktree-option-project")).to_have_attribute("aria-checked", "true");
    expect(&plan.part("task-advanced-toggle")).to_have_attribute("aria-checked", "true");
    expect(&plan.field("task-agent-override")).to_have_value("Claude Code");
    expect(&plan.field("task-effort-override")).to_have_value("high");
    expect(&plan.field("task-permission-override")).to_have_value("Plan (Read-Only)");
}

fn saves_override() {
    let plan = Plan::open();
    plan.edit("task-1");
    expect(&plan.part("task-run-mode-profile")).to_have_attribute("aria-checked", "true");
    plan.part("task-advanced-toggle").click();
    plan.choose("task-effort-override", "medium");
    plan.finish_with("Save");
    plan.expect_saved(
        "Token table",
        &json!({
            "run_mode": "agent_override", "effort_override": "medium", "profile_id": null,
            "base_branch": null, "use_worktree": null,
        }),
    );

    plan.edit("task-1");
    expect(&plan.part("task-advanced-toggle")).to_have_attribute("aria-checked", "true");
    expect(&plan.field("task-effort-override")).to_have_value("medium");
}

fn save_waits() {
    let plan = Plan::open();
    let session = agent_session(&plan.page);
    plan.edit("task-1");
    let save = plan.button("Save");
    expect(&save).to_be_enabled();

    plan.set_agent(&session, "thinking");
    expect(&save).to_be_disabled();
    expect(&save).to_have_accessible_description("Available when the workflow agent finishes");

    plan.set_agent(&session, "idle");
    expect(&save).to_be_enabled();
    expect(&save).to_have_accessible_description("");
}

fn adds_task() {
    let plan = Plan::open();
    plan.add();
    expect(&plan.form).to_contain_text("New Task");
    expect(&plan.part("new-task-dialog-add-icon")).to_have_count(1);
    expect(&plan.field("workflow-task-project")).to_have_value("kangentic");
    expect(&plan.part("task-branch-row")).to_be_visible();
    expect(&plan.part("task-run-mode")).to_be_visible();
    // A task gets its branch when the workflow starts.
    expect(&plan.part("custom-branch-name-input")).to_have_count(0);
    expect(&plan.profile()).to_be_enabled();
    expect(&plan.profile().locator("option")).to_have_texts(&["Default", "Heavy"]);

    plan.part("worktree-option-project").click();
    plan.write_title("Token contrast check");
    plan.finish_with("Create");
    plan.expect_saved(
        "Token contrast check",
        &json!({
            "project_id": null, "use_worktree": 0, "run_mode": "column_settings",
            "base_branch": null,
        }),
    );
    let selected = r#"[data-testid="workflow-canvas-card"][data-selected="true"]"#;
    expect(&plan.page.locator(selected)).to_contain_text("Token contrast check");
}

fn reads_other_board() {
    let plan = Plan::open();
    plan.add();
    let branch = plan.part("branch-picker-chip");
    let worktree = plan.part("worktree-option-project");
    let profile = plan.profile();
    let edit_profile = plan.part("task-profile-edit");
    // First what the open board has.
    expect(&branch).to_contain_text("main");
    expect(&worktree).to_be_visible();
    expect(&edit_profile).to_be_enabled();

    plan.choose("workflow-task-project", OTHER_PROJECT);
    expect(&plan.field("workflow-task-project")).to_have_value("kangentic-mobile");
    expect(&branch).to_contain_text("trunk");
    branch.click();
    let choices = plan
        .page
        .get_by_test_id("branch-picker-dropdown")
        .locator("button");
    expect(&choices).to_have_texts(&["trunk", "release/phone"]);
    choices.having_text("release/phone").click();
    expect(&branch).to_contain_text("release/phone");
    // With its Worktrees switch off there is nothing to choose here.
    expect(&worktree).to_have_count(0);
    // Its profiles can be chosen. Only those of the open board can be edited.
    expect(&profile).to_be_enabled();
    expect(&profile.locator("option")).to_have_texts(&["Default", "Phone"]);
    expect(&edit_profile).to_be_disabled();
    expect(&edit_profile).to_have_accessible_name("Open that board to edit its profiles");
    // A task there gets the usual agent of that project.
    plan.part("task-advanced-toggle").click();
    expect(&plan.field("task-agent-override"))
        .to_have_attribute("placeholder", pattern("codex", "i"));
    plan.part("task-run-mode-profile").click();
    profile.select_option("profile-phone");

    plan.write_title("Token contrast on the phone");
    plan.finish_with("Create");
    plan.expect_saved(
        "Token contrast on the phone",
        &json!({
            "project_id": OTHER_PROJECT, "base_branch": "release/phone", "use_worktree": null,
            "run_mode": "column_settings", "profile_id": "profile-phone",
        }),
    );
}

fn opens_on_other_board() {
    let plan = Plan::open();
    plan.edit("task-3");
    expect(&plan.form).to_contain_text("Edit Task");
    expect(&plan.field("workflow-task-project")).to_have_value("kangentic-mobile");
    expect(&plan.part("branch-picker-chip")).to_contain_text("release/phone");
    let profile = plan.profile();
    expect(&profile).to_be_enabled();
    expect(&profile).to_have_value("profile-phone");
    expect(&profile.locator("option:checked")).to_have_text("Phone");

    // With another title it keeps its board and its profile.
    plan.write_title("Token picker for phones");
    plan.finish_with("Save");
    plan.expect_saved(
        "Token picker for phones",
        &json!({
            "project_id": OTHER_PROJECT, "base_branch": "release/phone",
            "run_mode": "column_settings", "profile_id": "profile-phone",
        }),
    );
}

fn removed_profile() {
    let plan = Plan::open();
    plan.edit("task-4");
    let profile = plan.profile();
    expect(&profile).to_be_enabled();
    expect(&profile).to_have_value("profile-gone");
    expect(&profile.locator("option:checked")).to_have_text("Removed profile");
    expect(&profile.locator("option")).to_have_texts(&["Default", "Heavy", "Removed profile"]);

    profile.select_option("");
    plan.finish_with("Save");
    plan.expect_saved(
        "Token audit",
        &json!({ "profile_id": null, "run_mode": "column_settings" }),
    );
}
