//! The design guide as its changes or as one text: `DesignGuideDialog.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use jiff::Timestamp;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::design_guide::DEFAULT_DESIGN_GUIDE_RULES;
use kangentic_shared_content::artifacts::design_guide_changes::{
    DesignGuideDiffEntry, apply_guide_changes, guide_changes_from_text, guide_diff,
    settled_guide_changes, without_guide_change,
};
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_types::{DesignGuideChange, DesignGuideEdit};
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::fields::template_text_field::TemplateTextField;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{NOTEBOOK_PEN, UNDO_2};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::settings_editor_dialog::SettingsEditorDialog;

use crate::artifacts_tab::design_guide_card::age_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum GuideView {
    #[default]
    Changes,
    Text,
}

#[component]
fn GuideDiffBlock(entry: DesignGuideDiffEntry) -> Element {
    rsx! {
        div { class: "overflow-hidden rounded border border-edge py-1 font-mono text-xs leading-relaxed",
            if let Some(context) = entry.context {
                div { class: "truncate px-2 text-fg-muted",
                    span { class: "select-none whitespace-pre opacity-50", "  " }
                    {context}
                }
            }
            if let Some(removed) = entry.removed {
                div { class: "whitespace-pre-wrap break-words px-2 bg-red-500/15 text-[color-mix(in_srgb,var(--color-red-500)_50%,var(--color-fg))]",
                    span { class: "select-none opacity-50", "- " }
                    {removed}
                }
            }
            if let Some(added) = entry.added {
                div { class: "whitespace-pre-wrap break-words px-2 bg-green-500/15 text-[color-mix(in_srgb,var(--color-green-500)_50%,var(--color-fg))]",
                    span { class: "select-none opacity-50", "+ " }
                    {added}
                }
            }
        }
    }
}

#[component]
pub fn DesignGuideDialog(
    /// What was stored when it opened. An agent's change in the meantime does not reach an open dialog.
    stored: Vec<DesignGuideChange>,
    onsave: EventHandler<DesignGuideEdit>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_stats_accounts_app();
    let rules = &DEFAULT_DESIGN_GUIDE_RULES;
    let opened = use_hook(|| Rc::new(stored));
    let mut changes = use_signal(|| settled_guide_changes(rules, &opened));
    let initial_text = use_hook(|| Rc::<str>::from(apply_guide_changes(rules, &opened)));
    let mut text = use_signal(|| initial_text.to_string());
    let mut view = use_signal(|| GuideView::Changes);
    let window = app.window.clone();
    let drafted_changes = move || {
        let (text, changes) = (text.peek(), changes.peek());
        if *text == apply_guide_changes(rules, &changes) {
            return changes.clone();
        }
        let now = Timestamp::from_millisecond(window.now()).unwrap_or_default();
        guide_changes_from_text(rules, &text, &changes, Some(&to_iso_string(now)))
    };
    let mut show = move |next: Vec<DesignGuideChange>| {
        text.set(apply_guide_changes(rules, &next));
        changes.set(next);
    };
    let change_view = {
        let drafted_changes = drafted_changes.clone();
        move |next: GuideView| {
            if next == GuideView::Changes {
                let drafted = drafted_changes();
                show(drafted);
            }
            view.set(next);
        }
    };
    let entries = guide_diff(rules, &changes.read());
    let has_entries = !entries.is_empty();
    let view_option = |value, label, test_id: &str| SegmentedControlOption {
        test_id: Some(test_id.to_owned()),
        ..SegmentedControlOption::new(value, label)
    };
    // Settings written by hand can hold an id twice.
    let keys = unique_keys(entries.iter().map(|entry| entry.id.as_str()));
    let rows = entries.into_iter().zip(keys).map(|(entry, key)| {
        let id = entry.id.clone();
        let age = entry.at.as_deref().map(|at| age_of(&app, at)).unwrap_or_default();
        rsx! {
            div { key: "{key}", class: "flex flex-col gap-1.5", "data-testid": "design-guide-change",
                div { class: "flex items-center gap-2",
                    span { class: "min-w-0 flex-1 text-xs text-fg-muted", {age} }
                    Tooltip {
                        label: t!("Undo"),
                        describe: false,
                        draw: move |tip: Vec<Attribute>| {
                            let id = id.clone();
                            rsx! {
                                Pill {
                                    size: PillSize::Icon,
                                    onclick: move |_| {
                                        let next = without_guide_change(rules, &changes.peek(), &id);
                                        show(next);
                                    },
                                    aria_label: t!("Undo"),
                                    class: "flex-shrink-0 bg-surface-hover/50 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg-secondary",
                                    "data-testid": "design-guide-undo",
                                    attributes: tip,
                                    Icon { icon: UNDO_2, size: 14.0 }
                                }
                            }
                        },
                    }
                }
                GuideDiffBlock { entry }
            }
        }
    });
    rsx! {
        SettingsEditorDialog {
            title: t!("Design guide"),
            icon: rsx! {
                Icon { icon: NOTEBOOK_PEN, size: 16.0, class: "text-fg-muted" }
            },
            discard_message: t!("Closing now will discard your edits to the design guide."),
            dirty: *text.read() != *initial_text,
            onsave: move |()| {
                onsave.call(DesignGuideEdit { opened: opened.to_vec(), changes: drafted_changes() });
            },
            onclose,
            test_id: "design-guide",
            div { class: "flex min-h-0 flex-1 flex-col gap-4",
                if has_entries {
                    div { class: "flex",
                        SegmentedControl {
                            quiet: true,
                            value: view(),
                            onchange: change_view,
                            aria_label: t!("Design guide"),
                            test_id: "design-guide-view",
                            options: vec![
                                view_option(GuideView::Changes, t!("Changes"), "design-guide-view-changes"),
                                view_option(GuideView::Text, t!("Full text"), "design-guide-view-text"),
                            ],
                        }
                    }
                }
                if has_entries && view() == GuideView::Changes {
                    div {
                        class: "-mb-4 -mr-4 min-h-0 flex-1 overflow-y-auto pb-4 pr-4",
                        "data-testid": "design-guide-changes",
                        div { class: "flex flex-col gap-4", {rows} }
                    }
                } else {
                    TemplateTextField {
                        value: text(),
                        onchange: move |next| text.set(next),
                        test_id: "design-guide-dialog-field",
                        rows: 15,
                        fill: true,
                        aria_label: t!("Design guide"),
                    }
                }
            }
        }
    }
}
