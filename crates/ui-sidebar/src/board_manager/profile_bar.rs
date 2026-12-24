use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::BoardProfile;
use kangentic_ui_common::Tooltip;
use kangentic_ui_helpers_text::tooltip::tip_label;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{COPY, IconData, PENCIL, PLUS, TRASH_2};

use crate::app::{SelectField, use_sidebar_app};

const ACTION_CLASS: &str = "flex-1 flex items-center justify-center rounded text-fg-muted disabled:opacity-40 disabled:cursor-default enabled:hover:text-fg enabled:hover:bg-surface-hover/60 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-fg-faint focus-visible:-outline-offset-2";
const DELETE_CLASS: &str = "flex-1 flex items-center justify-center rounded text-fg-muted disabled:opacity-40 disabled:cursor-default enabled:hover:text-fg enabled:hover:bg-surface-hover/60 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-fg-faint focus-visible:-outline-offset-2 enabled:hover:text-red-400 enabled:hover:bg-red-500/10";

/// Picks the board profile the column manager shows, and changes the list of them. It is off until the board's own
/// have come, because a save writes the whole list.
#[component]
pub fn ProfileBar(
    profiles: Vec<BoardProfile>,
    active_profile_id: Option<String>,
    disabled: bool,
    onselect: EventHandler<Option<String>>,
    onnew: EventHandler<()>,
    onduplicate: EventHandler<()>,
    onrename: EventHandler<()>,
    ondelete: EventHandler<()>,
) -> Element {
    let app = use_sidebar_app();
    let reason = t!("Profiles haven't loaded yet");
    let off_label = tip_label(disabled, Some(&reason), None).to_owned();
    let has_active = active_profile_id.is_some();
    let chosen = active_profile_id.unwrap_or_default();
    let draw_select = move |tip: Vec<Attribute>| {
        let mut attributes = vec![Attribute::new(
            "data-testid",
            "board-manager-profile-select",
            None,
            false,
        )];
        attributes.extend(tip);
        app.elsewhere.select(SelectField {
            disabled,
            onchange: EventHandler::new(move |id: String| onselect.call(Some(id).filter(|id| !id.is_empty()))),
            class: "appearance-none w-full bg-transparent enabled:hover:bg-surface-hover/60 border border-edge/40 rounded pl-2 pr-8 py-1.5 text-sm text-fg focus:outline-none focus:border-accent transition-colors disabled:cursor-default",
            wrapper_class: "relative",
            chevron_size: 14.0,
            chevron_class: "right-2",
            attributes,
            options: rsx! {
                option { value: "", selected: chosen.is_empty(), {t!("Default", context: "board profile")} }
                for profile in &profiles {
                    option {
                        key: "{profile.id}",
                        value: profile.id.clone(),
                        selected: profile.id == chosen,
                        {profile.name.clone()}
                    }
                }
            },
        })
    };
    rsx! {
        div {
            class: "flex-shrink-0 border-b border-edge/50 px-2 pt-3 pb-2",
            "data-testid": "board-manager-profile-bar",
            div { class: "px-2 pb-1.5 text-[11px] uppercase tracking-wide text-fg-faint", {t!("Profile")} }
            div { class: "px-1",
                Tooltip { label: off_label.clone(), draw: draw_select }
            }
            div { class: "px-1 pt-1",
                if has_active {
                    div { class: "flex items-stretch h-8 rounded border border-edge/40 divide-x divide-edge/40 overflow-hidden",
                        ProfileAction {
                            name: t!("New profile"),
                            icon: PLUS,
                            disabled,
                            onclick: onnew,
                            test_id: "board-manager-profile-new",
                        }
                        ProfileAction {
                            name: t!("Duplicate this profile"),
                            icon: COPY,
                            disabled,
                            onclick: onduplicate,
                            test_id: "board-manager-profile-duplicate",
                        }
                        ProfileAction {
                            name: t!("Rename this profile"),
                            icon: PENCIL,
                            disabled,
                            onclick: onrename,
                            test_id: "board-manager-profile-rename",
                        }
                        ProfileAction {
                            name: t!("Delete this profile"),
                            icon: TRASH_2,
                            disabled,
                            onclick: ondelete,
                            class: DELETE_CLASS,
                            test_id: "board-manager-profile-delete",
                        }
                    }
                } else {
                    Tooltip {
                        label: off_label,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| onnew.call(()),
                                disabled,
                                "data-testid": "board-manager-profile-new",
                                class: "flex items-center gap-2 w-full h-8 px-2 rounded border border-dashed border-edge/70 text-xs text-fg-faint enabled:hover:text-fg-secondary enabled:hover:border-edge enabled:hover:bg-surface-hover/40 transition-colors disabled:opacity-40 disabled:cursor-default",
                                ..tip,
                                Icon { icon: PLUS, size: 13.0, class: "flex-shrink-0" }
                                {t!("New profile")}
                            }
                        },
                    }
                }
            }
        }
    }
}

/// One of the four buttons in a row.
#[component]
fn ProfileAction(
    name: String,
    icon: IconData,
    disabled: bool,
    onclick: EventHandler<()>,
    #[props(default = ACTION_CLASS)] class: &'static str,
    test_id: &'static str,
) -> Element {
    let reason = t!("Profiles haven't loaded yet");
    rsx! {
        Tooltip {
            label: tip_label(disabled, Some(&reason), Some(&name)),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onclick.call(()),
                    disabled,
                    class,
                    "aria-label": name.clone(),
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0 }
                }
            },
        }
    }
}
