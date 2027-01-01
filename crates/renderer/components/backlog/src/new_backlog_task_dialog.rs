//! The dialog for a new task of the backlog, and for a change of one.

pub mod attachments;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BacklogTask, BacklogTaskCreateInput, BacklogTaskCreateInputPendingAttachment,
    BacklogTaskUpdateInput, BacklogTaskUpdateInputPendingAttachment, Number,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::dialogs::attachment_chip_strip::{
    AttachmentChipItem, AttachmentChipStrip,
};
use kangentic_ui_common::dialogs::attachment_utils::is_image_media_type;
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::dialogs::dialog_footer_actions::DialogFooterActions;
use kangentic_ui_common::dialogs::dialog_maximize::{
    MaximizeToggleButton, maximized_dialog_layout,
};
use kangentic_ui_common::dialogs::priority_labels_row::PriorityLabelsRow;
use kangentic_ui_common::outside::{KeybindingOptions, Outside, use_outside};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref, use_escape};
use kangentic_ui_common::text::description_editor::DescriptionEditor;
use kangentic_ui_common::text::name_from_prompt_button::NameFromPromptButton;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{PENCIL, PLUS, TRASH_2, X};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::screen::{use_effect_after_children, use_effect_on};
use wasm_bindgen::JsCast;
use web_sys::HtmlFormElement;

use self::attachments::{Attachments, DisplayAttachment, use_attachments};
use crate::core_shell::CoreShell;
use crate::issue_links::external_issue_link::open_external_issue_link;
use crate::manage_labels::parts::skip_delete_confirm_patch;
use crate::stores::{BacklogStores, use_backlog_stores};
use crate::view::use_backlog_columns::{SourceMark, open_in_source_label};
use kangentic_ui_common::asking::{Show, go_on};

/// The maximized dialogs are kept by a task's id, and this one has no task.
const ENTITY_ID: &str = "new-backlog-task-dialog";

pub type SaveAnswer = Running<Result<Shared<BacklogTask>, CaughtError>>;

/// What the user has changed so far.
#[derive(Clone, Copy, PartialEq)]
struct Fields {
    title: Signal<String>,
    description: Signal<String>,
    priority: Signal<i64>,
    labels: Signal<Vec<String>>,
}

fn priority_of(task: &BacklogTask) -> i64 {
    task.priority.as_i64().unwrap_or_default()
}

fn use_fields(task: Option<&BacklogTask>) -> Fields {
    Fields {
        title: use_signal(|| task.map(|task| task.title.clone()).unwrap_or_default()),
        description: use_signal(|| {
            task.map(|task| task.description.clone())
                .unwrap_or_default()
        }),
        priority: use_signal(|| task.map(priority_of).unwrap_or_default()),
        labels: use_signal(|| task.map(|task| task.labels.clone()).unwrap_or_default()),
    }
}

impl Fields {
    fn trimmed_title(self) -> String {
        js::trim(&self.title.peek()).to_owned()
    }

    fn trimmed_description(self) -> String {
        js::trim(&self.description.peek()).to_owned()
    }

    /// Whether a save would change the task, or a new one has something in it.
    fn differ_from(self, task: Option<&BacklogTask>) -> bool {
        self.trimmed_title() != task.map_or("", |task| &task.title)
            || self.trimmed_description() != task.map_or("", |task| &task.description)
            || *self.priority.peek() != task.map(priority_of).unwrap_or_default()
            || *self.labels.peek() != *task.map_or(&[][..], |task| &task.labels)
    }
}

/// The dialog, for its handlers. A clone is the same one.
#[derive(Clone)]
struct Dialog {
    edit_task: Option<Shared<BacklogTask>>,
    fields: Fields,
    attachments: Attachments,
    submitting: Signal<bool>,
    deleting: Signal<bool>,
    confirm_discard: Signal<bool>,
    confirm_delete: Signal<bool>,
    outside: Rc<dyn Outside>,
    stores: BacklogStores,
    onclose: EventHandler<()>,
    oncreate: Callback<BacklogTaskCreateInput, SaveAnswer>,
    onupdate: Option<Callback<BacklogTaskUpdateInput, SaveAnswer>>,
    ondelete: Option<Callback<String, Running<Result<(), CaughtError>>>>,
}

impl Dialog {
    fn is_confirm_open(&self) -> bool {
        *self.confirm_discard.peek() || *self.confirm_delete.peek()
    }

