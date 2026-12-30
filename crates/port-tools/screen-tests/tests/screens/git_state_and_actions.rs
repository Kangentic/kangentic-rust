//! What the app says about the checkout of a task or a Command Terminal, and what it offers to do next: the mark on the Changes button,
//! the line in the Changes panel, the dialogs to commit and to create a pull request, and the git part of the window's menu.
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::git_actions_dialogs::{
    GitTask, MID_TURN, WORKTREE, actions, fire_diff, launch_in_git, open_menu, open_task, put,
    release_draft, with_automation_agent,
};
use crate::app::{WINDOW_FLOOR, open_app};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::one_agent::{PROJECT, TASK};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::open_command_terminal;
use crate::values::{assert_matches, matches};

pub const FILE: File = File::free(&[
    (
        "the Changes button > marks one fact, the most important, and lists every one in its tip",
        one_mark_and_all_in_the_tip,
    ),
    (
        "the Changes button > marks uncommitted before unpushed",
        marks_uncommitted,
    ),
    (
        "the Changes button > marks unpushed on its own",
        marks_unpushed,
    ),
    (
        "the Changes button > marks nothing when clean and pushed",
        marks_nothing,
    ),
    (
        "the Changes button > keeps its badge with the panel open, and reads again only for its own folder",
        reads_for_its_folder,
    ),
    ("the next-step line > offers to commit", offers_to_commit),
    ("the next-step line > offers to publish", offers_to_publish),
    ("the next-step line > offers to push", offers_to_push),
    (
        "the next-step line > offers to create a pull request",
        offers_to_create,
    ),
    (
        "the next-step line > is absent with nothing to do, and with a linked pull request",
        no_next_step,
    ),
    (
        "the next-step line > is off mid-turn and with conflicts, saying why",
        next_step_is_off,
    ),
    (
        "the next-step line > pushes at once, showing a refusal of git's in a toast",
        refused_push,
    ),
    (
        "Commit > drafts as it opens with the field blocked, and commits what was edited",
        drafts_and_commits,
    ),
    (
        "Commit > keeps the message when the user has to act, and closes when an agent has it",
        failed_and_held,
    ),
    (
        "Commit > Escape closes the dialog and leaves the window open",
        escape_in_a_window,
    ),
    (
        "Commit > Escape over the board's Changes dialog closes one dialog a press",
        escape_over_a_dialog,
    ),
    (
        "Commit > has no sparkle without an Automation agent",
        no_sparkle,
    ),
    (
        "Create pull request starts on the base, takes another, and remembers Draft PR",
        creates_on_another_base,
    ),
    (
        "the window menu > groups the task, the window, its git and removal",
        menu_groups,
    ),
    (
        "the window menu > offers no Link PR, and refreshes a linked one",
        menu_of_a_linked_task,
    ),
    (
        "the window menu > fits a 964x600 window with every item showing",
        menu_fits,
    ),
    (
        "a worktree path that is empty text reads as none, and a worktree the task gets later takes the chip away",
        empty_worktree_path,
    ),
    (
        "a task with no worktree, on a branch that adds nothing, offers nothing to push and says it shows the project folder",
        no_worktree,
    ),
    (
        "a Command Terminal marks its checkout and pushes as its own terminal",
        command_terminal,
    ),
    (
        "a fork pull request > pushes to the fork and never offers Publish branch, off when its owner allows no edits",
        push_to_a_fork,
    ),
    (
        "a fork pull request > offers Pull for the pull request's newer commits once the agent stops",
        pull_from_a_fork,
    ),
    (
        "a pull request ready to merge draws the green check, and one still running draws nothing",
        ready_to_merge,
    ),
]);

/// An open pull request whose checks say this.
fn pull_request(readiness: &str) -> Value {
    json!({
        "pr_number": 12,
        "pr_url": "https://github.com/example/repo/pull/12",
        "pr_state": "open",
        "pr_merge_readiness": readiness,
    })
}

/// The button that opens the Changes panel of a task window.
fn toggle(window: &Locator) -> Locator {
    window.get_by_test_id("changes-toggle")
}

fn badge(window: &Locator) -> Locator {
    window.get_by_test_id("changes-toggle-badge")
}

/// The line in the Changes panel that says what comes next, and its button.
fn next_step(window: &Locator) -> Locator {
    window.get_by_test_id("changes-next-step")
}

