//! The section with the branch's commits: `ChangesHistorySection.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};

use crate::changes_rail_section::{BodyHeight, ChangesRailSection};

/// Whose commits are counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CountScope {
    #[default]
    Branch,
    /// A finished task's own.
    Task,
}

/// `commit_count` is `None` until it is known, and the header has no count then.
#[component]
pub fn ChangesHistorySection(
    open: bool,
    on_toggle: EventHandler<()>,
    body_height: f64,
    commit_count: Option<usize>,
    /// Whether there are more commits than those.
    truncated: bool,
    #[props(default)] count_scope: CountScope,
    animate_height: bool,
    children: Element,
) -> Element {
    let trailing = commit_count.map(|count| {
        let tip = match count_scope {
            _ if truncated => t!(
                "Showing the latest {commitCount, plural, one {# commit} other {# commits}}",
                commitCount = count
            ),
            CountScope::Task => t!(
                "{commitCount, plural, one {# commit for this task} other {# commits for this task}}",
                commitCount = count
            ),
            CountScope::Branch => t!(
                "{commitCount, plural, one {# commit on this branch} other {# commits on this branch}}",
                commitCount = count
            ),
        };
        rsx! {
            Tooltip {
                label: tip,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "inline-flex", ..tip,
                        CountBadge {
                            count,
                            variant: CountBadgeVariant::Tinted,
                            size: CountBadgeSize::Pill,
                            test_id: "changes-history-count",
                        }
                    }
                },
            }
        }
    });
    rsx! {
        ChangesRailSection {
            open,
            on_toggle,
            label: rsx! {
                {t!("History")}
            },
            trailing,
            test_id_prefix: "changes-history",
            body_height: BodyHeight::Pixels(body_height),
            animate_height,
            {children}
        }
    }
}