    /// Whether the dialog may close. With changes that are not saved it asks first.
    fn may_close(&self) -> bool {
        if self.is_confirm_open() {
            return false;
        }
        // A saved file that has just loaded is no change of the user's.
        let has_new_files = {
            let attachments = self.attachments.shown.peek();
            attachments
                .iter()
                .any(|attachment| attachment.pending().is_some())
        };
        let is_dirty = has_new_files || self.fields.differ_from(self.edit_task.as_deref());
        if is_dirty {
            self.confirm_discard.show(true);
        }
        !is_dirty
    }

    fn save(&self) -> SaveAnswer {
        let title = self.fields.trimmed_title();
        let description = Some(self.fields.trimmed_description());
        let priority = Some(Number::from(*self.fields.priority.peek()));
        let labels = Some(self.fields.labels.peek().clone());
        let attachments = self.attachments.shown.peek();
        let pending = attachments.iter().filter_map(|attachment| {
            let file = attachment.pending()?;
            Some((&attachment.filename, &file.data, &attachment.media_type))
        });
        match (&self.edit_task, self.onupdate) {
            (Some(task), Some(onupdate)) => {
                let files = pending.map(|(filename, data, media_type)| {
                    BacklogTaskUpdateInputPendingAttachment {
                        filename: filename.clone(),
                        data: data.clone(),
                        media_type: media_type.clone(),
                    }
                });
                let files: Vec<_> = files.collect();
                onupdate.call(BacklogTaskUpdateInput {
                    id: task.id.clone(),
                    title: Some(title),
                    description,
                    priority,
                    labels,
                    pending_attachments: (!files.is_empty()).then_some(files),
                })
            }
            _ => {
                let files = pending.map(|(filename, data, media_type)| {
                    BacklogTaskCreateInputPendingAttachment {
                        filename: filename.clone(),
                        data: data.clone(),
                        media_type: media_type.clone(),
                    }
                });
                let files: Vec<_> = files.collect();
                self.oncreate.call(BacklogTaskCreateInput {
                    title,
                    description,
                    priority,
                    labels,
                    assignee: None,
                    item_type: None,
                    due_date: None,
                    external_id: None,
                    external_source: None,
                    external_url: None,
                    external_repository: None,
                    sync_status: None,
                    external_metadata: None,
                    pending_attachments: (!files.is_empty()).then_some(files),
                    issue_links: None,
                })
            }
        }
    }

    fn submit(&self) {
        // The confirms stand beside the form, so Enter in one of them would save over a delete.
        if self.is_confirm_open()
            || self.fields.trimmed_title().is_empty()
            || *self.submitting.peek()
        {
            return;
        }
        self.submitting.show(true);
        let this = self.clone();
        drop(go_on(async move {
            let saving = this.save();
            match saving.await {
                // The original's bug, kept: a save that ends after its dialog was closed closes the dialog
                // that is open by then.
                Ok(_) => this.onclose.call(()),
                // The dialog stays with all that is in it, for another try.
                Err(error) => this.tell(t!("Couldn't save backlog task"), &error),
            }
            this.submitting.show(false);
        }));
    }

    /// `is_quiet` is the user's "Don't ask again".
    fn delete(&self, is_quiet: bool) {
        let (Some(task), Some(ondelete)) = (self.edit_task.clone(), self.ondelete) else {
            return;
        };
        if *self.deleting.peek() {
            return;
        }
        self.deleting.show(true);
        let this = self.clone();
        drop(go_on(async move {
            let deleting = ondelete.call(task.id.clone());
            match deleting.await {
                Ok(()) => {
                    // Only now: after a delete that failed, the next one still has to ask.
                    if is_quiet {
                        drop(
                            this.stores
                                .configs
                                .update_config(skip_delete_confirm_patch()),
                        );
                    }
                    this.confirm_delete.show(false);
                    this.onclose.call(());
                }
                Err(error) => {
                    this.tell(t!("Couldn't delete backlog task"), &error);
                    this.deleting.show(false);
                }
            }
        }));
    }

    fn tell(&self, title: String, error: &CaughtError) {
        let fields = self.outside.failure_toast_fields(error, "");
        self.outside.add_toast(fields.into_toast(title));
    }
}

