//! What stands beside a branch's name: `BranchContextParts.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{GitBranchSummaryResult, Number};
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_DOWN, ARROW_UP, FOLDER};

/// How far the branch is from its base. Commits the base has already do not count as ahead.
#[component]
pub fn AheadBehindCounts(
    summary: Option<GitBranchSummaryResult>,
    #[props(into)] class: String,
) -> Element {
    let ahead = summary
        .as_ref()
        .filter(|summary| !summary.adds_nothing)
        .map_or(Number::ZERO, |summary| summary.ahead);
    let behind = summary.map_or(Number::ZERO, |summary| summary.behind);
    if ahead == 0.0 && behind == 0.0 {
        return rsx! {};
    }
    let label = if ahead > 0.0 {
        t!(
            "{ahead} ahead, {behind} behind base branch",
            ahead = ahead.get(),
            behind = behind.get()
        )
    } else {
        t!("{behind} behind base branch", behind = behind.get())
    };
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: class.clone(), "data-testid": "changes-ahead-behind", ..tip,
                    if ahead > 0.0 {
                        span {
                            class: "flex items-center gap-0.5 tabular-nums",
                            "data-testid": "changes-ahead-count",
                            Icon { icon: ARROW_UP, size: 11.0, class: "text-green-400" }
                            "{ahead}"
                        }
                    }
                    if behind > 0.0 {
                        span {
                            class: "flex items-center gap-0.5 tabular-nums",
                            "data-testid": "changes-behind-count",
                            Icon { icon: ARROW_DOWN, size: 11.0, class: "text-red-400" }
                            "{behind}"
                        }
                    }
                }
            },
        }
    }
}

/// Says that a task works in the project's own folder.
#[component]
pub fn ProjectFolderChip() -> Element {
    rsx! {
        Tooltip {
            label: t!("This task has no worktree of its own"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "inline-flex shrink-0 items-center gap-1 rounded border border-edge-subtle px-1 py-px text-[11px] font-medium leading-none text-fg-muted",
                    "data-testid": "changes-project-folder",
                    ..tip,
                    Icon { icon: FOLDER, size: 10.0 }
                    {t!("Project folder")}
                }
            },
        }
    }
}
