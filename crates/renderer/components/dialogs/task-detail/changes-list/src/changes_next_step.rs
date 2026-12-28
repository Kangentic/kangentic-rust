//! What git needs next, with its button: `ChangesNextStep.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::git::{GitNextStep, pushable_commit_count};
use kangentic_shared_types::StringEnum;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_DOWN, ARROW_UP, GIT_COMMIT_HORIZONTAL, GIT_PULL_REQUEST, IconData, LOADER_CIRCLE, MINUS,
    PLUS,
};
use kangentic_ui_task_detail::git::use_git_actions::GitActions;

const BUTTON_CLASS: &str = "inline-flex h-[26px] flex-shrink-0 items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-edge/50 bg-surface-hover/30 px-2.5 text-xs text-fg-secondary transition-colors hover:border-edge hover:bg-surface-hover hover:text-fg disabled:cursor-default disabled:opacity-60 disabled:hover:border-edge/50 disabled:hover:bg-surface-hover/30 disabled:hover:text-fg-secondary";

/// The files the stage button is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangesStageTarget {
    pub paths: Vec<String>,
    /// Whether they are staged now, so that the button takes them out.
    pub staged: bool,
}

#[derive(Clone, PartialEq)]
pub struct ChangesNextStepStaging {
    /// The selected files. Without any there is no button.
    pub target: Option<ChangesStageTarget>,
    pub staged_count: usize,
    pub changed_count: usize,
    pub busy: bool,
    pub disabled_reason: Option<String>,
    pub on_stage: Callback<ChangesStageTarget>,
}

/// What a step shows.
struct Step {
    text: String,
    label: String,
    icon: IconData,
    /// Why its button is off.
    reason: Option<String>,
    tip: Option<String>,
}

fn commit_text(file_count: f64, staging: Option<&ChangesNextStepStaging>) -> String {
    match staging {
        Some(staging) if staging.staged_count > 0 => t!(
            "{stagedCount} of {changedCount, plural, one {# file staged} other {# files staged}}",
            stagedCount = staging.staged_count,
            changedCount = staging.changed_count
        ),
        _ => t!(
            "{fileCount, plural, one {# changed file} other {# changed files}}",
            fileCount = file_count
        ),
    }
}

fn icon_or_spinner(is_busy: bool, icon: IconData) -> Element {
    rsx! {
        if is_busy {
            Icon { icon: LOADER_CIRCLE, size: 12.0, class: "flex-shrink-0 animate-spin" }
        } else {
            span { "aria-hidden": "true", class: "flex flex-shrink-0 opacity-70",
                Icon { icon, size: 12.0 }
            }
        }
    }
}

fn stage_button(staging: ChangesNextStepStaging, target: ChangesStageTarget) -> Element {
    let count = target.paths.len();
    let label = match (count > 1, target.staged) {
        (true, true) => t!(
            "{count, plural, one {Unstage # file} other {Unstage # files}}",
            count = count
        ),
        (true, false) => t!(
            "{count, plural, one {Stage # file} other {Stage # files}}",
            count = count
        ),
        (false, true) => t!("Unstage file"),
        (false, false) => t!("Stage file"),
    };
    let ChangesNextStepStaging {
        busy,
        disabled_reason,
        on_stage,
        ..
    } = staging;
    let is_off = disabled_reason.is_some() || busy;
    rsx! {
        Tooltip {
            label: disabled_reason.unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| {
                let target = target.clone();
                let staged = target.staged;
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| on_stage.call(target.clone()),
                        disabled: is_off,
                        class: BUTTON_CLASS,
                        "data-testid": "changes-stage-button",
                        "data-staged": if staged { "true" } else { "false" },
                        ..tip,
                        {icon_or_spinner(busy, if staged { MINUS } else { PLUS })}
                        {label.clone()}
                    }
                }
            },
        }
    }
}

/// Nothing shows while there is no next step.
#[component]
pub fn ChangesNextStep(git: GitActions, staging: Option<ChangesNextStepStaging>) -> Element {
    let (Some(state), Some(next_step)) = (&git.state, git.next_step) else {
        return rsx! {};
    };
    let step = match next_step {
        GitNextStep::Commit => Step {
            text: commit_text(state.uncommitted_file_count.get(), staging.as_ref()),
            label: t!("Commit", context: "git action"),
            icon: GIT_COMMIT_HORIZONTAL,
            reason: git.commit_disabled_reason.clone(),
            tip: None,
        },
        GitNextStep::PullPullRequest => Step {
            text: t!("Pull request has newer commits"),
            label: t!("Pull", context: "git action"),
            icon: ARROW_DOWN,
            reason: git.pull_disabled_reason.clone(),
            tip: git.pull_tip.clone(),
        },
        // The original gives this button the reason all buttons share, and not the one that is only about pushing.
        GitNextStep::Publish => Step {
            text: t!("Branch not published"),
            label: t!("Publish branch"),
            icon: ARROW_UP,
            reason: git.disabled_reason.clone(),
            tip: None,
        },
        GitNextStep::Push => Step {
            text: t!(
                "{commitCount, plural, one {# local commit} other {# local commits}}",
                commitCount = pushable_commit_count(state)
            ),
            label: t!("Push", context: "git action"),
            icon: ARROW_UP,
            reason: git.push_disabled_reason.clone(),
            tip: git.push_tip.clone(),
        },
        GitNextStep::CreatePullRequest => Step {
            text: t!("No pull request"),
            label: t!("Create pull request"),
            icon: GIT_PULL_REQUEST,
            reason: git.create_pull_request_disabled_reason.clone(),
            tip: None,
        },
    };
    let stage_button = staging
        .filter(|_| next_step == GitNextStep::Commit)
        .and_then(|staging| {
            let target = staging.target.clone()?;
            Some(stage_button(staging, target))
        });
    let run = move || match next_step {
        GitNextStep::Commit => git.open_commit.call(()),
        GitNextStep::PullPullRequest => git.pull_pull_request.call(()),
        GitNextStep::Publish | GitNextStep::Push => git.push.call(()),
        GitNextStep::CreatePullRequest => git.open_create_pull_request.call(()),
    };
    let is_busy = git.busy.is_some();
    let is_off = step.reason.is_some();
    let Step { label, icon, .. } = step;
    rsx! {
        div {
            class: "flex flex-shrink-0 items-center gap-2 border-b border-edge px-2 py-2",
            "data-testid": "changes-next-step",
            "data-step": next_step.as_str(),
            span {
                class: "min-w-0 flex-1 truncate text-xs text-fg-muted",
                "data-testid": "changes-next-step-text",
                {step.text}
            }
            {stage_button}
            Tooltip {
                label: step.reason.or(step.tip).unwrap_or_default(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| run(),
                        disabled: is_off,
                        class: BUTTON_CLASS,
                        "data-testid": "changes-next-step-button",
                        ..tip,
                        {icon_or_spinner(is_busy, icon.clone())}
                        {label.clone()}
                    }
                },
            }
        }
    }
}