fn next_button(window: &Locator) -> Locator {
    window.get_by_test_id("changes-next-step-button")
}

/// Opens the task and its Changes panel, and gives the window.
#[track_caller]
fn open_changes(page: &Page) -> Locator {
    let window = open_task(page);
    toggle(&window).click();
    window
}

/// All that the page has asked git to do. A field that is `undefined` is left out.
#[track_caller]
fn sent(page: &Page) -> Value {
    page.evaluate("() => JSON.parse(JSON.stringify(window.__mockGitActionCalls ?? []))")
}

fn one_mark_and_all_in_the_tip() {
    let failed = json!({
        "checks": [{
            "id": "a", "name": "unit", "group": null, "url": null, "status": "failed", "hasLog": false,
        }],
        "checksPageUrl": null,
    });
    let page = GitTask {
        work_state: json!({ "uncommittedFileCount": 4, "unpushedCommitCount": 2 }),
        task: pull_request("failing"),
        mock: json!({ "__mockPrChecks": { TASK: failed } }),
        ..GitTask::default()
    }
    .launch();
    let window = open_task(&page);
    expect(&badge(&window)).to_have_attribute("data-badge", "problems");
    expect(&badge(&window)).to_have_count(1);
    toggle(&window).hover();
    let tip = page.get_by_role(&Role::of("tooltip"));
    expect(&tip).to_have_attribute("data-shape", "stack");
    expect(&tip.locator(r#"[data-tooltip-part="head"]"#)).to_contain_text("Show changes");
    expect(&tip.locator("kbd").first()).to_be_visible();
    expect(&tip.locator("[data-tooltip-row]")).to_have_texts(&[
        "1 problem on the PR",
        "4 uncommitted files",
        "2 commits not pushed",
    ]);
    expect(&toggle(&window)).to_have_accessible_description(pattern("4 uncommitted files", ""));
}

fn marks_uncommitted() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1, "unpushedCommitCount": 3 }));
    expect(&badge(&open_task(&page))).to_have_attribute("data-badge", "uncommitted");
}

fn marks_unpushed() {
    let page = launch_in_git(json!({ "unpushedCommitCount": 3 }));
    expect(&badge(&open_task(&page))).to_have_attribute("data-badge", "unpushed");
}

fn marks_nothing() {
    let page = launch_in_git(json!({ "aheadOfBaseCount": 3 }));
    expect(&badge(&open_task(&page))).to_have_count(0);
}

fn reads_for_its_folder() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    let window = open_changes(&page);
    expect(&next_step(&window)).to_be_visible();
    expect(&badge(&window)).to_be_visible();
    let reads = || -> u64 { page.read("() => (window.__mockGitWorkStateCalls ?? []).length", ()) };
    // The page waits at most 3 seconds between two reads. So those of the opening are over once none came for longer than that.
    let mut before = reads();
    let mut since = Instant::now();
    poll(|| {
        let now = reads();
        if now != before {
            before = now;
            since = Instant::now();
        }
        since.elapsed()
    })
    .timeout(30_000)
    .until(|quiet| *quiet > Duration::from_millis(3_500));

    fire_diff(&page, "/mock/sample-app/.kangentic/worktrees/99");
    // A read for it would start with a timer of 0 ms, so it would be there after two more of them.
    page.evaluate(
        "() => new Promise((resolve) => { setTimeout(() => setTimeout(resolve, 0), 0); })",
    );
    assert_eq!(reads(), before);
    fire_diff(&page, WORKTREE);
    poll(reads).to_be(before + 1);
}

/// With this checkout the panel says `text`, and its button `button`.
#[track_caller]
fn offers(work_state: Value, text: &str, button: &str) {
    let page = launch_in_git(work_state);
    let line = next_step(&open_changes(&page));
    expect(&line).to_contain_text(text);
    expect(&next_button(&line)).to_have_text(button);
}

fn offers_to_commit() {
    offers(
        json!({ "uncommittedFileCount": 1 }),
        "1 changed file",
        "Commit",
    );
}

fn offers_to_publish() {
    offers(
        json!({ "unpushedCommitCount": 2, "pushTarget": null }),
        "Branch not published",
        "Publish branch",
    );
}

fn offers_to_push() {
    offers(
        json!({ "unpushedCommitCount": 2 }),
        "2 local commits",
        "Push",
    );
}

