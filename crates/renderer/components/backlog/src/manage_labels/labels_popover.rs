use dioxus::prelude::*;
use kangentic_i18n::{compare_text, t};
use kangentic_shared_domain::js;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::tasks::use_label_usage::use_label_usage;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{PLUS, TAGS};

use super::parts::{
    ColorButton, DeleteButton, GRAY, MenuButton, NameField, RenameButton, TintedPill,
    backlog_patch, skip_delete_confirm_patch, use_focus_later, use_renaming, use_ways_out,
};
use super::popover_shell::PopoverShell;
use crate::stores::{BacklogStores, use_backlog_stores};
use kangentic_ui_common::asking::{Show, go_on};

/// A label a dialog asks about before it is deleted.
#[derive(Debug, Clone, PartialEq)]
struct PendingDelete {
    name: String,
    count: u64,
}

/// What the menu changes.
#[derive(Clone)]
struct Labels {
    stores: BacklogStores,
    pending_delete: Signal<Option<PendingDelete>>,
}

impl Labels {
    fn set_color(&self, name: &str, color: String) {
        let configs = &self.stores.configs;
        let mut backlog = configs.get().config.backlog.clone();
        backlog.label_colors.insert(name.to_owned(), color);
        drop(configs.update_config(backlog_patch(&backlog)));
    }

    /// Its color goes with it. The original keeps the settings of before the rename, so what another change of the
    /// labels saved in the meantime is lost.
    fn rename(&self, old_name: String, new_name: String) {
        let labels = self.clone();
        drop(go_on(async move {
            let configs = &labels.stores.configs;
            let mut backlog = configs.get().config.backlog.clone();
            let renamed = labels
                .stores
                .backlog
                .rename_label(&old_name, &new_name)
                .await;
            // The core reports what it refused, and the original leaves it at that.
            if renamed.is_err() {
                return;
            }
            let colors = &mut backlog.label_colors;
            if let Some(color) = colors
                .get(&old_name)
                .filter(|color| !color.is_empty())
                .cloned()
            {
                colors.insert(new_name, color);
                colors.shift_remove(&old_name);
                drop(configs.update_config(backlog_patch(&backlog)));
            }
        }));
    }

    fn delete(&self, name: String) {
        let labels = self.clone();
        drop(go_on(async move {
            let configs = &labels.stores.configs;
            let mut backlog = configs.get().config.backlog.clone();
            let color = backlog.label_colors.shift_remove(&name);
            // The color goes first, or a label that is on nothing would still be listed for it.
            if color.is_some_and(|color| !color.is_empty())
                && configs
                    .update_config(backlog_patch(&backlog))
                    .await
                    .is_err()
            {
                return;
            }
            if labels.stores.backlog.delete_label(&name).await.is_ok() {
                labels.pending_delete.show(None);
            }
        }));
    }

    fn ask_to_delete(&self, name: String, count: u64) {
        if self.stores.configs.get().config.skip_delete_confirm {
            self.delete(name);
        } else {
            self.pending_delete
                .show(Some(PendingDelete { name, count }));
        }
    }
}