/// The dialog. `onclose`, `oncreate`, `onupdate` and `ondelete` have to come from [`use_lasting_callback`](kangentic_ui_common::asking::use_lasting_callback),
/// because a save calls them after the dialog is gone.
#[component]
pub fn NewBacklogTaskDialog(
    onclose: EventHandler<()>,
    oncreate: Callback<BacklogTaskCreateInput, SaveAnswer>,
    edit_task: Option<Shared<BacklogTask>>,
    onupdate: Option<Callback<BacklogTaskUpdateInput, SaveAnswer>>,
    /// Without it, a saved task has no button that deletes it.
    ondelete: Option<Callback<String, Running<Result<(), CaughtError>>>>,
) -> Element {
    let stores = use_backlog_stores();
    let dialog = Dialog {
        fields: use_fields(edit_task.as_deref()),
        attachments: use_attachments(),
        submitting: use_signal(|| false),
        deleting: use_signal(|| false),
        confirm_discard: use_signal(|| false),
        confirm_delete: use_signal(|| false),
        outside: use_outside(),
        stores: stores.clone(),
        edit_task: edit_task.clone(),
        onclose,
        oncreate,
        onupdate,
        ondelete,
    };
    let form = use_element_ref();
    let title_input = use_element_ref();
    let is_maximized = use_store(&stores.sessions, |state| {
        state.maximized_tasks.contains(ENTITY_ID)
    });
    let skip_delete_confirm = use_store(stores.configs.store(), |state| {
        state.config.skip_delete_confirm
    });

    let sessions = stores.sessions.clone();
    let toggle_maximized = use_callback(move |()| {
        sessions.set(|state| state.toggle_maximized(ENTITY_ID));
    });
    let guarded = dialog.clone();
    let may_close = use_callback(move |()| guarded.may_close());
    let submitted = dialog.clone();
    let submit = use_callback(move |()| submitted.submit());

    use_effect_after_children((), {
        let title_input = title_input.clone();
        move |()| {
            if let Some(input) = title_input.get() {
                page::focus(&input);
            }
        }
    });
    let options = KeybindingOptions {
        enabled: true,
        capture: true,
        on_document: false,
    };
    let maximize = use_callback(move |_: web_sys::Event| toggle_maximized.call(()));
    let outside = &dialog.outside;
    outside.use_keybinding("panel.maximize", options, maximize);
    let close = use_callback(move |_: web_sys::Event| {
        if may_close.call(()) {
            onclose.call(());
        }
    });
    outside.use_keybinding("panel.close", options, close);

    let preview = dialog.attachments.preview;
    let is_previewing = preview.read().is_some();
    use_escape(is_previewing, move |event| {
        event.stop_propagation();
        preview.show(None);
    });
    use_effect_on(edit_task.clone(), {
        let attachments = dialog.attachments.clone();
        move |task: &Option<Shared<BacklogTask>>| {
            if let Some(task) = task {
                attachments.load(task.id.clone());
            }
        }
    });

    let is_edit = edit_task.is_some();
    let submitting = *dialog.submitting.read();
    let has_no_title = js::trim(&dialog.fields.title.read()).is_empty();
    let layout = maximized_dialog_layout(is_maximized, "w-[840px] max-w-[90vw] h-[80vh]");
    let submitted_form = form.clone();
    let save = DialogSaveAction {
        onsave: use_callback(move |()| {
            let form = submitted_form
                .get()
                .and_then(|form| form.dyn_into::<HtmlFormElement>().ok());
            if let Some(form) = form {
                // It throws only for a button that is not the form's, and none is given.
                let _ = form.request_submit();
            }
        }),
        // The preview is no `BaseDialog`, so the key would save under it.
        disabled: submitting || has_no_title || is_previewing,
    };
    let icon = if is_edit { PENCIL } else { PLUS };
    let deleted = dialog.clone();
    let leading = (is_edit && ondelete.is_some()).then(|| {
        rsx! {
            button {
                r#type: "button",
                "data-testid": "delete-backlog-task-btn",
                onclick: move |_| {
                    if skip_delete_confirm {
                        deleted.delete(false);
                    } else {
                        deleted.confirm_delete.show(true);
                    }
                },
                class: "flex items-center gap-1.5 rounded px-3 py-1.5 text-xs text-fg-faint transition-colors hover:bg-danger/10 hover:text-danger",
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete", context: "button")}
            }
        }
    });
    let submit_label = if is_edit {
        t!("Save", context: "button")
    } else {
        t!("Create", context: "button")
    };
    rsx! {
        form {
            onmounted: move |event| form.keep(&event),
            onsubmit: move |event| {
                event.prevent_default();
                submit.call(());
            },
            BaseDialog {
                onclose,
                save,
                onheaderdoubleclick: toggle_maximized,
                oncloserequest: may_close,
                title: rsx! {
                    DialogTitle { edit_task: edit_task.clone() }
                },
                icon: rsx! {
                    Icon { icon, size: 14.0, class: "text-fg-muted" }
                },
                header_right: rsx! {
                    MaximizeToggleButton { is_maximized, ontoggle: toggle_maximized }
                },
                class: layout.dialog_class,
                backdrop_position_class: layout.backdrop_position_class,
                backdrop_class: layout.backdrop_class,
                content_radius_class: layout.content_radius_class,
                body_class: "flex-1 min-h-0 flex flex-col overflow-y-auto",
                close_hotkey_action_id: "panel.close",
                test_id: "new-backlog-task-dialog",
                footer: rsx! {
                    DialogFooterActions {
                        oncancel: onclose,
                        submit_label,
                        busy: submitting,
                        disabled: has_no_title,
                        submit_test_id: "create-backlog-task-btn",
                        leading,
                    }
                },
                {draw_body(&dialog, title_input)}
            }
        }
        {draw_confirms(&dialog)}
        {draw_preview(preview)}
    }
}

