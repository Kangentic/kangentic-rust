//! The question the Column Manager asks before it closes with changes that are not saved.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::list_keys::unique_keys;

use crate::manager_state::ManagerState;

fn name_of(column: Option<&Swimlane>) -> String {
    let name = column.map(|column| js::trim(&column.name));
    let name = name.filter(|name| !name.is_empty());
    name.map_or_else(|| t!("Untitled column"), str::to_owned)
}

/// Lists what would be lost.
#[component]
pub fn DiscardChanges(
    manager: Signal<ManagerState>,
    ondiscard: EventHandler<()>,
    onkeep: EventHandler<()>,
) -> Element {
    let manager = manager.read();
    let changed: Vec<String> = manager
        .dirty_ids()
        .into_iter()
        .map(|id| name_of(manager.drafts.get(id)))
        .collect();
    let automations = manager.automation_changes();
    let staged = manager.pending_delete_ids.iter();
    let staged: Vec<String> = staged
        .map(|id| name_of(manager.originals.get(id)))
        .collect();
    let (has_changed, has_staged) = (!changed.is_empty(), !staged.is_empty());
    let is_order_dirty = manager.is_order_dirty();
    let order = is_order_dirty.then(|| {
        if has_changed {
            t!("Column order changes will also be discarded.")
        } else {
            t!("Your column order changes will be discarded.")
        }
    });
    // They are in no column, so without this line a change of only a profile would show an empty question.
    let profiles = manager.are_profiles_dirty().then(|| {
        if has_changed || has_staged || is_order_dirty {
            t!("Board Profile changes will also be discarded.")
        } else {
            t!("Your Board Profile changes will be discarded.")
        }
    });
    rsx! {
        ConfirmDialog {
            title: t!("Discard unsaved changes?"),
            variant: ConfirmVariant::Warning,
            confirm_label: t!("Discard"),
            cancel_label: t!("Keep editing"),
            message: rsx! {
                div { class: "space-y-2.5",
                    if has_changed {
                        p { {t!("Closing now will discard unsaved changes in:")} }
                        Names { names: changed }
                    }
                    if !automations.is_empty() {
                        p { {t!("Automations changed on:")} }
                        Names { names: automations }
                    }
                    if has_staged {
                        p {
                            if has_changed {
                                {t!("These columns are staged for removal and will be kept:")}
                            } else {
                                {t!("These columns are staged for removal. Discarding keeps them:")}
                            }
                        }
                        Names { names: staged, test_id: "board-manager-staged-removals" }
                    }
                    if let Some(order) = order {
                        p { class: "text-fg-secondary", {order} }
                    }
                    if let Some(profiles) = profiles {
                        p { class: "text-fg-secondary", {profiles} }
                    }
                }
            },
            onconfirm: move |_| ondiscard.call(()),
            oncancel: onkeep,
        }
    }
}

#[component]
fn Names(names: Vec<String>, test_id: Option<&'static str>) -> Element {
    // Two columns can have one name.
    let keys = unique_keys(names.iter().map(String::as_str));
    rsx! {
        ul { class: "space-y-1", "data-testid": test_id,
            for (key , name) in keys.into_iter().zip(names) {
                li { key: "{key}", class: "flex items-baseline gap-2",
                    span { class: "text-fg-faint", "\u{2022}" }
                    span { class: "font-medium text-fg-secondary", {name} }
                }
            }
        }
    }
}
