//! The links against what `fixtures/record-linking.ts` recorded, on a real board.

use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_shared_domain::git::{PR_REFRESH_INTERVAL_MS, pr_readiness_note};
use kangentic_shared_types::{AppConfig, OrUnknown, PRMergeReadiness, PRState};
use serde_json::{Value, json};

use super::{pr_repoll_in_flight_from_git_config, pr_resolve_options_from_git_config};
use crate::refresh::{next_pr_due_at, pick_next_due_pr};
use crate::test_support::board::{play_board, replay_board, replay_second_board};

#[tokio::test]
async fn finds_a_pull_request_the_surest_way_first() {
    replay_board("link-ladder").await;
}

#[tokio::test]
async fn takes_a_link_away_only_when_there_is_no_pull_request() {
    replay_board("link-lost").await;
}

#[tokio::test]
async fn keeps_a_link_when_nobody_can_be_asked() {
    replay_board("link-degraded").await;
}

#[tokio::test]
async fn remembers_where_the_commits_live() {
    replay_board("link-head").await;
}

#[tokio::test]
async fn looks_again_while_there_is_no_verdict_or_checks_run() {
    replay_board("link-repolls").await;
}

#[tokio::test]
async fn looks_once_a_minute_and_finds_the_task_in_three_ways() {
    replay_board("link-throttle").await;
}

#[tokio::test]
async fn looks_after_a_move() {
    replay_board("link-after-move").await;
}

#[tokio::test]
async fn remembers_the_branch_an_agent_pushed() {
    replay_board("link-pushed-branch").await;
}

#[tokio::test]
async fn forgets_the_link_of_a_task_that_starts_over() {
    replay_board("link-reset").await;
}

#[tokio::test]
async fn links_a_backlog_item_that_is_a_pull_request() {
    replay_board("link-promoted").await;
}

#[tokio::test]
async fn keeps_the_open_project_fresh_one_lookup_at_a_time() {
    replay_board("refresh-scheduler").await;
}

#[tokio::test]
async fn looks_for_no_pull_request_of_a_task_in_to_do_on_another_board() {
    replay_second_board("refresh-scheduler").await;
}

#[tokio::test]
async fn goes_on_with_the_queue_after_a_defect() {
    let board = json!({
        "tasks": [{ "id": "t", "pr_number": 7, "pr_url": "https://git.test/team/app/pull/7", "pr_state": "open" }],
        "git": { "prAutoRefresh": true },
        "answers": [["number 7", { "number": 7 }, { "fails": "panics", "text": "a defect" }]],
    });
    let interval = PR_REFRESH_INTERVAL_MS;
    let told = play_board(
        board,
        json!([
            ["start", "p"],
            ["wait", interval * 2],
            ["wait", interval * 2]
        ]),
    )
    .await;
    assert!(
        told[1].to_string().contains("report tick Error"),
        "{}",
        told[1]
    );
    for step in &told[1..] {
        assert!(
            step.to_string().contains("tick failed: The round panicked"),
            "{step}"
        );
    }
}

#[tokio::test]
async fn sweeps_on_after_a_defect() {
    let task = |id: &str, number: u32| {
        let url = format!("https://git.test/team/app/pull/{number}");
        json!({ "id": id, "pr_number": number, "pr_url": url, "pr_state": "open" })
    };
    let board = json!({
        "tasks": [task("one", 1), task("two", 2)],
        "git": { "prAutoRefresh": true },
        "answers": [["number 1", { "fails": "panics", "text": "a defect" }], ["number 2", { "number": 2, "state": "merged" }]],
    });
    let told = play_board(
        board,
        json!([["start", "p"], ["wait", PR_REFRESH_INTERVAL_MS * 2]]),
    )
    .await;
    assert_eq!(
        told[0]["changes"],
        json!({ "two": { "pr_state": "merged" } }),
        "{}",
        told[0]
    );
    // The queue starts after it.
    assert!(
        told[1]["asked"].to_string().contains("number 1"),
        "{}",
        told[1]
    );
}

/// The task is read again once its lock is free. A push that was heard before the task was deleted then writes
/// nothing and fails nothing.
#[tokio::test]
async fn a_pushed_branch_of_a_task_that_is_deleted_meanwhile_is_let_go() {
    let board = json!({ "tasks": [{ "id": "t", "session_id": "s" }] });
    let told = play_board(
        board,
        json!([
            ["hold", "t"],
            ["pushed", "s", "feature"],
            ["sql", "DELETE FROM tasks"],
            ["release"]
        ]),
    )
    .await;
    assert_eq!(told[1]["goesOn"], true, "{}", told[1]);
    let ended = told[3]["asked"].to_string();
    assert!(ended.contains("ended 1"), "{ended}");
    assert!(!ended.contains("rror"), "{ended}");
}

#[test]
fn picks_the_one_checked_longest_ago() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "next-due-pr") {
        let tasks: Vec<String> = case.argument(0);
        let checked: IndexMap<String, i64> = case.argument(1);
        let checked_at = |task_id: &str| checked.get(task_id).copied();
        let (now, interval) = (case.argument(2), case.argument(3));
        case.assert_returns(&json!([
            pick_next_due_pr(&tasks, checked_at, now, interval),
            next_pr_due_at(&tasks, checked_at, now, interval),
        ]));
    }
}

#[test]
fn reads_the_settings_of_a_project() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "link-git-config") {
        let given = case.argument::<Option<Value>>(0);
        let git = given.map(|given| {
            let mut git = AppConfig::default().git;
            git.pr_auto_refresh = given["prAutoRefresh"] == true;
            git.pr_bypass_counts_as_ready = given["prBypassCountsAsReady"] == true;
            git
        });
        let options = pr_resolve_options_from_git_config(git.as_ref());
        assert_eq!(options.lookup_caller, None);
        case.assert_returns(&json!([
            { "bypassCountsAsReady": options.bypass_counts_as_ready },
            pr_repoll_in_flight_from_git_config(git.as_ref()),
        ]));
    }
}

#[test]
fn a_note_says_whether_a_pull_request_can_merge() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pr-readiness-note") {
        let state: Option<OrUnknown<PRState>> = case.argument(0);
        let readiness: Option<OrUnknown<PRMergeReadiness>> = case.argument(1);
        case.assert_returns(&pr_readiness_note(state.as_ref(), readiness.as_ref()));
    }
}
