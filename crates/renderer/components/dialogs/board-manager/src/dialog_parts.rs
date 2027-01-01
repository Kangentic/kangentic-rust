//! The small parts `BoardManagerDialog.tsx` draws for itself.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{OrUnknown, Swimlane, SwimlaneRole};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_common::fields::setting_text::{SETTING_DESCRIPTION_CLASS, SETTING_LABEL_CLASS};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ROTATE_CCW;
use kangentic_ui_settings_panel::settings::settings_card::InfoTip;

use crate::column::column_mark::ColumnMark;

const PALE_PILL_CLASS: &str = "bg-surface-control/60 text-fg-faint flex-shrink-0";

/// "To Do" or "Done". A role this version does not know counts as Done.
#[must_use]
pub fn role_name(role: &OrUnknown<SwimlaneRole>) -> String {
    if *role == SwimlaneRole::Todo {
        t!("To Do", context: "column role")
    } else {
        t!("Done", context: "column role")
    }
}

/// Whether it is To Do or Done, where no agent ever runs.
#[must_use]
pub fn is_terminal(column: &Swimlane) -> bool {
    let role = column.role.as_ref();
    role.is_some_and(|role| *role == SwimlaneRole::Todo || *role == SwimlaneRole::Done)
}

/// A field with its name. `info` stands behind an icon beside the name.
#[component]
pub fn SettingField(
    label: String,
    info: Option<String>,
    hint: Option<Element>,
    children: Element,
    #[props(default)] class: &'static str,
) -> Element {
    rsx! {
        div { class: "flex flex-col h-full {class}",
            div { class: "flex items-center justify-between gap-2",
                span { class: "flex min-w-0 items-center gap-1.5",
                    label { class: SETTING_LABEL_CLASS, {label.clone()} }
                    if let Some(info) = info {
                        InfoTip { label, text: info }
                    }
                }
                {hint}
            }
            div { class: "mt-1.5", {children} }
        }
    }
}

/// Takes a value back to what it is when nobody set it.
#[component]
pub fn ResetHint(tip: String, onclick: EventHandler<()>) -> Element {
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onclick.call(()),
                    class: "flex flex-shrink-0 items-center gap-1 text-xs text-fg-faint hover:text-fg-tertiary transition-colors",
                    ..tip,
                    Icon { icon: ROTATE_CCW, size: 11.0 }
                    {t!("Reset")}
                }
            },
        }
    }
}

/// Why a section has no fields here.
#[component]
pub fn DisabledSectionNotice(reason: String) -> Element {
    rsx! {
        p { class: "{SETTING_DESCRIPTION_CLASS} pt-3 pb-1 max-w-2xl", {reason} }
    }
}

/// What the page of a column is about: the column, its place, and the profile that shows.
#[component]
pub fn DetailIdentityHeader(
    draft: Swimlane,
    position: usize,
    total: usize,
    /// `None` for Default.
    profile_name: Option<String>,
) -> Element {
    let icon = (&draft).into();
    let name = if draft.name.is_empty() {
        t!("Untitled")
    } else {
        draft.name
    };
    let profile_name = profile_name.filter(|name| !name.is_empty());
    rsx! {
        div { class: "flex items-center gap-2.5 px-7 py-2.5 border-b border-edge/60 flex-shrink-0",
            ColumnMark {
                column: icon,
                color: draft.color,
                size: 18.0,
                dot_class: "block w-4 h-4 rounded-full flex-shrink-0",
            }
            span { class: "text-sm font-semibold text-fg truncate", {name} }
            if let Some(role) = &draft.role {
                Pill { size: PillSize::Sm, class: PALE_PILL_CLASS, {role_name(role)} }
            }
            Pill { size: PillSize::Sm, class: PALE_PILL_CLASS,
                Trans { {t!("{position} of {total}", position = position, total = total)} }
            }
            if let Some(name) = profile_name {
                Pill {
                    size: PillSize::Sm,
                    class: "bg-accent/15 text-accent flex-shrink-0",
                    "data-testid": "board-manager-active-profile-pill",
                    {name}
                }
            }
            div { class: "flex-1" }
        }
    }
}

/// The column a removal is about, as its row in the rail draws it.
#[component]
pub fn RemoveColumnTarget(column: Swimlane, position: usize, total: usize) -> Element {
    let icon = (&column).into();
    let name = js::trim(&column.name);
    let name = if name.is_empty() {
        t!("Untitled")
    } else {
        name.to_owned()
    };
    rsx! {
        div { class: "flex items-center gap-2.5 rounded bg-surface px-3 py-2 text-sm font-medium text-fg",
            ColumnMark {
                column: icon,
                color: column.color,
                size: 16.0,
                dot_class: "block w-3.5 h-3.5 rounded-full flex-shrink-0",
            }
            Tooltip {
                label: name.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "min-w-0 truncate",
                        "data-testid": "board-manager-remove-target",
                        ..tip,
                        {name.clone()}
                    }
                },
            }
            Pill {
                size: PillSize::Sm,
                class: "ml-auto bg-surface-control/60 text-fg-faint flex-shrink-0",
                Trans { {t!("{position} of {total}", position = position, total = total)} }
            }
        }
    }
}