/// The toolbar button that opens the labels of the project.
#[component]
pub fn LabelsPopover(
    collapse: Option<ToolbarControlCollapse>,
    /// The button shows no label, so its tooltip does.
    #[props(default)]
    label_hidden: bool,
) -> Element {
    let stores = use_backlog_stores();
    let open = use_signal(|| false);
    let pending_delete = use_signal(|| None::<PendingDelete>);
    let adding = use_signal(|| false);
    let new_name = use_signal(String::new);
    let button = use_element_ref();
    let popover = use_element_ref();
    let usage = use_label_usage(
        stores.backlog.store(),
        stores.board.store(),
        stores.configs.store(),
    );
    let label_colors = use_store(stores.configs.store(), |state| {
        state.config.backlog.label_colors.clone()
    });
    use_ways_out(open, &button, &popover);

    let labels = Labels {
        stores,
        pending_delete,
    };
    let mut entries: Vec<(String, u64)> = usage.into_iter().collect();
    entries.sort_by(|(one, _), (other, _)| compare_text(one, other));
    let names: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
    let rows = entries.into_iter().map(|(name, count)| {
        let color = label_colors
            .get(&name)
            .map_or_else(|| GRAY.to_owned(), Clone::clone);
        let (key, recolored, renamed, deleted) =
            (name.clone(), name.clone(), name.clone(), name.clone());
        let (recolor, rename, delete) = (labels.clone(), labels.clone(), labels.clone());
        rsx! {
            LabelRow {
                key: "{key}",
                name,
                color,
                oncolorchange: move |color| recolor.set_color(&recolored, color),
                onrename: move |new_name| rename.rename(renamed.clone(), new_name),
                ondelete: move |()| delete.ask_to_delete(deleted.clone(), count),
            }
        }
    });
    let dialog = pending_delete().map(|PendingDelete { name, count }| {
        let message = if count > 0 {
            t!(
                "This will remove the label from {pendingDeleteLabelCount, plural, one {# item} other {# items}}.",
                pendingDeleteLabelCount = count
            )
        } else {
            t!("This label is not assigned to any items.")
        };
        let title = t!(
            "Delete label \"{pendingDeleteLabelName}\"",
            pendingDeleteLabelName = &name
        );
        let labels = labels.clone();
        rsx! {
            ConfirmDialog {
                title,
                message,
                confirm_label: t!("Delete", context: "button"),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: move |dont_ask_again| {
                    if dont_ask_again {
                        drop(labels.stores.configs.update_config(skip_delete_confirm_patch()));
                    }
                    labels.delete(name.clone());
                },
                oncancel: move |()| pending_delete.show(None),
            }
        }
    });
    let onadd = {
        let (labels, names) = (labels.clone(), names.clone());
        move |name: String| {
            if !names.contains(&name) {
                labels.set_color(&name, GRAY.to_owned());
            }
        }
    };
    rsx! {
        div { class: "relative shrink-0",
            MenuButton {
                open,
                button,
                label: t!("Labels", context: "toolbar button"),
                label_hidden,
                collapse,
                test_id: "manage-labels-btn",
                icon: rsx! {
                    Icon { icon: TAGS, size: 14.0, class: "shrink-0" }
                },
            }
            PopoverShell { open: open(), popover,
                div {
                    if names.is_empty() {
                        div { class: "text-center text-fg-faint py-6 px-3",
                            Icon { icon: TAGS, size: 28.0, stroke_width: 1.0, class: "mx-auto mb-2" }
                            p { class: "text-sm", {t!("No labels yet")} }
                            p { class: "text-xs mt-1", {t!("Add labels when creating tasks")} }
                        }
                    } else {
                        div { class: "space-y-0.5 p-2", {rows} }
                    }
                    // It stays in view while the labels scroll.
                    div {
                        class: "sticky bottom-0 bg-surface-raised border-t border-edge",
                        "data-testid": "labels-popover-footer",
                        AddLabel { adding, name: new_name, onadd }
                    }
                }
            }
            {dialog}
        }
    }
}

/// The button for a new label, or the field for its name. What is typed stays when the menu closes.
#[component]
fn AddLabel(
    mut adding: Signal<bool>,
    mut name: Signal<String>,
    onadd: EventHandler<String>,
) -> Element {
    let field = use_element_ref();
    let focus = use_focus_later(&field);
    let mut close = move || {
        name.set(String::new());
        adding.set(false);
    };
    // The trimmed name, when there is one.
    let add = move || {
        let trimmed = js::trim(&name.peek()).to_owned();
        let is_name = !trimmed.is_empty();
        if is_name {
            onadd.call(trimmed);
        }
        is_name
    };
    if !adding() {
        return rsx! {
            button {
                r#type: "button",
                onclick: move |_| {
                    adding.set(true);
                    focus.ask();
                },
                class: "flex items-center gap-1.5 w-full px-3 py-2 text-sm text-fg-muted hover:text-fg hover:bg-surface-hover/40 transition-colors",
                Icon { icon: PLUS, size: 14.0 }
                {t!("Add Label")}
            }
        };
    }
    rsx! {
        div { class: "flex items-center gap-2 px-3 py-1.5",
            input {
                onmounted: move |event| field.keep(&event),
                r#type: "text",
                value: name(),
                oninput: move |event| name.set(event.value()),
                onkeydown: move |event: KeyboardEvent| match event.key() {
                    Key::Enter if add() => close(),
                    Key::Escape => close(),
                    _ => {}
                },
                onfocusout: move |_| {
                    add();
                    close();
                },
                placeholder: t!("Label name"),
                class: "flex-1 bg-surface-control border border-edge-input rounded px-2 py-1 text-sm text-fg focus:outline-none focus:border-accent",
            }
        }
    }
}

#[component]
fn LabelRow(
    name: String,
    color: String,
    oncolorchange: EventHandler<String>,
    onrename: EventHandler<String>,
    ondelete: EventHandler<()>,
) -> Element {
    let renaming = use_renaming(onrename);
    rsx! {
        div {
            class: "flex items-center gap-2 h-9 px-1.5 rounded hover:bg-surface-hover/30",
            "data-testid": "label-row",
            ColorButton { color: color.clone(), onchange: oncolorchange,
                if renaming.is_editing() {
                    span {
                        class: "w-4 h-4 rounded-full border border-edge-input hover:border-fg-faint transition-colors block",
                        background_color: color,
                    }
                } else {
                    TintedPill { color, {name.clone()} }
                }
            }
            NameField { renaming: renaming.clone(), name: name.clone() }
            RenameButton { renaming, name }
            DeleteButton { label: t!("Delete label"), ondelete }
        }
    }
}
