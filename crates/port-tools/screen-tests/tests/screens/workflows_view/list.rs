//! The list of workflows: the state of each one, what its agents do, and the way into it.
use serde_json::json;

use super::{
    DRAFT, NO_FILL, RUNNING, View, add_session, both_seed, one_works_one_asks, running_seed,
    style_of,
};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::workflows_page::workflow_row;

impl View {
    #[track_caller]
    fn show_list(&self) {
        self.by_id("workflows-back").click();
    }

    fn state_chip(&self, title: &str) -> Locator {
        workflow_row(&self.page, title).get_by_test_id("workflow-state-chip")
    }

    #[track_caller]
    fn expect_state(&self, title: &str, state: &str) {
        expect(&self.state_chip(title)).to_have_attribute("data-state", state);
    }

    /// From the list into a workflow.
    #[track_caller]
    fn open_row(&self, title: &str) {
        workflow_row(&self.page, title)
            .get_by_test_id("workflows-row-name")
            .click();
    }
}

pub fn activity() {
    let view = View::open(&one_works_one_asks(), RUNNING);
    view.show_list();
    let activity = workflow_row(&view.page, RUNNING).get_by_test_id("workflows-row-activity");
    // Who waits for the user comes before who works.
    expect(&activity).to_have_attribute("data-activity-state", "needs-you");
    expect(&activity).to_contain_text("Asking you a question");
    expect(&activity.get_by_test_id("activity-wait-chip")).to_have_text("1h");
    expect(&activity).to_have_accessible_description(pattern("2 tasks running", ""));
    activity.hover();
    let rows = view.page.locator("[data-tooltip-row]");
    expect(&rows).to_have_count(2);
    expect(&rows.nth(0)).to_contain_text("#413 Asking you a question for 1h");
    expect(&rows.nth(1)).to_contain_text("#414 Thinking");
}

pub fn rows() {
    let view = View::open(&both_seed(), RUNNING);
    view.show_list();
    expect(&view.by_id("workflows-row")).to_have_count(2);
    expect(&view.by_id("app-rail-workflows").locator("svg")).to_have_count(1);
    view.expect_state(RUNNING, "running");
    view.expect_state(DRAFT, "draft");
    view.open_row(DRAFT);
    expect(&view.cards()).to_have_count(3);
    expect(&view.by_id("workflow-name")).to_contain_text(DRAFT);
    // Another workflow opens on its own first task.
    view.expect_selected("task-1", true);
    expect(&view.selected_card()).to_have_count(1);
}

pub fn paused() {
    let mut seed = both_seed();
    seed.workflows[0]["state"] = json!("paused");
    seed.workflows[0]["paused_at"] = json!(-24);
    let view = View::open(&seed, RUNNING);
    view.show_list();
    view.expect_state(RUNNING, "paused");
    view.expect_state(DRAFT, "draft");
    // Neither runs: a grey tint inside a ring.
    for title in [RUNNING, DRAFT] {
        let chip = view.state_chip(title);
        let ring = style_of(&chip, "boxShadow");
        assert!(ring.contains("inset"), "{ring}");
        assert_ne!(style_of(&chip, "backgroundColor"), NO_FILL);
        assert_eq!(style_of(&chip, "color"), view.color("fg-muted"));
    }

    view.open_row(RUNNING);
    view.by_id("workflow-resume").click();
    expect(&view.by_id("workflow-pause")).to_be_visible();
    view.show_list();
    view.expect_state(RUNNING, "running");
    view.open_row(RUNNING);
    view.by_id("workflow-pause").click();
    expect(&view.by_id("workflow-resume")).to_be_visible();
    view.show_list();
    view.expect_state(RUNNING, "paused");
}

/// Two tasks of the workflow are at work. The user has paused one of them, and the other was paused because nobody used it.
pub fn every_task_paused() {
    let mut seed = running_seed();
    for (task, by) in [("t413", "user"), ("t414", "auto")] {
        let session = json!({
            "id": format!("paused-{task}"), "pid": null, "status": "suspended", "suspendedBy": by,
        });
        add_session(&mut seed, task, session);
    }
    let view = View::open(&seed, RUNNING);
    let resume = view.by_id("workflow-resume");
    let mark = view.by_id("app-rail-workflows-mark");
    let pill = view.by_id("workflow-progress-pill");
    let names_under = |section: &str| view.by_id(section).get_by_test_id("workflows-row-name");
    expect(&resume).to_be_visible();
    expect(&view.by_id("workflow-pause")).to_have_count(0);
    expect(&resume).to_have_accessible_description("2 tasks are paused. Resume starts them again.");
    expect(&pill).to_have_accessible_name("2 of 9 tasks done, 0 working");
    expect(&pill.locator(r#"[data-bar="working"]"#)).to_have_count(0);
    expect(&mark).to_have_attribute("data-tone", "quiet");

    view.show_list();
    expect(&names_under("workflows-paused")).to_have_texts(&[RUNNING]);
    expect(&view.by_id("workflows-running")).to_have_count(0);
    view.expect_state(RUNNING, "paused");
    let activity = workflow_row(&view.page, RUNNING).get_by_test_id("workflows-row-activity");
    expect(&activity).to_have_attribute("data-activity-state", "none");
    expect(&activity).to_have_text("-");
    expect(&activity.locator("svg")).to_have_count(0);

    // Resume wakes both agents.
    view.open_row(RUNNING);
    resume.click();
    expect(&view.by_id("workflow-pause")).to_be_visible();
    expect(&mark).to_have_attribute("data-tone", "working");
    view.show_list();
    expect(&names_under("workflows-running")).to_have_texts(&[RUNNING]);
    expect(&view.by_id("workflows-paused")).to_have_count(0);
}