fn offers_to_create() {
    offers(
        json!({ "aheadOfBaseCount": 2, "canCreatePullRequest": true }),
        "No pull request",
        "Create pull request",
    );
}

fn no_next_step() {
    let page = GitTask {
        work_state: json!({ "aheadOfBaseCount": 2, "canCreatePullRequest": true }),
        task: pull_request("failing"),
        ..GitTask::default()
    }
    .launch();
    let window = open_changes(&page);
    expect(&window.get_by_test_id("changes-branch-name").first()).to_be_visible();
    expect(&next_step(&window)).to_have_count(0);
}

fn next_step_is_off() {
    off_mid_turn();
    off_with_conflicts();
}

#[track_caller]
fn off_mid_turn() {
    let page = GitTask {
        work_state: json!({ "unpushedCommitCount": 1 }),
        activity: Some("thinking"),
        ..GitTask::default()
    }
    .launch();
    let button = next_button(&open_changes(&page));
    expect(&button).to_be_disabled();
    expect(&button).to_have_accessible_description(MID_TURN);
}

#[track_caller]
fn off_with_conflicts() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1, "conflictedFileCount": 1 }));
    expect(&next_button(&open_changes(&page)))
        .to_have_accessible_description("Resolve the conflicts first");
}

fn refused_push() {
    let page = launch_in_git(json!({ "unpushedCommitCount": 1 }));
    put(
        &page,
        &json!({ "__mockGitActionResult": {
            "outcome": "failed",
            "step": "push",
            "message": "Could not resolve host: example.com",
        } }),
    );
    next_button(&open_changes(&page)).click();
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_contain_text("Couldn't push");
    expect(&toast).to_contain_text("Could not resolve host: example.com");
}

fn drafts_and_commits() {
    let page = GitTask {
        work_state: json!({ "uncommittedFileCount": 2 }),
        config: with_automation_agent(),
        ..GitTask::default()
    }
    .launch();
    put(
        &page,
        &json!({
            "__mockGitDraftDeferred": true,
            "__mockGitDraft": { "text": "feat: drafted", "drafted": true },
        }),
    );
    let window = open_changes(&page);
    next_button(&window).click();
    let dialog = page.get_by_test_id("git-commit-dialog");
    expect(&dialog).to_contain_text("2 files on task-branch");
    let message = page.get_by_test_id("git-commit-message");
    let confirm = page.get_by_test_id("git-commit-confirm");
    let drafting = page.get_by_test_id("git-commit-message-drafting");
    expect(&drafting).to_have_text("Drafting a message...");
    let sparkle = drafting.locator(".kng-twinkle");
    expect(&sparkle).to_have_css("animation-name", "twinkle");
    // With Animations off the sparkle stands still, and the words still say what happens.
    page.evaluate("() => { document.documentElement.classList.add('no-motion'); }");
    expect(&sparkle).to_have_css("animation-duration", "0s");
    expect(&sparkle).to_have_css("transform", "none");
    expect(&sparkle).to_have_css("opacity", "1");
    page.evaluate("() => { document.documentElement.classList.remove('no-motion'); }");
    // Nobody can type in the field, and it still has the focus. A disabled one could not have it.
    expect(&message).not().to_be_editable();
    expect(&message).to_be_focused();
    expect(&confirm).to_be_disabled();
    release_draft(&page);
    expect(&message).to_have_value("feat: drafted");
    message.fill("feat: edited");
    let push_after = page.get_by_test_id("git-commit-push-after");
    push_after.click();
    confirm.click();
    expect(&dialog).to_be_hidden();
    assert_eq!(
        sent(&page),
        json!([{
            "action": "commit",
            "target": { "kind": "task", "taskId": TASK },
            "input": { "message": "feat: edited", "pushAfter": true },
            "projectId": PROJECT,
        }])
    );

    // The next commit starts with the same choice.
    next_button(&window).click();
    expect(&push_after).to_have_attribute("aria-checked", "true");
}

