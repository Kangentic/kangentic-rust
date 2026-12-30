//! The strip, the row of tabs and the Summary tab.
use serde_json::json;

use super::report::{commit, full_report, with};
use super::{Completed, METRICS, PROJECT, STATUS, TASK, past_the_end, reported};
use crate::app::settle_frames;
use crate::expect::expect;
use crate::locator::{Find, Role, pattern};
use crate::steps::set_timeout;

const LAST_MESSAGE: &str = "sessions.getTaskLastMessage";
const MERGED: &str = "PR #552 is **merged** into main.";
/// The same as the page draws it.
const MERGED_DRAWN: &str = "PR #552 is merged into main.";

pub fn reads_the_strip() {
    let app = Completed {
        linked: true,
        ..Completed::default()
    }
    .open();
    expect(&app.metric("started")).to_contain_text("Started");
    expect(&app.metric("ended")).to_contain_text("Ended");
    expect(&app.metric("elapsed")).to_contain_text("1m");
    expect(&app.metric("agent-runtime")).to_contain_text("17s");
    expect(&app.metric("changes")).to_contain_text("+469");
    expect(&app.metric("changes")).to_contain_text("-181");
    expect(&app.metric("changes")).to_contain_text("18 files");
    expect(&app.metric("pull-request")).to_contain_text("#550");
    expect(&app.metric("pull-request")).to_contain_text("merged");

    // A click opens the issue, which stands right after the pull request.
    expect(&app.strip().get_by_test_id("completed-issues"))
        .to_have_accessible_name("Open issue #1089");
    let order = app
        .strip()
        .locator(METRICS)
        .evaluate_all("(all) => all.map((one) => one.dataset.testid)");
    let order: Vec<String> = serde_json::from_value(order).expect("a list of ids");
    let place_of = |id: &str| {
        let place = order.iter().position(|one| one == id);
        place.expect("the figure is in the strip")
    };
    assert_eq!(
        place_of("completed-metric-issues"),
        place_of("completed-metric-pull-request") + 1
    );
    expect(&app.metric("cost")).to_contain_text("$0.08");
    app.expect_status("Completed");
    app.expect_tab("Summary");
}