/// What the dialog is for, with the link to where the task came from.
#[component]
fn DialogTitle(edit_task: Option<Shared<BacklogTask>>) -> Element {
    let core = use_core();
    let heading = if edit_task.is_some() {
        t!("Edit Backlog Task")
    } else {
        t!("New Backlog Task")
    };
    let link = edit_task.and_then(|task| {
        let source = task
            .external_source
            .clone()
            .filter(|source| !source.is_empty());
        source.zip(task.external_url.clone().filter(|url| !url.is_empty()))
    });
    let link = link.map(|(source, url)| {
        let label = open_in_source_label(&source, &url);
        rsx! {
            Tooltip {
                label: label.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let (core, url) = (core.clone(), url.clone());
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| open_external_issue_link(&url, &CoreShell(&core)),
                            class: "flex-shrink-0 text-fg-faint hover:text-fg-secondary transition-colors",
                            "aria-label": label.clone(),
                            "data-testid": "backlog-task-external-link",
                            ..tip,
                            SourceMark { external_source: source.clone(), size: 13.0 }
                        }
                    }
                },
            }
        }
    });
    rsx! {
        span { class: "flex items-center gap-2 min-w-0",
            span { class: "flex-shrink-0", {heading} }
            {link}
        }
    }
}

/// The files. By itself, because each drawing copies the pictures, and the dialog draws again for each letter.
#[component]
fn Chips(
    shown: Signal<Vec<DisplayAttachment>>,
    onopen: EventHandler<String>,
    onremove: EventHandler<String>,
) -> Element {
    let shown = shown.read();
    let chips = shown.iter().map(|attachment| AttachmentChipItem {
        id: attachment.id.clone(),
        filename: attachment.filename.clone(),
        media_type: attachment.media_type.clone(),
        preview_url: Some(attachment.preview_url().to_owned()),
    });
    let chips: Vec<_> = chips.collect();
    rsx! {
        AttachmentChipStrip { attachments: chips, onopen, onremove }
    }
}

