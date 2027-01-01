//! The files of a backlog task while its dialog is open: the ones it has, and the ones a save adds.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::Uint8Array;
use kangentic_i18n::t;
use kangentic_shared_types::BacklogAttachment;
use kangentic_ui_common::dialogs::attachment_utils::{
    MAX_ATTACHMENT_BYTES, is_image_media_type, media_type_extension, open_attachment_with_toast,
    pasted_attachment_prefix, reserve_next_pasted_index, resolve_media_type,
};
use kangentic_ui_common::dialogs::image_compress::compress_clipboard_image;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_common::page::WebEvent;
use kangentic_ui_hooks::format::read_as_data_url::read_as_data_url;
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores_board::screen::Life;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, Url};

use crate::messages::{
    GetBacklogAttachmentDataUrl, ListBacklogAttachments, OpenBacklogAttachment,
    RemoveBacklogAttachment,
};
use kangentic_ui_common::asking::{Show, ask, go_on, use_life};

/// The address a picture shows a file from. The browser forgets the file when this is dropped.
struct ObjectUrl(String);

impl Drop for ObjectUrl {
    fn drop(&mut self) {
        // Fails only without a browser, where there is no address either.
        let _ = Url::revoke_object_url(&self.0);
    }
}

/// A file that is not saved yet.
pub struct PendingFile {
    /// In base64.
    pub data: String,
    preview_url: ObjectUrl,
}

#[derive(Clone)]
enum Source {
    /// The core has it. A picture has a `data:` URL to show it with, and any other file an empty text.
    Saved {
        preview_url: String,
    },
    Pending(Rc<PendingFile>),
}

#[derive(Clone)]
pub struct DisplayAttachment {
    pub id: String,
    pub filename: String,
    pub media_type: String,
    source: Source,
}

impl DisplayAttachment {
    pub fn preview_url(&self) -> &str {
        match &self.source {
            Source::Saved { preview_url } => preview_url,
            Source::Pending(file) => &file.preview_url.0,
        }
    }

    /// What a save has to send. `None` for a file that is saved.
    pub fn pending(&self) -> Option<&PendingFile> {
        match &self.source {
            Source::Saved { .. } => None,
            Source::Pending(file) => Some(file),
        }
    }
}

/// The files, and what can be done with them. A clone is the same ones.
#[derive(Clone)]
pub struct Attachments {
    pub shown: Signal<Vec<DisplayAttachment>>,
    /// The picture that covers the window.
    pub preview: Signal<Option<DisplayAttachment>>,
    core: Core,
    outside: Rc<dyn Outside>,
    life: Life,
    next_id: Rc<Cell<u32>>,
    /// The highest number a pasted file got so far, for each start of a name. It never goes down.
    issued: Rc<RefCell<HashMap<&'static str, u64>>>,
    /// Which read of the saved files counts. A later one makes an earlier one stop.
    newest_load: Rc<Cell<u32>>,
}

pub fn use_attachments() -> Attachments {
    let shown = use_signal(Vec::new);
    let preview = use_signal(|| None);
    let (core, outside, life) = (use_core(), use_outside(), use_life());
    use_hook(|| Attachments {
        shown,
        preview,
        core,
        outside,
        life,
        next_id: Rc::default(),
        issued: Rc::default(),
        newest_load: Rc::default(),
    })
}

fn warning(title: String, message: String) -> TimedToastInput {
    TimedToastInput {
        title,
        message: Some(message),
        variant: ToastVariant::Warning,
        reported: None,
    }
}

/// The file in base64, as `FileReader` and a cut after the first comma give it.
async fn read_base64(file: &File) -> Result<String, wasm_bindgen::JsValue> {
    let bytes = JsFuture::from(file.array_buffer()).await?;
    let data_url = read_as_data_url(&Uint8Array::new(&bytes).to_vec(), &file.type_());
    Ok(data_url.split(',').nth(1).unwrap_or_default().to_owned())
}

impl Attachments {
    fn change(&self, change: impl FnOnce(&mut Vec<DisplayAttachment>)) {
        if !self.life.is_over() {
            let mut attachments = self.shown.peek().clone();
            change(&mut attachments);
            self.shown.show(attachments);
        }
    }

    /// Reads the saved files of a task and puts them before the others.
    pub fn load(&self, task_id: String) {
        let load = self.newest_load.get() + 1;
        self.newest_load.set(load);
        let this = self.clone();
        drop(go_on(async move {
            let is_over = || this.life.is_over() || this.newest_load.get() != load;
            let asked = ListBacklogAttachments {
                backlog_task_id: task_id,
            };
            let saved = match ask(&this.core, asked).await {
                Ok(saved) => saved,
                Err(error) => {
                    // The core reports it, and the dialog stays without them.
                    tracing::error!(error = error.message, "the attachments did not load");
                    return;
                }
            };
            let mut loaded = Vec::new();
            for attachment in saved {
                if is_over() {
                    return;
                }
                if let Some(attachment) = this.read_saved(attachment).await {
                    loaded.push(attachment);
                }
            }
            if !is_over() {
                this.change(|attachments| {
                    attachments.splice(0..0, loaded);
                });
            }
        }));
    }

    /// The file with its picture, or nothing when the picture does not load.
    async fn read_saved(&self, attachment: BacklogAttachment) -> Option<DisplayAttachment> {
        let BacklogAttachment {
            id,
            filename,
            media_type,
            ..
        } = attachment;
        let preview_url = if is_image_media_type(&media_type) {
            let asked = GetBacklogAttachmentDataUrl { id: id.clone() };
            match ask(&self.core, asked).await {
                Ok(url) => url,
                Err(error) => {
                    tracing::error!(
                        error = error.message,
                        "the preview of an attachment did not load"
                    );
                    return None;
                }
            }
        } else {
            String::new()
        };
        Some(DisplayAttachment {
            id,
            filename,
            media_type,
            source: Source::Saved { preview_url },
        })
    }

