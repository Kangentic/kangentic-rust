//! Every dialog of the backlog. It reads only what says which one is open, so the list is not drawn again for a
//! dialog, nor a dialog for the list.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{BacklogTaskCreateInput, BacklogTaskUpdateInput, ImportSource};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::screen::Life;

use crate::import::import_dialog::ImportDialog;
use crate::manage_labels::parts::skip_delete_confirm_patch;
use crate::new_backlog_task_dialog::{NewBacklogTaskDialog, deletes_one_message};
use crate::stores::use_backlog_stores;
use kangentic_ui_common::asking::{Host, use_lasting_callback};

#[component]
pub fn BacklogDialogs() -> Element {
    let stores = use_backlog_stores();
    let backlog = &stores.backlog;
    let show_new_dialog = use_store(backlog.store(), |state| state.show_new_dialog);
    let editing_item = use_store(backlog.store(), |state| state.editing_item.clone());
    let pending_delete_id = use_store(backlog.store(), |state| state.pending_delete_id.clone());
    let pending_bulk_delete = use_store(backlog.store(), |state| state.pending_bulk_delete);
    let import_source = use_store(backlog.store(), |state| state.import_source.clone());
    let selected_count = use_store(backlog.store(), |state| state.selected_ids.len());

    // A dialog calls these after it is gone, and after this component is.
    use_context_provider(|| Host(Life::default()));
    let created = backlog.clone();
    let oncreate =
        use_lasting_callback(move |input: BacklogTaskCreateInput| created.create_item(&input));
    let updated = backlog.clone();
    let onupdate =
        use_lasting_callback(move |input: BacklogTaskUpdateInput| updated.update_item(&input));
    let deleted = backlog.clone();
    let ondelete = use_lasting_callback(move |id: String| deleted.delete_item(&id));
    let closed = backlog.clone();
    let close_new = use_lasting_callback(move |()| {
        closed.set(|state| state.show_new_dialog = false);
    });
    let closed = backlog.clone();
    let close_edit = use_lasting_callback(move |()| {
        closed.set(|state| state.editing_item = None);
    });
    let closed = backlog.clone();
    let close_import = use_lasting_callback(move |()| {
        closed.set(|state| state.import_source = None);
    });
    let replaced = backlog.clone();
    let replace_source = use_lasting_callback(move |source: ImportSource| {
        replaced.set(|state| state.import_source = Some(source.into()));
    });

    let delete_one = pending_delete_id.map(|id| {
        let (confirmed, cancelled) = (stores.clone(), stores.backlog.clone());
        rsx! {
            ConfirmDialog {
                title: t!("Delete backlog task"),
                message: deletes_one_message(),
                confirm_label: t!("Delete", context: "button"),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: move |dont_ask_again| {
                    // The original waits for neither, and a failure of the core is reported there.
                    drop(confirmed.backlog.delete_item(&id));
                    if dont_ask_again {
                        drop(confirmed.configs.update_config(skip_delete_confirm_patch()));
                    }
                    confirmed.backlog.set(|state| state.pending_delete_id = None);
                },
                oncancel: move |()| {
                    cancelled.set(|state| state.pending_delete_id = None);
                },
            }
        }
    });
    let delete_many = pending_bulk_delete.then(|| {
        let (confirmed, cancelled) = (stores.clone(), stores.backlog.clone());
        let message = rsx! {
            p {
                {t!("{selectedCount, plural, one {This will permanently delete # backlog task.} other {This will permanently delete # backlog tasks.}}", selectedCount = selected_count)}
            }
            p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
        };
        rsx! {
            ConfirmDialog {
                title: t!("Delete {selectedCount, plural, one {# backlog task} other {# backlog tasks}}", selectedCount = selected_count),
                message,
                confirm_label: t!("Delete {selectedCount, plural, one {# item} other {# items}}", selectedCount = selected_count),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: move |dont_ask_again| {
                    let ids = confirmed.backlog.get().selected_ids.iter().cloned().collect();
                    drop(confirmed.backlog.bulk_delete(ids));
                    if dont_ask_again {
                        drop(confirmed.configs.update_config(skip_delete_confirm_patch()));
                    }
                    confirmed.backlog.set(|state| state.pending_bulk_delete = false);
                },
                oncancel: move |()| {
                    cancelled.set(|state| state.pending_bulk_delete = false);
                },
            }
        }
    });
    rsx! {
        if show_new_dialog {
            NewBacklogTaskDialog { onclose: close_new, oncreate }
        }
        if let Some(edit_task) = editing_item {
            NewBacklogTaskDialog {
                onclose: close_edit,
                oncreate,
                edit_task,
                onupdate,
                ondelete,
            }
        }
        {delete_one}
        {delete_many}
        // A list, so that the key counts: a source swapped for its moved folder opens as another dialog.
        for source in import_source {
            ImportDialog {
                key: "{source.id}",
                source: (*source).clone(),
                onclose: close_import,
                onsourcereplaced: replace_source,
            }
        }
    }
}