fn draw_body(dialog: &Dialog, title_input: ElementRef) -> Element {
    let mut is_drag_over = use_signal(|| false);
    let projects = &dialog.stores.projects;
    let mention_search_cwd = use_store(projects, |state| {
        state
            .current_project
            .as_ref()
            .map(|project| project.path.clone())
    });
    let Fields {
        mut title,
        mut description,
        mut priority,
        mut labels,
    } = dialog.fields;
    let [pasted, opened, removed, dropped] = std::array::from_fn(|_| dialog.attachments.clone());
    let meta = dialog.edit_task.as_ref().map(|task| {
        let clock = LocalTime::now();
        let created_ago = clock.format_relative_time(task.created_at.as_str());
        let updated_ago = clock.format_relative_time(task.updated_at.as_str());
        let assignee = task.assignee.clone().filter(|assignee| !assignee.is_empty());
        rsx! {
            div {
                class: "flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-faint",
                "data-testid": "backlog-task-meta",
                span {
                    {t!("Created {createdAgo}, updated {updatedAgo}", createdAgo = created_ago, updatedAgo = updated_ago)}
                }
                if let Some(assignee) = assignee {
                    span { "@" "{assignee}" }
                }
            }
        }
    });
    rsx! {
        div {
            class: "space-y-3 relative flex flex-col flex-1",
            ondragover: move |event| {
                event.prevent_default();
                page::stop(&event);
                if !*is_drag_over.peek() {
                    is_drag_over.set(true);
                }
            },
            ondragleave: move |event| {
                event.prevent_default();
                page::stop(&event);
                is_drag_over.set(false);
            },
            ondrop: move |event| {
                event.prevent_default();
                page::stop(&event);
                is_drag_over.set(false);
                dropped.drop_files(&event);
            },
            div { class: "flex items-center gap-2",
                input {
                    onmounted: move |event| title_input.keep(&event),
                    r#type: "text",
                    value: "{title}",
                    oninput: move |event| title.set(event.value()),
                    placeholder: t!("Task title"),
                    class: "flex-1 min-w-0 bg-surface-control border border-edge-input rounded px-3 py-2 text-sm text-fg placeholder-fg-faint focus:outline-none focus:border-accent",
                    "data-testid": "backlog-task-title",
                }
                NameFromPromptButton {
                    description: description(),
                    ontitle: move |suggested| title.set(suggested),
                }
            }
            DescriptionEditor {
                value: description(),
                onchange: move |text| description.set(text),
                onpaste: move |event| pasted.paste(&event),
                test_id: "backlog-task-description",
                mention_search_cwd,
                class: "flex-1",
            }
            Chips {
                shown: dialog.attachments.shown,
                onopen: move |id: String| opened.open(&id),
                onremove: move |id| removed.remove(id),
            }
            PriorityLabelsRow {
                priority: priority(),
                onprioritychange: move |level| priority.set(level),
                labels: labels(),
                onlabelschange: move |names| labels.set(names),
                test_id_prefix: "backlog-task-",
            }
            {meta}
            if is_drag_over() {
                div { class: "absolute inset-0 bg-accent/10 border-2 border-dashed border-accent rounded-lg flex items-center justify-center z-10 pointer-events-none",
                    span { class: "text-sm text-accent-fg font-medium", {t!("Drop files here")} }
                }
            }
        }
    }
}

fn draw_confirms(dialog: &Dialog) -> Element {
    let (confirm_discard, confirm_delete) = (dialog.confirm_discard, dialog.confirm_delete);
    let onclose = dialog.onclose;
    let discarding = if dialog.edit_task.is_some() {
        t!("Closing now will discard your unsaved edits to this backlog task.")
    } else {
        t!("Closing now will discard this new backlog task and its unsaved changes.")
    };
    let deleted = dialog.clone();
    rsx! {
        if confirm_discard() {
            ConfirmDialog {
                title: t!("Discard unsaved changes?"),
                variant: ConfirmVariant::Warning,
                confirm_label: t!("Discard"),
                cancel_label: t!("Keep editing"),
                message: discarding,
                onconfirm: move |_| {
                    confirm_discard.show(false);
                    onclose.call(());
                },
                oncancel: move |()| confirm_discard.show(false),
            }
        }
        if confirm_delete() {
            ConfirmDialog {
                title: t!("Delete backlog task"),
                message: deletes_one_message(),
                confirm_label: t!("Delete", context: "button"),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: move |is_quiet| deleted.delete(is_quiet),
                oncancel: move |()| confirm_delete.show(false),
            }
        }
    }
}

/// What a confirm for one task says.
pub(crate) fn deletes_one_message() -> Element {
    rsx! {
        p { {t!("This will permanently delete the backlog task.")} }
        p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
    }
}

/// The picture over the whole window.
fn draw_preview(preview: Signal<Option<DisplayAttachment>>) -> Element {
    let shown = preview.read();
    let Some(attachment) = shown
        .as_ref()
        .filter(|shown| is_image_media_type(&shown.media_type))
    else {
        return rsx! {};
    };
    rsx! {
        div {
            "data-testid": "attachment-preview-overlay",
            class: "fixed inset-0 bg-black/80 flex flex-col items-center justify-center z-[60]",
            onclick: move |_| preview.show(None),
            button {
                class: "absolute top-4 right-4 p-2 text-fg-muted hover:text-fg-secondary transition-colors",
                onclick: move |_| preview.show(None),
                Icon { icon: X, size: 24.0 }
            }
            img {
                src: attachment.preview_url(),
                alt: attachment.filename.clone(),
                class: "max-w-[90vw] max-h-[85vh] object-contain",
                onclick: move |event| page::stop(&event),
            }
            p { class: "mt-2 text-sm text-fg-muted", {attachment.filename.clone()} }
        }
    }
}