pub fn fits_a_narrow_window() {
    set_timeout(45_000);
    // With a pull request and an issue the strip is as wide as it gets.
    let app = Completed {
        linked: true,
        ..Completed::default()
    }
    .open();
    app.narrow();

    // Started and Ended go first, and stay in the tip of Elapsed. Then Issues goes, which the menu of the task has too.
    expect(&app.strip().locator(METRICS)).to_have_count(8);
    for name in [
        "elapsed",
        "agent-runtime",
        "changes",
        "pull-request",
        "cost",
    ] {
        expect(&app.metric(name)).to_be_visible();
    }
    expect(&app.metric("started")).to_be_hidden();
    expect(&app.metric("ended")).to_be_hidden();
    expect(&app.metric("issues")).to_be_hidden();
    expect(&app.metric("elapsed")).to_have_accessible_description(pattern(" to ", ""));
    expect(&app.locator(STATUS)).to_be_visible();

    app.expect_inside_the_strip(METRICS);
    app.expect_inside_the_strip(STATUS);

    // The names of the tabs never get shorter, so the last one would be cut off first.
    let row = app.get_by_test_id("completed-task-tabs");
    expect(&row.get_by_role(&Role::of("tab"))).to_have_count(5);
    let past = past_the_end(&row, r#"[role="tab"]"#);
    assert!(past.is_some_and(|past| past <= 1.0), "{past:?}");
}

pub fn non_zero_exit() {
    let app = Completed {
        summary: json!({ "exitCode": 1 }),
        ..Completed::default()
    }
    .open();
    app.expect_status("Exited (1)");
}

pub fn null_exit() {
    let app = Completed {
        summary: json!({ "exitCode": null }),
        ..Completed::default()
    }
    .open();
    app.expect_status("Completed");
}

pub fn keys_of_the_tabs() {
    let app = Completed::default().open();
    let names = ["Summary", "Changes", "Conversation", "Usage", "Description"];
    expect(&app.get_by_role(&Role::of("tab"))).to_have_texts(&names);
    app.tab("Summary").focus();
    app.page.press("ArrowRight");
    app.expect_tab("Changes");
    expect(&app.tab("Changes")).to_be_focused();
    expect(&app.get_by_test_id("completed-panel-changes")).to_be_visible();

    app.page.press("End");
    app.expect_tab("Description");
    expect(&app.get_by_test_id("completed-panel-description"))
        .to_contain_text("A task that has been completed");
    // After the last one comes the first, and the other way round.
    app.page.press("ArrowRight");
    app.expect_tab("Summary");
    app.page.press("ArrowLeft");
    app.expect_tab("Description");
    app.page.press("Home");
    app.expect_tab("Summary");
    expect(&app.tab("Usage")).to_have_attribute("tabindex", "-1");
}

pub fn summaries_off() {
    let app = Completed {
        last_message: Some(MERGED),
        ..Completed::default()
    }
    .open();
    expect(&app.get_by_test_id("completed-summary-state-off"))
        .to_contain_text("Task summaries are off");
    expect(&app.get_by_test_id("completed-summary-open-settings")).to_be_visible();
    expect(&app.get_by_test_id("completed-last-message")).to_contain_text(MERGED_DRAWN);
}

pub fn no_agent_chosen() {
    let app = Completed {
        knowledge_graph: Some(json!({ "enabled": true })),
        ..Completed::default()
    }
    .open();
    let line = app.get_by_test_id("completed-summary-state-pending");
    expect(&line).to_contain_text(pattern("Needs (an agent|a supported agent|a model)", ""));
    expect(&line).not().to_contain_text("Summary pending");
    expect(&app.get_by_test_id("completed-summary-open-settings")).to_be_visible();
}

pub fn written_summary() {
    let app = Completed {
        written_summary: Some("Fixed the blank strip under the board."),
        last_message: Some("Should not show"),
        ..Completed::default()
    }
    .launch();
    app.record(&[LAST_MESSAGE]);
    app.open_task();
    expect(&app.get_by_test_id("completed-task-summary-text"))
        .to_have_text("Fixed the blank strip under the board.");
    expect(&app.get_by_test_id("completed-last-message")).to_have_count(0);
    // To find the last message the core reads the whole conversation. After two frames whoever wanted it has asked.
    settle_frames(&app.page, 2);
    app.expect_never_asked(LAST_MESSAGE);
}

pub fn pending_summary() {
    let app = Completed {
        knowledge_graph: Some(json!({ "enabled": true })),
        last_message: Some(MERGED),
        ..Completed::default()
    }
    .launch();
    app.record(&[LAST_MESSAGE]);
    app.open_task();
    expect(&app.get_by_test_id("completed-last-message")).to_contain_text(MERGED_DRAWN);
    // How often it asks does not matter.
    let asked = app.asked(LAST_MESSAGE);
    assert!(!asked.is_empty());
    for values in asked {
        assert_eq!(values, json!([PROJECT, TASK]));
    }
}

pub fn no_last_message() {
    let app = Completed::default().launch();
    app.record(&[LAST_MESSAGE]);
    app.open_task();
    expect(&app.get_by_test_id("completed-summary-state-off"))
        .to_contain_text("Task summaries are off");
    // While the page waits for the answer, the block is there with a placeholder.
    expect(&app.get_by_test_id("completed-last-message")).to_have_count(0);
    assert!(!app.asked(LAST_MESSAGE).is_empty());
}

pub fn indexing_off() {
    let app = Completed {
        knowledge_graph: Some(json!({ "enabled": true, "indexingEnabled": false })),
        ..Completed::default()
    }
    .open();
    expect(&app.get_by_test_id("completed-summary-state-indexing-off"))
        .to_contain_text("Knowledge Graph indexing is off");
    expect(&app.get_by_test_id("completed-summary-open-settings")).to_be_visible();
}

pub fn nothing_missing() {
    // The agent is installed and has this model.
    let app = Completed {
        knowledge_graph: Some(json!({ "enabled": true, "agent": "claude", "model": "opus" })),
        ..Completed::default()
    }
    .open();
    let line = app.get_by_test_id("completed-summary-state-pending");
    expect(&line).to_contain_text("Summary pending");
    expect(&line).not().to_contain_text("Needs");
    expect(&app.get_by_test_id("completed-summary-open-settings")).to_have_count(0);
}

pub fn on_an_intel_mac() {
    // The local model does not run there, so nobody ever writes the summary. The settings can come from another computer and have all
    // it needs. The port reads the processor from the arguments of its window, which the original does not look at.
    let app = Completed {
        knowledge_graph: Some(json!({ "enabled": true, "agent": "claude", "model": "opus" })),
        before: "window.__mockPlatform = 'darwin';
          window.__mockArch = 'x64';
          window.__kangenticWindowArguments = ['--kangentic-computer=darwin-x64'];",
        ..Completed::default()
    }
    .open();
    let line = app.get_by_test_id("completed-summary-state-pending");
    expect(&line).to_contain_text("Unavailable");
    expect(&line).not().to_contain_text("Summary pending");
}

pub fn failed_report() {
    let app = Completed::default().launch();
    app.page.evaluate(
        "() => {
          window.electronAPI.sessions.getTaskReport = () => Promise.reject(new Error('mock report read failure'));
        }",
    );
    app.open_task();
    // The strip is also not there while the page waits, so first look for the message.
    expect(&app.get_by_test_id("completed-panel-summary"))
        .to_contain_text("Could not read this task's record");
    expect(&app.get_by_test_id("completed-report-loading")).to_have_count(0);
    expect(&app.strip()).to_have_count(0);
    // The description belongs to the task and needs no report.
    app.tab("Description").click();
    expect(&app.get_by_test_id("completed-panel-description"))
        .to_contain_text("A task that has been completed");
}

