//! The first drawing of the sections beside a diff, with the properties of `fixtures/record/sections.tsx`.

use dioxus::prelude::*;
use kangentic_shared_domain::git::{GitActionsAvailable, GitNextStep};
use kangentic_shared_types::{
    GitActionStep, GitBranchSummaryResult, GitResolveRefResultOkKind, GitWorkState, PRCheck, PRChecks, Task,
};
use kangentic_ui_changes_list::{
    AheadBehindCounts, BaseKindIcon, BodyHeight, ChangesHistorySection, ChangesNextStep,
    ChangesNextStepStaging, ChangesPanelSkeleton, ChangesPullRequestSection, ChangesRailSection,
    ChangesStageTarget, ChecksProgressBadge, CommitSelectionBar, CountScope, ProjectFolderChip,
};
use kangentic_ui_task_detail::git::use_git_actions::GitActions;
use serde::Deserialize;
use serde_json::Value;

use crate::{Around, cases, drawn, drawn_in};

/// A value of a case's properties. `None` for one that is not there, and for `null`.
fn part<T: serde::de::DeserializeOwned>(props: &Value, name: &str) -> Option<T> {
    serde_json::from_value(props.get(name)?.clone()).unwrap()
}

#[test]
fn names_a_base_and_how_far_a_branch_is_from_it() {
    for case in cases("base-kind-icon") {
        let props: Value = case.argument(0);
        let kind: GitResolveRefResultOkKind = part(&props, "kind").unwrap();
        let (size, show_branch) = (part(&props, "size"), part(&props, "showBranch"));
        case.assert_returns(&drawn(move || match (size, show_branch) {
            (Some(size), Some(show_branch)) => rsx! {
                BaseKindIcon { kind, size, show_branch }
            },
            _ => rsx! {
                BaseKindIcon { kind }
            },
        }));
    }
    for case in cases("ahead-behind") {
        let summary: Option<GitBranchSummaryResult> = case.argument(0);
        case.assert_returns(&drawn(move || {
            rsx! {
                AheadBehindCounts { summary: summary.clone(), class: "flex items-center" }
            }
        }));
    }
    for case in cases("project-folder-chip") {
        case.assert_returns(&drawn(|| {
            rsx! {
                ProjectFolderChip {}
            }
        }));
    }
}

#[test]
fn draws_the_panel_before_it_is_there() {
    for case in cases("panel-skeleton") {
        case.assert_returns(&drawn(|| {
            rsx! {
                ChangesPanelSkeleton {}
            }
        }));
    }
}

#[test]
fn opens_and_closes_a_section() {
    for case in cases("rail-section") {
        let props: Value = case.argument(0);
        let body_height = props["bodyHeight"]
            .as_f64()
            .map_or(BodyHeight::Content, BodyHeight::Pixels);
        let has_parts = part(&props, "parts").unwrap_or(false);
        case.assert_returns(&drawn(move || {
            let trailing = has_parts.then(|| {
                rsx! {
                    i { "trailing" }
                }
            });
            let actions = has_parts.then(|| {
                rsx! {
                    b { "actions" }
                }
            });
            rsx! {
                ChangesRailSection {
                    open: part::<bool>(&props, "open").unwrap(),
                    on_toggle: |()| {},
                    label: rsx! { "Label" },
                    test_id_prefix: "rail",
                    trailing,
                    actions,
                    body_height,
                    max_body_height: part::<f64>(&props, "maxBodyHeight"),
                    collapsible: part::<bool>(&props, "collapsible").unwrap_or(true),
                    animate_height: part::<bool>(&props, "animateHeight").unwrap_or(false),
                    "body"
                }
            }
        }));
    }
    for case in cases("history-section") {
        let props: Value = case.argument(0);
        case.assert_returns(&drawn(move || {
            let count_scope = match props["countScope"].as_str() {
                Some("task") => CountScope::Task,
                _ => CountScope::Branch,
            };
            rsx! {
                ChangesHistorySection {
                    open: part::<bool>(&props, "open").unwrap(),
                    on_toggle: |()| {},
                    body_height: part::<f64>(&props, "bodyHeight").unwrap(),
                    commit_count: part::<usize>(&props, "commitCount"),
                    truncated: part::<bool>(&props, "truncated").unwrap(),
                    count_scope,
                    animate_height: part::<bool>(&props, "animateHeight").unwrap(),
                    "body"
                }
            }
        }));
    }
}

