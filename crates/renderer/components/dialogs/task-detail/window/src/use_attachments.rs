//! The files of a task: `useAttachments.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::{LocalBoxFuture, join_all};
use js_sys::Uint8Array;
use kangentic_artifact_viewer::bridge::messages::attachments;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AttachmentsAddInput, TaskAttachment};
use kangentic_ui_common::dialogs::attachment_utils::{
    MAX_ATTACHMENT_BYTES, is_image_media_type, media_type_extension, open_attachment_with_toast,
    pasted_attachment_prefix, reserve_next_pasted_index, resolve_media_type,
};
use kangentic_ui_common::dialogs::image_compress::compress_clipboard_image;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_common::page::{self, WebEvent, use_document_capture};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_hooks::read_as_data_url::read_as_data_url;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::app::{TaskDetailApp, use_task_detail_app};
use crate::task_detail_host::{TaskDetailActions, use_task_detail_host};

/// The size of a file is a `f64` in the browser.
#[expect(clippy::cast_precision_loss, reason = "10 MB is exact")]
const MAX_BYTES: f64 = MAX_ATTACHMENT_BYTES as f64;

/// A file of the task, with its picture when it is one.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachmentWithPreview {
    pub file: TaskAttachment,
    pub preview_url: Option<String>,
}

/// The picture that covers the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewAttachment {
    pub url: String,
    pub filename: String,
}

/// A file the person pasted, dropped or picked, before it is one of the task's.
pub struct LocalFile {
    pub name: String,
    /// What the browser calls its type. Often empty.
    pub browser_type: String,
    pub size: f64,
    /// Reads it. The failure is only for the log.
    pub bytes: Box<dyn FnOnce() -> LocalBoxFuture<'static, Result<Vec<u8>, String>>>,
}

/// A file from the clipboard.
pub struct PastedFile {
    pub name: String,
    pub browser_type: String,
    /// The file to attach: a big picture comes out smaller.
    pub made_smaller: LocalBoxFuture<'static, LocalFile>,
}

impl From<web_sys::File> for LocalFile {
    fn from(file: web_sys::File) -> Self {
        Self {
            name: file.name(),
            browser_type: file.type_(),
            size: file.size(),
            bytes: Box::new(move || {
                Box::pin(async move {
                    let bytes = JsFuture::from(file.array_buffer()).await;
                    let bytes = bytes.map_err(|error| format!("{error:?}"))?;
                    Ok(Uint8Array::new(&bytes).to_vec())
                })
            }),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Shown {
    saved: Rc<Vec<AttachmentWithPreview>>,
    preview: Option<PreviewAttachment>,
    is_drag_over: bool,
}

/// The files, and what the person can do with them. A clone is the same one.
#[derive(Clone)]
pub struct AttachmentsState {
    app: TaskDetailApp,
    actions: Rc<dyn TaskDetailActions>,
    outside: Rc<dyn Outside>,
    task_id: String,
    shown: Live<Shown>,
    /// The highest number given to a pasted file, by the start of its name. Its file may not be saved yet.
    issued: Rc<RefCell<HashMap<&'static str, u64>>>,
}

impl PartialEq for AttachmentsState {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.issued, &other.issued) && self.task_id == other.task_id
    }
}

/// The files of a task. The component is drawn again when they change.
#[must_use]
pub fn use_attachments(task_id: &str) -> AttachmentsState {
    let state = AttachmentsState {
        app: use_task_detail_app(),
        actions: use_task_detail_host().actions,
        outside: use_outside(),
        task_id: task_id.to_owned(),
        shown: use_hook(Live::default),
        issued: use_hook(Rc::default),
    };
    let shows_preview = use_live(&state.shown).preview.is_some();
    use_effect_on(task_id.to_owned(), {
        let state = state.clone();
        move |_| {
            let life = Life::default();
            state.load(life.clone());
            life.end_on_drop()
        }
    });
    use_document_capture(shows_preview, "keydown", {
        let state = state.clone();
        move |event| {
            if page::is_key(&event, "Escape") {
                event.stop_propagation();
                state.close_preview();
            }
        }
    });
    state
}

impl AttachmentsState {
    #[must_use]
    pub fn saved(&self) -> Rc<Vec<AttachmentWithPreview>> {
        self.shown.get().0.saved.clone()
    }

    /// The files for a component of their own, which is drawn again when they change.
    pub(crate) fn use_saved(&self) -> Rc<Vec<AttachmentWithPreview>> {
        use_store(&self.shown, |shown| Rc::clone(&shown.0.saved))
    }