fn failed_and_held() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    put(
        &page,
        &json!({
            "__mockGitDraft": { "text": "Mark git state", "drafted": false },
            "__mockGitActionResult": {
                "outcome": "failed",
                "step": "commit",
                "message": "Please tell me who you are",
            },
        }),
    );
    next_button(&open_changes(&page)).click();
    let message = page.get_by_test_id("git-commit-message");
    let confirm = page.get_by_test_id("git-commit-confirm");
    let toast = page.get_by_test_id("toast");
    expect(&message).to_have_value("Mark git state");
    confirm.click();
    expect(&toast).to_contain_text("Couldn't commit");
    expect(&message).to_have_value("Mark git state");
    put(
        &page,
        &json!({ "__mockGitActionResult": { "outcome": "held" } }),
    );
    confirm.click();
    expect(&page.get_by_test_id("git-commit-dialog")).to_be_hidden();
    expect(&toast.having_text("Held for the next agent")).to_be_visible();
}

fn escape_in_a_window() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    let window = open_task(&page);
    open_menu(&window)
        .get_by_test_id("kebab-git-commit")
        .click();
    let dialog = page.get_by_test_id("git-commit-dialog");
    expect(&dialog).to_be_visible();
    expect(&page.get_by_test_id("git-commit-message")).to_be_enabled();
    page.press("Escape");
    expect(&dialog).to_be_hidden();
    expect(&window).to_be_visible();
}

fn escape_over_a_dialog() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    page.locator(&format!("[data-task-id=\"{TASK}\"]"))
        .first()
        .right_click();
    page.get_by_test_id("context-show-changes").click();
    let changes = page.get_by_test_id("task-changes-dialog");
    next_button(&changes).click();
    let commit = page.get_by_test_id("git-commit-dialog");
    expect(&page.get_by_test_id("git-commit-message")).to_be_enabled();
    // This draws the lower dialog again, and it then listens for keys after the upper one.
    fire_diff(&page, WORKTREE);
    page.press("Escape");
    expect(&commit).to_be_hidden();
    expect(&changes).to_be_visible();
    page.press("Escape");
    expect(&changes).to_be_hidden();
}

fn no_sparkle() {
    let page = launch_in_git(json!({ "uncommittedFileCount": 1 }));
    open_menu(&open_task(&page))
        .get_by_test_id("kebab-git-commit")
        .click();
    expect(&page.get_by_test_id("git-commit-message")).to_be_visible();
    expect(&page.get_by_test_id("git-commit-message-draft")).to_have_count(0);
}

fn creates_on_another_base() {
    let page = launch_in_git(json!({
        "aheadOfBaseCount": 1,
        "canCreatePullRequest": true,
        "pushTarget": "feature/pushed",
    }));
    next_button(&open_changes(&page)).click();
    let create = page.get_by_test_id("git-create-pr-dialog");
    expect(&create).to_contain_text("feature/pushed into");
    let picker = create.get_by_test_id("branch-picker-chip");
    expect(&picker).to_have_text("main");
    expect(&page.get_by_test_id("git-create-pr-title")).to_have_value("Mark git state");
    // A branch that only this computer has is no base for a pull request.
    put(&page, &json!({ "__mockGitLocalBranches": ["only-here"] }));
    picker.click();
    let branches = page.get_by_test_id("branch-picker-dropdown");
    expect(&branches).to_contain_text("develop");
    expect(&branches).not().to_contain_text("only-here");
    branches.get_by_text_exactly("develop").click();
    expect(&picker).to_have_text("develop");
    page.get_by_test_id("git-create-pr-draft").click();
    page.get_by_test_id("git-create-pr-confirm").click();
    expect(&create).to_be_hidden();
    assert_matches(
        &sent(&page)[0],
        &json!({
            "action": "createPullRequest",
            "input": {
                "title": "Mark git state",
                "body": "",
                "baseBranch": "develop",
                "draft": true,
            },
        }),
    );
}

const LINE: &str = "---";

/// The words of each item in a menu, with `LINE` for what parts two groups.
#[track_caller]
fn rows(menu: &Locator) -> Vec<String> {
    let rows = menu.evaluate(
        "(menu) => [...menu.children].map((child) => (
          child.tagName === 'BUTTON' || child.querySelector('button') ? child.textContent.trim() : '---'
        ))",
    );
    serde_json::from_value(rows).expect("a list of texts")
}

/// Whether each of these is one of the rows.
fn has_all(rows: &[String], wanted: &[&str]) -> bool {
    wanted
        .iter()
        .all(|wanted| rows.iter().any(|row| row == wanted))
}