pub fn route() {
    let app = reported(full_report()).open();
    let route = app.get_by_test_id("completed-route");
    expect(&route.get_by_test_id("route-column-pill")).to_have_count(3);
    expect(&app.pill_of("Executing")).to_contain_text("1h");
    // The 20 seconds in Executing are no stay, so two are left there. The other columns have one each, which gets no row.
    expect(&route.get_by_test_id("route-visit")).to_have_count(2);

    let commits = app.get_by_test_id("completed-commits");
    expect(&commits).to_contain_text("f9a8d40");
    // It lists all there are.
    expect(&commits)
        .not()
        .to_contain_text(pattern(r"\d+ of \d+", ""));
    // Git knows none of the commits here, so these are the names that the index has. The card scrolls and has no button for more.
    expect(&app.get_by_test_id("completed-changed-file")).to_have_count(10);
    expect(&app.get_by_test_id("completed-files-toggle")).to_have_count(0);
}

pub fn some_commits_left_out() {
    let knowledge = json!({
        "commits": [commit()],
        "commitCount": 5,
        "changedFiles": ["src/file-0.ts"],
        "changedFileCount": 1,
    });
    let app = reported(with(full_report(), json!({ "knowledge": knowledge }))).open();
    expect(&app.get_by_test_id("completed-commits")).to_contain_text("1 of 5");
}

pub fn late_move_log() {
    // What came before is in the conversation.
    let earlier = json!({ "startedAt": "2026-09-26T22:49:00.000Z" });
    let app = reported(with(full_report(), earlier)).open();
    expect(&app.get_by_test_id("route-column-pill")).to_have_count(3);
    expect(&app.get_by_test_id("completed-route"))
        .not()
        .to_contain_text("Moves logged");
}
