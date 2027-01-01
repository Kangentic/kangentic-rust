//! What the four sections of a column's page are made of.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::fields::setting_text::{SETTING_DESCRIPTION_CLASS, SETTING_LABEL_CLASS};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{INFO, IconData};

/// Two fields beside each other once the card is wide enough.
pub const SECTION_GRID_CLASS: &str = "grid grid-cols-1 @[720px]:grid-cols-2 gap-x-6 gap-y-3 pt-2";
/// For a field over the whole width of it.
pub const SECTION_FULL_SPAN: &str = "@[720px]:col-span-2";

/// One section: a card with its name on top.
#[component]
pub fn SectionCard(
    id: String,
    label: String,
    icon: IconData,
    /// What the section is for, as the tip of a button beside its name.
    info: Option<String>,
    /// At the right end of the header.
    actions: Option<Element>,
    children: Element,
    #[props(default)] class: String,
) -> Element {
    let info = info.filter(|info| !info.is_empty());
    let about = t!("About {label}", label = &label);
    let info_test_id = format!("board-manager-section-{id}-info");
    rsx! {
        section {
            "data-testid": "board-manager-section-{id}",
            // A container of its own, so the fields in it go by the card's width and not by the page's.
            class: "@container rounded-lg border border-edge/60 bg-surface-raised/40 px-4 py-3 {class}",
            header { class: "flex items-center gap-2 pb-1",
                Icon {
                    icon,
                    size: 15.0,
                    stroke_width: 1.75,
                    class: "text-fg-faint shrink-0",
                }
                span { class: "text-xs font-semibold uppercase tracking-wider text-fg-faint", {label} }
                if let Some(info) = info {
                    Tooltip {
                        label: info,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                "data-testid": info_test_id.clone(),
                                "aria-label": about.clone(),
                                class: "flex shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                                ..tip,
                                Icon { icon: INFO, size: 13.0 }
                            }
                        },
                    }
                }
                if let Some(actions) = actions {
                    div { class: "ml-auto flex items-center gap-2", {actions} }
                }
            }
            {children}
        }
    }
}

/// A field with its name, and at the right end of that line a hint. Two beside each other have their controls on
/// one line, whatever their descriptions take.
#[component]
pub fn SettingField(
    label: String,
    description: Option<String>,
    hint: Option<Element>,
    children: Element,
    #[props(default)] class: String,
) -> Element {
    let description = description.filter(|description| !description.is_empty());
    let control_class = if description.is_some() {
        "mt-auto pt-1.5"
    } else {
        "mt-1.5"
    };
    rsx! {
        div { class: "flex flex-col h-full {class}",
            div { class: "flex items-center justify-between gap-2",
                label { class: SETTING_LABEL_CLASS, {label} }
                {hint}
            }
            if let Some(description) = description {
                p { class: "{SETTING_DESCRIPTION_CLASS} mt-0.5", {description} }
            }
            div { class: control_class, {children} }
        }
    }
}

/// Why a section has no fields here.
#[component]
pub fn DisabledSectionNotice(reason: String) -> Element {
    rsx! {
        p { class: "{SETTING_DESCRIPTION_CLASS} pt-2 pb-1 max-w-2xl", {reason} }
    }
}

/// The name of a group of automations, with a line to the right edge.
#[component]
pub fn GroupHeading(label: String, children: Element) -> Element {
    rsx! {
        div { class: "flex items-center gap-3 pt-3 pb-1.5",
            span { class: "text-xs font-semibold text-fg-secondary", {label} }
            span { class: "h-px flex-1 bg-edge/60" }
            {children}
        }
    }
}