fn menu_groups() {
    let page = launch_in_git(json!({
        "uncommittedFileCount": 1,
        "unpushedCommitCount": 1,
        "aheadOfBaseCount": 1,
        "canCreatePullRequest": true,
    }));
    let rows = rows(&open_menu(&open_task(&page)));
    let groups: Vec<&[String]> = rows.split(|row| row == LINE).collect();
    assert_eq!(groups[0][..2], ["Edit", "Pause session"]);
    assert!(
        has_all(
            groups[1],
            &[
                "View conversation",
                "Open worktree",
                "Show changes",
                "Show browser"
            ]
        ),
        "{groups:?}"
    );
    assert_eq!(
        groups[2],
        [
            "Pull from main",
            "Commit...",
            "Push",
            "Create pull request..."
        ]
    );
    assert_eq!(groups[3], ["Send to Backlog", "Archive", "Delete"]);
}

fn menu_of_a_linked_task() {
    let page = GitTask {
        task: pull_request("failing"),
        ..GitTask::default()
    }
    .launch();
    let rows = rows(&open_menu(&open_task(&page)));
    assert!(
        has_all(&rows, &["Open pull request", "Refresh pull request"]),
        "{rows:?}"
    );
    let is_there = |words: &str| rows.iter().any(|row| row.contains(words));
    assert!(
        !["Link PR", "Commit...", "Create pull request"]
            .into_iter()
            .any(is_there),
        "{rows:?}"
    );
}

fn menu_fits() {
    let page = GitTask {
        work_state: json!({ "uncommittedFileCount": 1, "unpushedCommitCount": 1 }),
        task: pull_request("failing"),
        size: Some(WINDOW_FLOOR),
        ..GitTask::default()
    }
    .launch();
    let menu = open_menu(&open_task(&page));
    let area = present(menu.try_bounding_box(), "place of the menu");
    assert!(area.bottom() <= f64::from(WINDOW_FLOOR.1));
    assert!(area.y >= 0.0);
}

/// A change of one file, whose new text is one line.
fn change_of(file: &str) -> Value {
    json!({
        "files": [{
            "path": file,
            "status": "M",
            "insertions": 1,
            "deletions": 0,
            "original": "",
            "modified": "a",
            "language": "typescript",
        }],
        "totalInsertions": 1,
        "totalDeletions": 0,
    })
}

fn empty_worktree_path() {
    let page = GitTask {
        task: json!({ "worktree_path": "", "use_worktree": 0, "branch_name": null }),
        mock: json!({
            "__mockBranchSummary": {
                "currentBranch": "fix/login-redirect",
                "ahead": 0,
                "behind": 0,
                "addsNothing": true,
                "lastCommit": null,
            },
        }),
        ..GitTask::default()
    }
    .launch();
    put(
        &page,
        &json!({ "__mockGitDiff": change_of("src/of-the-project.ts") }),
    );
    let window = open_changes(&page);
    let chip = window.get_by_test_id("changes-project-folder");
    expect(&chip).to_have_text("Project folder");
    let files = window.get_by_test_id("changes-file-tree");
    expect(&files).to_contain_text("of-the-project.ts");

    page.evaluate_with(
        "async ([diff, taskId]) => {
          window.__mockGitDiff = diff;
          await window.electronAPI.tasks.switchBranch({ taskId, newBaseBranch: 'main', enableWorktree: true });
          await window.__zustandStores.board.getState().loadBoard();
        }",
        json!([change_of("src/of-the-worktree.ts"), TASK]),
    );
    expect(&chip).to_have_count(0);
    expect(&files).to_contain_text("of-the-worktree.ts");
    expect(&files).not().to_contain_text("of-the-project.ts");
}

/// The project folder is on a branch whose pull request was merged as one commit, and the base was merged back into it. Its three
/// commits are on no host, and there is nothing in them to push.
fn on_a_merged_branch(behind: u32) -> GitTask {
    GitTask {
        task: json!({ "worktree_path": null, "use_worktree": 0, "branch_name": null }),
        work_state: json!({
            "branch": "fix/login-redirect",
            "unpushedCommitCount": 3,
            "aheadOfBaseCount": 3,
            "pushTarget": null,
            "canCreatePullRequest": true,
            "addsNothingToBase": true,
        }),
        mock: json!({
            "__mockBranchSummary": {
                "currentBranch": "fix/login-redirect",
                "ahead": 3,
                "behind": behind,
                "addsNothing": true,
                "lastCommit": null,
            },
        }),
        ..GitTask::default()
    }
}