    #[must_use]
    pub fn preview(&self) -> Option<PreviewAttachment> {
        self.shown.get().0.preview.clone()
    }

    /// Whether a picture covers the window now, also before that is drawn.
    #[must_use]
    pub fn is_preview_open(&self) -> bool {
        self.shown.get().0.preview.is_some()
    }

    #[must_use]
    pub fn is_drag_over(&self) -> bool {
        self.shown.get().0.is_drag_over
    }

    fn load(&self, life: Life) {
        let this = self.clone();
        let task_id = self.task_id.clone();
        drop(self.app.start(async move {
            // A task whose files cannot be listed shows none, as in the original.
            let Ok(list) = this.app.ask(attachments::List { task_id }).await else {
                return;
            };
            if life.is_over() {
                return;
            }
            let saved = join_all(list.into_iter().map(|file| this.with_preview(file))).await;
            if !life.is_over() {
                this.shown.set(|shown| shown.0.saved = Rc::new(saved));
            }
        }));
    }

    async fn with_preview(&self, file: TaskAttachment) -> AttachmentWithPreview {
        let is_image = is_image_media_type(&file.media_type);
        self.with_preview_if(is_image, file).await
    }

    /// A picture that cannot be read stays a file without one.
    async fn with_preview_if(&self, is_image: bool, file: TaskAttachment) -> AttachmentWithPreview {
        let id = file.id.clone();
        let preview_url = if is_image {
            self.app.ask(attachments::GetDataUrl { id }).await.ok()
        } else {
            None
        };
        AttachmentWithPreview { file, preview_url }
    }

    fn warn(&self, title: String, message: String) {
        let toast = NewToast::timed(ToastVariant::Warning, title, message);
        self.app.window.add_toast(toast);
    }

    fn warn_of_failure(&self, title: String, error: &CaughtError) {
        let fields = ipc_failure_toast_fields(error);
        self.app.window.add_toast(NewToast {
            reported: fields.reported,
            ..NewToast::timed(ToastVariant::Warning, title, fields.message)
        });
    }

    /// Adds a file to the task, under its own name or under `filename`.
    ///
    /// It goes to the task the window showed when it was picked. When the window shows another task by the time it
    /// is saved, it still comes up in that one's list, as in the original.
    pub fn add_file(&self, file: LocalFile, filename: Option<String>) -> Running<()> {
        let this = self.clone();
        self.app
            .start(async move { this.add(file, filename).await })
    }

    async fn add(&self, file: LocalFile, filename: Option<String>) {
        if file.size > MAX_BYTES {
            self.warn(
                t!("File too large"),
                t!(
                    "\"{fileName}\" is over the 10 MB limit.",
                    fileName = file.name
                ),
            );
            return;
        }
        let media_type = resolve_media_type(&file.name, &file.browser_type);
        let filename = filename.filter(|name| !name.is_empty());
        let filename = filename.unwrap_or_else(|| file.name.clone());
        let bytes = match (file.bytes)().await {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::error!("Failed to read attachment: {error}");
                self.warn(
                    t!("Couldn't attach file"),
                    t!("\"{fileName}\" could not be read.", fileName = file.name),
                );
                return;
            }
        };
        let data_url = read_as_data_url(&bytes, &file.browser_type);
        // What stands between the first two commas, as in the original.
        let data = data_url.split(',').nth(1).unwrap_or_default().to_owned();
        let input = AttachmentsAddInput {
            task_id: self.task_id.clone(),
            filename: filename.clone(),
            data,
            media_type: media_type.clone(),
        };
        match self.app.ask(attachments::Add { input }).await {
            Ok(added) => {
                let added = self
                    .with_preview_if(is_image_media_type(&media_type), added)
                    .await;
                self.shown
                    .set(|shown| Rc::make_mut(&mut shown.0.saved).push(added));
                self.actions.update_attachment_count(&self.task_id, 1);
            }
            Err(error) => {
                tracing::error!("Failed to add attachment: {}", error.message);
                self.warn_of_failure(
                    t!("Couldn't add \"{filename}\"", filename = filename),
                    &error,
                );
            }
        }
    }

