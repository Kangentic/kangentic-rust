//! The notes of one release, section by section.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::text::markdown_renderer::MarkdownRenderer;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, TRIANGLE_ALERT};

use crate::updates::release_notes_sections::{ReleaseSection, ReleaseSectionKey};

/// A section of up to this many lines shows whole.
const SECTION_WHOLE_LIMIT: usize = 6;
/// How many lines a longer one shows at first.
const SECTION_PREVIEW_LINES: usize = 5;

/// `useSectionLabels`
#[must_use]
pub fn section_label(key: ReleaseSectionKey) -> String {
    match key {
        ReleaseSectionKey::Breaking => t!("Breaking changes", context: "release notes section"),
        ReleaseSectionKey::Features => t!("Features", context: "release notes section"),
        ReleaseSectionKey::Fixes => t!("Fixes", context: "release notes section"),
        ReleaseSectionKey::Other => t!("Other", context: "release notes section"),
        ReleaseSectionKey::Unknown => t!("Changes", context: "release notes section"),
    }
}

const fn section_name(key: ReleaseSectionKey) -> &'static str {
    match key {
        ReleaseSectionKey::Breaking => "breaking",
        ReleaseSectionKey::Features => "features",
        ReleaseSectionKey::Fixes => "fixes",
        ReleaseSectionKey::Other => "other",
        ReleaseSectionKey::Unknown => "unknown",
    }
}

fn section_title(section: &ReleaseSection) -> String {
    if section.key == ReleaseSectionKey::Unknown && !section.title.is_empty() {
        return section.title.clone();
    }
    section_label(section.key)
}

#[component]
fn Section(section: ReleaseSection) -> Element {
    let mut expanded = use_signal(|| false);
    let total = section.items.len();
    let is_cut = !expanded() && total > SECTION_WHOLE_LIMIT;
    let shown = if is_cut { SECTION_PREVIEW_LINES } else { total };
    let lines: Vec<String> = section
        .items
        .iter()
        .take(shown)
        .map(|item| format!("- {item}"))
        .collect();
    rsx! {
        section {
            class: "flex flex-col gap-1.5",
            "data-testid": "release-section",
            "data-section": section_name(section.key),
            div { class: "flex items-center gap-2",
                h3 { class: "flex items-center gap-1.5 text-sm font-semibold text-fg",
                    if section.key == ReleaseSectionKey::Breaking {
                        Icon {
                            icon: TRIANGLE_ALERT,
                            size: 15.0,
                            class: "text-fg-muted",
                            "aria-hidden": "true",
                        }
                    }
                    {section_title(&section)}
                }
                CountBadge {
                    count: total,
                    variant: CountBadgeVariant::Tinted,
                    size: CountBadgeSize::Pill,
                    class: "text-fg-muted",
                    test_id: "release-section-count",
                }
            }
            MarkdownRenderer { content: lines.join("\n"), class: "text-sm text-fg-secondary" }
            if is_cut {
                button {
                    r#type: "button",
                    onclick: move |_| expanded.set(true),
                    class: "flex w-fit items-center gap-1 pl-4 text-sm text-accent-fg hover:underline",
                    "data-testid": "release-section-show-more",
                    {t!("Show {hiddenCount} more", hiddenCount = total - shown)}
                    Icon { icon: CHEVRON_DOWN, size: 14.0, "aria-hidden": "true" }
                }
            }
        }
    }
}

#[component]
pub fn ReleaseSections(sections: Rc<Vec<ReleaseSection>>) -> Element {
    if sections.is_empty() {
        return rsx! {
            p {
                class: "text-sm text-fg-muted",
                "data-testid": "release-sections-empty",
                {t!("This release has no notes.")}
            }
        };
    }
    rsx! {
        div { class: "flex flex-col gap-5", "data-testid": "release-sections",
            // An unknown heading can come twice, so its place is part of the key.
            for (index , section) in sections.iter().enumerate() {
                Section {
                    key: "{section_name(section.key)}:{section.title}:{index}",
                    section: section.clone(),
                }
            }
        }
    }
}
