use kangentic_shared_domain::git::*;
use kangentic_shared_types::{GitWorkState, Number, StringEnum, Task};

use crate::{assert_constant, each_case};

#[test]
fn has_the_same_limits_and_times() {
    assert_constant(
        "git-constants",
        &(
            MINIMUM_GIT_VERSION,
            MINIMUM_GIT_VERSION_DISPLAY,
            AUTO_FETCH_INTERVAL_MS,
            PR_REFRESH_INTERVAL_MS,
            IMAGE_PREVIEW_MAX_BYTES,
        ),
    );
}

#[test]
fn reads_branches_and_folders() {
    each_case("is-valid-git-branch-name", |case| {
        case.assert_returns(&is_valid_git_branch_name(&case.argument::<String>(0)));
    });
    each_case("project-roots", |case| {
        let path: String = case.argument(0);
        case.assert_returns(&(is_worktree_path(&path), resolve_project_root(&path)));
    });
}

#[test]
fn reads_a_tasks_branches() {
    each_case("task-git-base", |case| {
        case.assert_returns(&task_git_base(
            &case.argument::<Task>(0),
            &case.argument::<String>(1),
        ));
    });
    each_case("task-pr-head", |case| {
        case.assert_returns(&task_pr_head(&case.argument::<Task>(0)));
    });
    each_case("clear-pr-head", |case| {
        let mut task: Task = case.argument(0);
        clear_pr_head(&mut task);
        case.assert_returns(&task);
    });
}

#[test]
fn offers_the_next_git_step() {
    each_case("git-actions", |case| {
        let state: Option<GitWorkState> = case.argument(0);
        let (state, has_pull_request) = (state.as_ref(), case.argument(1));
        case.assert_returns(&(
            available_git_actions(state, has_pull_request),
            git_next_step(state, has_pull_request),
            state.map(|state| Number::new(pushable_commit_count(state))),
            state.map(|state| Number::new(commit_file_count(state))),
        ));
    });
    each_case("git-work-badge", |case| {
        let state: Option<GitWorkState> = case.argument(0);
        case.assert_returns(&git_work_badge(
            case.argument(1),
            case.argument(2),
            state.as_ref(),
        ));
    });
    each_case("create-pull-request-blocked-text", |case| {
        case.assert_returns(&create_pull_request_blocked_text(&case.argument(0)));
    });
}

#[test]
fn knows_pictures() {
    each_case("image-types", |case| {
        let path: String = case.argument(0);
        case.assert_returns(&(image_kind_for_path(&path), image_mime_type_for_path(&path)));
    });
    each_case("is-git-lfs-pointer", |case| {
        case.assert_returns(&is_git_lfs_pointer(case.argument::<String>(0).as_bytes()));
    });
}

#[test]
fn reads_a_pull_requests_address() {
    each_case("pr-urls", |case| {
        let url: String = case.argument(0);
        case.assert_returns(&(
            pr_number_from_url(&url),
            pull_request_url_without_suffix(&url),
        ));
    });
}

#[test]
fn chooses_a_worktree() {
    each_case("task-uses-worktree", |case| {
        case.assert_returns(&task_uses_worktree(case.argument(0), case.argument(1)));
    });
    each_case("stored-worktree-choice", |case| {
        case.assert_returns(&stored_worktree_choice(case.argument(0)));
    });
    let messages: Vec<_> = WorktreeRefusalReason::ALL
        .iter()
        .map(|reason| (reason, reason.message().english()))
        .collect();
    assert_constant("worktree-refusals", &messages);
    each_case("worktree-refusal-reasons", |case| {
        let text: String = case.argument(0);
        case.assert_returns(&(
            WorktreeRefusalReason::from_text(&text).is_some(),
            WorktreeRefusalReason::from_english(&text),
        ));
    });
}