fn no_worktree() {
    nothing_to_push();
    only_ahead();
    in_a_window_of_its_own();
}

#[track_caller]
fn nothing_to_push() {
    let page = on_a_merged_branch(4).launch();
    let window = open_task(&page);
    expect(&toggle(&window)).to_be_visible();
    expect(&badge(&window)).to_have_count(0);
    toggle(&window).hover();
    let tip = page.get_by_role(&Role::of("tooltip"));
    expect(&tip).to_contain_text("Show changes");
    expect(&tip.locator("[data-tooltip-row]")).to_have_count(0);

    toggle(&window).click();
    let header = window.get_by_test_id("surface-header-changes");
    let chip = header.get_by_test_id("changes-project-folder");
    expect(&header.get_by_test_id("changes-branch-name")).to_have_text("fix/login-redirect");
    expect(&chip).to_have_text("Project folder");
    expect(&header.get_by_test_id("changes-behind-count")).to_have_text("4");
    expect(&header.get_by_test_id("changes-ahead-count")).to_have_count(0);
    expect(&header.get_by_test_id("changes-ahead-behind"))
        .to_have_accessible_description("4 behind base branch");
    expect(&chip).to_have_accessible_description("This task has no worktree of its own");
    expect(&next_step(&window)).to_have_count(0);

    let menu = open_menu(&window);
    // Once the menu has its rows, a git row that is missing will not come any more.
    expect(&menu).to_contain_text("Hide changes");
    expect(&menu)
        .not()
        .to_contain_text(pattern("Push|Publish branch|Create pull request", ""));
    page.press("Escape");
    expect(&menu).to_be_hidden();
}

/// The number of commits ahead is not drawn on such a branch. With none behind either, nothing is.
#[track_caller]
fn only_ahead() {
    let page = on_a_merged_branch(0).launch();
    let header = open_changes(&page).get_by_test_id("surface-header-changes");
    expect(&header.get_by_test_id("changes-branch-name")).to_have_text("fix/login-redirect");
    expect(&header.get_by_test_id("changes-ahead-behind")).to_have_count(0);
}

/// The Changes panel in a window of its own draws the branch in its list of files, and has to say the same there.
#[track_caller]
fn in_a_window_of_its_own() {
    let agent = on_a_merged_branch(4).agent();
    let shown = json!({ "kind": "changes", "params": { "taskId": TASK, "projectId": PROJECT } });
    let page = open_app(
        &Open {
            size: agent.size,
            ..Open::default()
        },
        &[
            &agent.seed(),
            &agent.after,
            &format!("window.electronAPI.popOut.descriptor = {shown};"),
        ],
    );
    expect(&page.get_by_test_id("changes-branch-name"))
        .timeout(15_000)
        .to_have_text("fix/login-redirect");
    expect(&page.get_by_test_id("changes-project-folder")).to_be_visible();
    expect(&page.get_by_test_id("changes-behind-count")).to_have_text("4");
    expect(&page.get_by_test_id("changes-ahead-count")).to_have_count(0);
}

fn command_terminal() {
    let page = launch_in_git(json!({
        "branch": "main",
        "onBaseBranch": true,
        "unpushedCommitCount": 2,
        "pushTarget": "main",
    }));
    open_command_terminal(&page);
    let terminal = page.get_by_test_id("command-terminal-window");
    terminal.wait_visible(15_000);
    expect(&terminal.get_by_test_id("command-bar-changes-badge"))
        .to_have_attribute("data-badge", "unpushed");
    terminal
        .get_by_test_id("command-bar-changes-toggle")
        .click();
    expect(&next_step(&terminal)).to_contain_text("2 local commits");
    // A Command Terminal always shows the project folder, so nothing has to say it.
    expect(&terminal.get_by_test_id("changes-project-folder")).to_have_count(0);
    expect(&next_button(&terminal)).to_be_enabled();
    next_button(&terminal).click();
    let wanted = json!([{
        "action": "push",
        "target": { "kind": "terminal", "slot": "slot-1" },
        "projectId": PROJECT,
    }]);
    poll(|| sent(&page)).until(|sent| matches(sent, &wanted));
}

