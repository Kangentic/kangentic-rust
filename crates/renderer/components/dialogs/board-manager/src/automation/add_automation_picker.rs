use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::automations::manifest::{
    automation_manifest, automation_trigger_phrase,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationTrigger, AutomationType, Swimlane};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::automation::automation_drafts::{
    AutomationDraft, column_facts, describe_draft, picker_types,
};
use crate::automation::automation_icons::{AutomationIcon, AutomationMarks, draft_marks};

/// A column, and its automations as they are edited.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDrafts {
    pub column: Swimlane,
    pub drafts: Vec<AutomationDraft>,
}

/// The menu that adds an automation to a column: a new one of a type, or a copy of one another column has. A type the
/// column cannot run says why.
#[component]
pub fn AddAutomationPicker(
    /// The button it stands at.
    anchor: ElementRef,
    column: Swimlane,
    trigger: AutomationTrigger,
    other_columns: Vec<ColumnDrafts>,
    onpicktype: EventHandler<AutomationType>,
    onpickcopy: EventHandler<AutomationDraft>,
    onclose: EventHandler<()>,
) -> Element {
    let mut filter = use_signal(String::new);
    let menu = use_element_ref();
    let input = use_element_ref();
    let position = PopoverOptions {
        prefer_right: PreferRight::No,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&anchor, &menu, true, position);
    page::use_outside_press(true, [&menu, &anchor], move || onclose.call(()));
    use_effect_on((), {
        let input = input.clone();
        move |()| {
            if let Some(input) = input.get() {
                page::focus(&input);
            }
        }
    });

    let needle = js::trim(&filter.read()).to_lowercase();
    let matches = |text: &str| text.to_lowercase().contains(&needle);
    let mut types = picker_types(&column_facts(&column, None, None), trigger);
    types.retain(|offered| matches(&automation_manifest(offered.automation_type).label.show()));
    let mut copies: Vec<(Swimlane, AutomationDraft)> = Vec::new();
    for ColumnDrafts { column, drafts } in other_columns {
        let is_column = matches(&column.name);
        let drafts = drafts
            .into_iter()
            .filter(|draft| is_column || matches(&draft.name));
        copies.extend(drafts.map(|draft| (column.clone(), draft)));
    }
    let has_nothing = types.is_empty() && copies.is_empty();
    rsx! {
        OverlayPopover {
            open: true,
            popover: menu,
            portal: true,
            transform_origin: placement.center_origin(),
            class: "fixed z-[2147483646] w-[26rem] max-h-96 overflow-y-auto rounded-lg border border-edge bg-surface-raised shadow-xl",
            "data-testid": "column-automation-picker",
            div { class: "sticky top-0 border-b border-edge/60 bg-surface-raised p-2",
                input {
                    onmounted: move |event| input.keep(&event),
                    "data-testid": "column-automation-picker-filter",
                    value: filter(),
                    oninput: move |event| filter.set(event.value()),
                    placeholder: t!("Search automations"),
                    onkeydown: move |event| {
                        if event.key() == Key::Escape {
                            // Before the dialog hears it.
                            event.prevent_default();
                            page::stop(&event);
                            onclose.call(());
                        }
                    },
                    class: "w-full rounded border border-edge-input bg-surface-control px-2 py-1 text-xs text-fg-tertiary placeholder-fg-muted focus:border-accent focus:outline-none",
                }
            }
            PickerGroup { label: t!("New automation"),
                for offered in types {
                    NewAutomationOption {
                        key: "{offered.automation_type.as_str()}",
                        automation_type: offered.automation_type,
                        reason: offered.runnable.err().map(|reason| reason.show()),
                        onpick: onpicktype,
                    }
                }
            }
            if !copies.is_empty() {
                PickerGroup { label: t!("Copy existing"),
                    for (column , draft) in copies {
                        CopyAutomationOption {
                            key: "{column.id}:{draft.id}",
                            column,
                            draft,
                            onpick: onpickcopy,
                        }
                    }
                }
            }
            if has_nothing {
                p { class: "px-3 py-3 text-xs text-fg-faint", {t!("Nothing matches that.")} }
            }
        }
    }
}

#[component]
fn PickerGroup(label: String, children: Element) -> Element {
    rsx! {
        div { class: "border-b border-edge/40 py-1 last:border-b-0",
            p { class: "px-3 py-1 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
                {label}
            }
            {children}
        }
    }
}

#[component]
fn NewAutomationOption(
    automation_type: AutomationType,
    /// Why the column cannot run it.
    reason: Option<String>,
    onpick: EventHandler<AutomationType>,
) -> Element {
    let entry = automation_manifest(automation_type);
    let is_off = reason.is_some();
    let look = if is_off {
        "cursor-not-allowed opacity-55"
    } else {
        "cursor-pointer hover:bg-surface-hover"
    };
    rsx! {
        button {
            r#type: "button",
            "data-testid": "column-automation-picker-type",
            "data-type": automation_type.as_str(),
            "aria-disabled": "{is_off}",
            onclick: move |_| {
                if !is_off {
                    onpick.call(automation_type);
                }
            },
            class: "flex w-full items-start gap-2 px-3 py-2 text-left {look}",
            AutomationIcon {
                name: entry.icon,
                size: 14.0,
                class: "mt-0.5 shrink-0 text-fg-muted",
            }
            span { class: "min-w-0",
                span { class: "block text-xs text-fg", {entry.label.show()} }
                span { class: "block text-[11px] text-fg-faint",
                    {reason.unwrap_or_else(|| entry.description.show())}
                }
            }
        }
    }
}

#[component]
fn CopyAutomationOption(
    column: Swimlane,
    draft: AutomationDraft,
    onpick: EventHandler<AutomationDraft>,
) -> Element {
    let levels = use_outside().priorities();
    let phrase = automation_trigger_phrase(draft.trigger).show();
    let copied = draft.clone();
    rsx! {
        button {
            r#type: "button",
            "data-testid": "column-automation-picker-copy",
            "data-name": draft.name.clone(),
            "data-type": draft.r#type.as_str(),
            "data-column-id": column.id,
            onclick: move |_| onpick.call(copied.clone()),
            class: "flex w-full cursor-pointer items-start gap-2 px-3 py-2 text-left hover:bg-surface-hover",
            AutomationIcon {
                name: automation_manifest(draft.r#type).icon,
                size: 14.0,
                class: "mt-0.5 shrink-0 text-fg-muted",
            }
            span { class: "min-w-0",
                span {
                    "data-testid": "column-automation-picker-copy-title",
                    class: "flex items-center gap-1.5",
                    span { class: "truncate text-xs text-fg", {draft.name.clone()} }
                    AutomationMarks { marks: draft_marks(&draft, &levels) }
                }
                span { class: "block truncate text-[11px] text-fg-faint", {describe_draft(&draft)} }
                span { class: "block text-[11px] text-fg-muted",
                    {t!("{columnName}, {triggerPhrase}", columnName = &column.name, triggerPhrase = phrase)}
                }
            }
        }
    }
}
