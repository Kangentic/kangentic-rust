use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_kit::icon::{FOLDER_GIT, FOLDER_GIT_2};
use kangentic_ui_kit::{Icon, IconData};

/// Where a task's agent runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorktreePlacement {
    #[default]
    Worktree,
    /// In the project's own folder.
    Project,
}

fn glyph(icon: IconData) -> Option<Element> {
    Some(rsx! {
        Icon { icon, size: 14.0 }
    })
}

/// Whether a task gets a worktree. With a `blocked_reason` it cannot, and the choice says why.
#[component]
pub fn WorktreePlacementControl(
    value: WorktreePlacement,
    onchange: EventHandler<WorktreePlacement>,
    blocked_reason: Option<String>,
) -> Element {
    let is_blocked = blocked_reason.is_some();
    let selected = if is_blocked {
        WorktreePlacement::Project
    } else {
        value
    };
    let options = vec![
        SegmentedControlOption {
            icon: glyph(FOLDER_GIT_2),
            tip: Some(t!("Run in a new worktree")),
            test_id: Some("worktree-option-worktree".to_owned()),
            disabled: is_blocked,
            disabled_reason: blocked_reason,
            ..SegmentedControlOption::new(
                WorktreePlacement::Worktree,
                t!("Worktree", context: "placement option"),
            )
        },
        SegmentedControlOption {
            icon: glyph(FOLDER_GIT),
            tip: Some(t!("Run in the project folder")),
            test_id: Some("worktree-option-project".to_owned()),
            ..SegmentedControlOption::new(
                WorktreePlacement::Project,
                t!("Project", context: "placement option"),
            )
        },
    ];
    rsx! {
        SegmentedControl {
            aria_label: t!("Where the agent runs"),
            test_id: "worktree-placement",
            quiet: true,
            value: selected,
            onchange: move |next| {
                if next != selected {
                    onchange.call(next);
                }
            },
            options,
        }
    }
}