/// A task whose pull request comes from the branch `contrib` of somebody else's fork.
fn from_a_fork() -> Value {
    json!({
        "pr_number": 5,
        "pr_url": "https://github.com/example/repo/pull/5",
        "pr_state": "open",
        "pr_merge_readiness": "pending",
        "pr_head_sha": "a".repeat(40),
        "pr_head_branch": "contrib",
        "pr_head_repository": "contributor/repo",
        "pr_maintainer_can_push": null,
        "pr_head_local_sha": null,
    })
}

fn push_to_a_fork() {
    push_that_is_allowed();
    push_that_is_not();
}

#[track_caller]
fn push_that_is_allowed() {
    let page = GitTask {
        task: from_a_fork(),
        work_state: json!({
            "pushTarget": "contrib",
            "pushRepository": "contributor/repo",
            "canCreatePullRequest": false,
            "unpushedCommitCount": 1,
        }),
        ..GitTask::default()
    }
    .launch();
    let window = open_changes(&page);
    let line = next_step(&window);
    expect(&line).to_contain_text("1 local commit");
    let button = next_button(&line);
    expect(&button).to_have_text("Push");
    expect(&button).to_have_accessible_description("To contributor/repo, contrib");
    let menu = open_menu(&window);
    expect(&menu.get_by_role(&Role::exactly("button", "Push"))).to_be_visible();
    expect(&menu.get_by_text("Publish branch")).to_have_count(0);
}

#[track_caller]
fn push_that_is_not() {
    let mut task = from_a_fork();
    task["pr_maintainer_can_push"] = json!(0);
    let page = GitTask {
        task,
        work_state: json!({
            "pushTarget": "contrib",
            "pushRepository": "contributor/repo",
            "canCreatePullRequest": false,
            "unpushedCommitCount": 1,
            "pushBlockedBy": "contributor",
        }),
        ..GitTask::default()
    }
    .launch();
    let button = next_button(&open_changes(&page));
    expect(&button).to_be_disabled();
    expect(&button)
        .to_have_accessible_description("contributor does not allow edits by maintainers");
}

fn pull_from_a_fork() {
    pull_without_an_agent();
    pull_beside_an_agent();
}

/// The pull request has commits that the worktree has not. `status` is that of the task's agent.
#[track_caller]
fn launch_behind_the_fork(status: &str) -> Page {
    GitTask {
        task: from_a_fork(),
        session: json!({ "status": status }),
        work_state: json!({
            "pushTarget": "contrib",
            "pushRepository": "contributor/repo",
            "canCreatePullRequest": false,
            "pullRequestAhead": true,
        }),
        ..GitTask::default()
    }
    .launch()
}

#[track_caller]
fn pull_without_an_agent() {
    let page = launch_behind_the_fork("exited");
    let window = open_changes(&page);
    let line = next_step(&window);
    expect(&line).to_contain_text("Pull request has newer commits");
    let button = next_button(&line);
    expect(&button).to_have_text("Pull");
    expect(&button).to_have_accessible_description("From contributor/repo, contrib");
    let menu = open_menu(&window);
    expect(&menu.get_by_test_id("kebab-git-pull-pull-request")).to_be_enabled();
    page.press("Escape");
    button.click();
    poll(|| actions(&page)).to_be(vec!["pullPullRequest"]);
}

/// A pull changes the files under the agent, so it waits for the agent to stop. One that only waits is not stopped.
#[track_caller]
fn pull_beside_an_agent() {
    let page = launch_behind_the_fork("running");
    let button = next_button(&open_changes(&page));
    expect(&button).to_be_disabled();
    expect(&button).to_have_accessible_description("Available when the agent stops");
}

fn ready_to_merge() {
    checks_have_passed();
    checks_still_run();
}

#[track_caller]
fn checks_have_passed() {
    let page = GitTask {
        task: pull_request("ready"),
        ..GitTask::default()
    }
    .launch();
    let window = open_task(&page);
    expect(&badge(&window)).to_have_attribute("data-badge", "ready");
    toggle(&window).hover();
    let tip = page.get_by_role(&Role::of("tooltip"));
    expect(&tip.locator("[data-tooltip-row]")).to_have_texts(&["Pull request ready"]);
}

#[track_caller]
fn checks_still_run() {
    let page = GitTask {
        task: pull_request("pending"),
        ..GitTask::default()
    }
    .launch();
    let window = open_task(&page);
    expect(&toggle(&window)).to_be_visible();
    expect(&badge(&window)).to_have_count(0);
}