    /// Adds a file that the save sends. `filename` takes the place of its own name.
    async fn add(&self, file: File, filename: Option<String>) {
        let file_name = file.name();
        #[expect(clippy::cast_precision_loss, reason = "ten million fits a double")]
        if file.size() > MAX_ATTACHMENT_BYTES as f64 {
            self.outside.add_toast(warning(
                t!("File too large"),
                t!(
                    "\"{fileName}\" is over the 10 MB limit.",
                    fileName = file_name
                ),
            ));
            return;
        }
        let media_type = resolve_media_type(&file_name, &file.type_());
        let read = match read_base64(&file).await {
            Ok(data) => Url::create_object_url_with_blob(&file).map(|url| (data, url)),
            Err(error) => Err(error),
        };
        let (data, url) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::error!(?error, "an attachment could not be read");
                self.outside.add_toast(warning(
                    t!("Couldn't attach file"),
                    t!("\"{fileName}\" could not be read.", fileName = file_name),
                ));
                return;
            }
        };
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let attachment = DisplayAttachment {
            id: format!("pending-{id}"),
            filename: filename.unwrap_or(file_name),
            media_type,
            source: Source::Pending(Rc::new(PendingFile {
                data,
                preview_url: ObjectUrl(url),
            })),
        };
        self.change(|attachments| attachments.push(attachment));
    }

    fn find(&self, id: &str) -> Option<DisplayAttachment> {
        let attachments = self.shown.peek();
        attachments
            .iter()
            .find(|attachment| attachment.id == id)
            .cloned()
    }

    /// Takes a file away. A saved one goes when the core has deleted it.
    pub fn remove(&self, id: String) {
        let Some(target) = self.find(&id) else {
            return;
        };
        if target.pending().is_some() {
            self.change(|attachments| attachments.retain(|attachment| attachment.id != id));
            return;
        }
        let this = self.clone();
        drop(go_on(async move {
            let asked = RemoveBacklogAttachment { id: id.clone() };
            match ask(&this.core, asked).await {
                Ok(()) => {
                    this.change(|attachments| attachments.retain(|attachment| attachment.id != id))
                }
                Err(error) => {
                    let fields = this.outside.failure_toast_fields(&error, "");
                    this.outside.add_toast(TimedToastInput {
                        reported: Some(fields.reported),
                        ..warning(t!("Couldn't remove attachment"), fields.message)
                    });
                }
            }
        }));
    }

    /// Shows a picture over the window, and any other saved file in the program it belongs to.
    pub fn open(&self, id: &str) {
        let Some(attachment) = self.find(id) else {
            return;
        };
        if is_image_media_type(&attachment.media_type) {
            self.preview.show(Some(attachment));
        } else if attachment.pending().is_none() {
            let this = self.clone();
            drop(go_on(async move {
                let opening = ask(&this.core, OpenBacklogAttachment { id: attachment.id });
                open_attachment_with_toast(&*this.outside, &attachment.filename, opening).await;
            }));
        }
    }

    /// Attaches the files of a paste, each under a name of its own.
    pub fn paste(&self, event: &ClipboardEvent) {
        let items = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok())
            .and_then(|event| event.clipboard_data())
            .map(|data| data.items());
        let Some(items) = items else {
            return;
        };
        for item in (0..items.length()).filter_map(|index| items.get(index)) {
            let file = (item.kind() == "file").then(|| item.get_as_file().ok().flatten());
            let Some(file) = file.flatten() else {
                continue;
            };
            event.prevent_default();
            let name = file.name();
            let media_type = resolve_media_type(&name, &file.type_());
            let prefix = pasted_attachment_prefix(&media_type);
            let own_extension = || name.rfind('.').map_or(".bin", |dot| &name[dot..]);
            let fallback = media_type_extension(&media_type).unwrap_or_else(own_extension);
            let fallback = fallback.to_owned();
            let number = self.reserve_number(prefix);
            let this = self.clone();
            drop(go_on(async move {
                let file = compress_clipboard_image(&*this.outside, file).await.file;
                let media_type = resolve_media_type(&file.name(), &file.type_());
                let extension = media_type_extension(&media_type).unwrap_or(&fallback);
                this.add(file, Some(format!("{prefix}{number}{extension}")))
                    .await;
            }));
        }
    }

    /// Taken before the file is read, so two quick pastes do not get the same one.
    fn reserve_number(&self, prefix: &'static str) -> u64 {
        let attachments = self.shown.peek();
        let names: Vec<&str> = attachments
            .iter()
            .map(|attachment| &*attachment.filename)
            .collect();
        let mut issued = self.issued.borrow_mut();
        let highest = issued.entry(prefix).or_default();
        *highest = reserve_next_pasted_index(prefix, &names, *highest);
        *highest
    }

    /// Attaches the files of a drop.
    pub fn drop_files(&self, event: &DragEvent) {
        let files = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::DragEvent>().ok())
            .and_then(|event| event.data_transfer())
            .and_then(|data| data.files());
        let Some(files) = files else {
            return;
        };
        for file in (0..files.length()).filter_map(|index| files.get(index)) {
            let this = self.clone();
            drop(go_on(async move { this.add(file, None).await }));
        }
    }
}