#[test]
fn names_the_commit_whose_changes_show() {
    for case in cases("commit-selection-bar") {
        let subject: Option<String> = case.argument(0);
        case.assert_returns(&drawn(move || {
            rsx! {
                CommitSelectionBar {
                    short_hash: "abc1234",
                    subject: subject.clone(),
                    back_label: "Back to Working",
                    on_close: |()| {},
                }
            }
        }));
    }
}

#[derive(Clone, Deserialize)]
struct RecordedTarget {
    paths: Vec<String>,
    staged: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedStaging {
    target: Option<RecordedTarget>,
    staged_count: usize,
    changed_count: usize,
    busy: bool,
    disabled_reason: Option<String>,
}

impl RecordedStaging {
    fn staging(self) -> ChangesNextStepStaging {
        ChangesNextStepStaging {
            target: self
                .target
                .map(|RecordedTarget { paths, staged }| ChangesStageTarget { paths, staged }),
            staged_count: self.staged_count,
            changed_count: self.changed_count,
            busy: self.busy,
            disabled_reason: self.disabled_reason,
            on_stage: Callback::new(|_| {}),
        }
    }
}

/// Called while a component draws, because a callback belongs to one.
fn git_actions(git: &Value) -> GitActions {
    let nothing = Callback::new(|()| {});
    GitActions {
        state: part::<GitWorkState>(git, "state"),
        available: GitActionsAvailable::default(),
        next_step: part::<GitNextStep>(git, "nextStep"),
        busy: part::<GitActionStep>(git, "busy"),
        disabled_reason: part(git, "disabledReason"),
        commit_disabled_reason: part(git, "commitDisabledReason"),
        push_disabled_reason: part(git, "pushDisabledReason"),
        pull_disabled_reason: part(git, "pullDisabledReason"),
        push_tip: part(git, "pushTip"),
        pull_tip: part(git, "pullTip"),
        create_pull_request_disabled_reason: part(git, "createPullRequestDisabledReason"),
        open_commit: nothing,
        push: nothing,
        pull_pull_request: nothing,
        open_create_pull_request: nothing,
        dialogs: None,
    }
}

#[test]
fn offers_what_git_needs_next() {
    for case in cases("next-step") {
        let git: Value = case.argument(0);
        let staging: Option<RecordedStaging> = case.argument(1);
        case.assert_returns(&drawn(move || {
            rsx! {
                ChangesNextStep {
                    git: git_actions(&git),
                    staging: staging.clone().map(RecordedStaging::staging),
                }
            }
        }));
    }
}

#[test]
fn shows_the_checks_of_a_pull_request() {
    for case in cases("checks-progress") {
        let (checks, open): (Vec<PRCheck>, bool) = (case.argument(0), case.argument(1));
        case.assert_returns(&drawn(move || {
            rsx! {
                ChecksProgressBadge { checks: checks.clone(), open }
            }
        }));
    }
    for case in cases("pull-request-section") {
        let (task, checks): (Task, Option<PRChecks>) = (case.argument(0), case.argument(1));
        let (open, sending): (bool, bool) = (case.argument(2), case.argument(3));
        let around = Around {
            pr_fixes: case.argument(4),
        };
        let markup = drawn_in(around, move || {
            rsx! {
                ChangesPullRequestSection {
                    task: task.clone(),
                    checks: checks.clone(),
                    open,
                    on_toggle: |()| {},
                    sending,
                    on_send: |()| {},
                }
            }
        });
        case.assert_returns(&markup);
    }
}