    pub fn remove(&self, id: &str) -> Running<()> {
        let (this, id) = (self.clone(), id.to_owned());
        self.app.start(async move {
            match this.app.ask(attachments::Remove { id: id.clone() }).await {
                Ok(()) => {
                    this.shown.set(|shown| {
                        Rc::make_mut(&mut shown.0.saved)
                            .retain(|attachment| attachment.file.id != id);
                    });
                    this.actions.update_attachment_count(&this.task_id, -1);
                }
                Err(error) => {
                    tracing::error!("Failed to remove attachment: {}", error.message);
                    this.warn_of_failure(t!("Couldn't remove attachment"), &error);
                }
            }
        })
    }

    /// Adds files from the clipboard. Each gets the next number for its kind at once, before any is saved.
    pub fn add_pasted(&self, files: impl IntoIterator<Item = PastedFile>) {
        for file in files {
            let media_type = resolve_media_type(&file.name, &file.browser_type);
            let prefix = pasted_attachment_prefix(&media_type);
            let own_extension = file
                .name
                .rfind('.')
                .map(|start| file.name[start..].to_owned());
            let fallback_extension = media_type_extension(&media_type)
                .map(str::to_owned)
                .or(own_extension)
                .unwrap_or_else(|| ".bin".to_owned());
            let saved = self.saved();
            let names: Vec<&str> = saved
                .iter()
                .map(|saved| saved.file.filename.as_str())
                .collect();
            let highest = self.issued.borrow().get(prefix).copied().unwrap_or(0);
            let index = reserve_next_pasted_index(prefix, &names, highest);
            self.issued.borrow_mut().insert(prefix, index);
            let this = self.clone();
            drop(self.app.start(async move {
                let file = file.made_smaller.await;
                let media_type = resolve_media_type(&file.name, &file.browser_type);
                let extension = media_type_extension(&media_type).unwrap_or(&fallback_extension);
                let filename = format!("{prefix}{index}{extension}");
                this.add(file, Some(filename)).await;
            }));
        }
    }

    /// For `onpaste`. Text goes where it always goes.
    pub fn paste(&self, event: &ClipboardEvent) {
        let web = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok());
        let Some(items) = web
            .and_then(|event| event.clipboard_data())
            .map(|data| data.items())
        else {
            return;
        };
        let items = (0..items.length()).filter_map(|index| items.get(index));
        let files = items
            .filter(|item| item.kind() == "file")
            .filter_map(|item| item.get_as_file().ok().flatten());
        let files: Vec<PastedFile> = files
            .map(|file| {
                let outside = Rc::clone(&self.outside);
                PastedFile {
                    name: file.name(),
                    browser_type: file.type_(),
                    made_smaller: Box::pin(async move {
                        compress_clipboard_image(&*outside, file).await.file.into()
                    }),
                }
            })
            .collect();
        if !files.is_empty() {
            event.prevent_default();
        }
        self.add_pasted(files);
    }

    fn set_drag_over(&self, event: &DragEvent, is_over: bool) {
        event.prevent_default();
        page::stop(event);
        self.shown.set(|shown| shown.0.is_drag_over = is_over);
    }

    /// For `ondragover`.
    pub fn drag_over(&self, event: &DragEvent) {
        self.set_drag_over(event, true);
    }

    /// For `ondragleave`.
    pub fn drag_leave(&self, event: &DragEvent) {
        self.set_drag_over(event, false);
    }

    /// For `ondrop`.
    pub fn drop_files(&self, event: &DragEvent) {
        self.set_drag_over(event, false);
        let web = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::DragEvent>().ok());
        let Some(files) = web.and_then(|event| event.data_transfer()?.files()) else {
            return;
        };
        for file in (0..files.length()).filter_map(|index| files.get(index)) {
            drop(self.add_file(file.into(), None));
        }
    }

    /// Covers the window with the picture. Anything else does nothing.
    pub fn open_preview(&self, attachment: &AttachmentWithPreview) {
        let url = attachment.preview_url.clone().filter(|url| !url.is_empty());
        let Some(url) = url.filter(|_| is_image_media_type(&attachment.file.media_type)) else {
            return;
        };
        let filename = attachment.file.filename.clone();
        self.shown
            .set(|shown| shown.0.preview = Some(PreviewAttachment { url, filename }));
    }

    pub fn close_preview(&self) {
        self.shown.set(|shown| shown.0.preview = None);
    }

    /// Opens the file in its own program.
    pub fn open_external(&self, attachment: &AttachmentWithPreview) -> Running<()> {
        let opening = self.app.ask(attachments::Open {
            id: attachment.file.id.clone(),
        });
        let (outside, filename) = (Rc::clone(&self.outside), attachment.file.filename.clone());
        self.app
            .start(async move { open_attachment_with_toast(&*outside, &filename, opening).await })
    }
}
