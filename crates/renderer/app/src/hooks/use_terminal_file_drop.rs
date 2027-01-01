//! Files dropped on a terminal: their paths are pasted into it, one drop after the other.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_domain::terminal::{
    needs_image_normalization, quote_for_shell, resolve_image_paste_text,
};
use kangentic_shared_types::{ActivityState, Bytes, PastedImageCapability};
use kangentic_ui_common::dialogs::image_compress::encode_image_file_as_png;
use kangentic_ui_common::page::{WebEvent as _, use_document_bubble};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_utils_text::terminal::terminal_clipboard::paste_dropped_items;
use kangentic_ui_utils_text::terminal::terminal_file_place::terminal_file_place;
use kangentic_window_api::messages::clipboard::SaveImage;
use wasm_bindgen::JsCast as _;

use crate::frame::{Frame, use_frame};
use crate::terminal_page::use_terminal_page;

const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

/// A file as it was dropped.
pub trait DroppedFile {
    /// Where it is on this computer. Empty for one that is in no folder.
    fn path(&self) -> String;
    fn name(&self) -> String;
    /// What the browser takes it for, such as `image/png`.
    fn media_type(&self) -> String;
    /// The picture in it as PNG, or `None` when the browser cannot read it.
    fn png(&self) -> LocalBoxFuture<'static, Option<Vec<u8>>>;
}

fn is_image(file: &dyn DroppedFile) -> bool {
    let name = file.name();
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    file.media_type().starts_with("image/")
        || extension.is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

/// The terminal that files are dropped on.
#[derive(Clone)]
pub struct DropTarget {
    pub session_id: Option<String>,
    pub shell_name: Option<String>,
    pub paste_image_capability: Option<PastedImageCapability>,
    pub focus: Rc<dyn Fn()>,
    /// Pastes the text, or says that there is no terminal to paste into.
    pub paste: Rc<dyn Fn(&str) -> bool>,
}

/// Files over one terminal. A clone is the same one.
#[derive(Clone)]
pub struct FileDrop(Rc<Dropping>);

struct Dropping {
    frame: Frame,
    platform: String,
    file_drag_active: Live<bool>,
    hovering_overlay: Live<bool>,
    /// How many elements of the page the files are over, one in the other.
    window_drags: Cell<i32>,
    /// The same for the elements of the overlay.
    overlay_drags: Cell<i32>,
    waiting: RefCell<VecDeque<LocalBoxFuture<'static, ()>>>,
    is_delivering: Cell<bool>,
}

fn show(shown: &Live<bool>, is_shown: bool) {
    shown.set(|shown| shown.0 = is_shown);
}

fn enter(drags: &Cell<i32>, shown: &Live<bool>) {
    drags.set(drags.get() + 1);
    if drags.get() == 1 {
        show(shown, true);
    }
}

fn leave(drags: &Cell<i32>, shown: &Live<bool>) {
    drags.set(drags.get() - 1);
    if drags.get() <= 0 {
        end(drags, shown);
    }
}

fn end(drags: &Cell<i32>, shown: &Live<bool>) {
    drags.set(0);
    show(shown, false);
}

impl FileDrop {
    /// `platform` is the computer's: `win32`, `darwin` or `linux`.
    #[must_use]
    pub fn new(frame: Frame, platform: String) -> Self {
        Self(Rc::new(Dropping {
            frame,
            platform,
            file_drag_active: Live::default(),
            hovering_overlay: Live::default(),
            window_drags: Cell::default(),
            overlay_drags: Cell::default(),
            waiting: RefCell::default(),
            is_delivering: Cell::default(),
        }))
    }

    /// Whether files are over the window.
    #[must_use]
    pub fn file_drag_active(&self) -> &Live<bool> {
        &self.0.file_drag_active
    }

    /// Whether files are over the terminal.
    #[must_use]
    pub fn hovering_overlay(&self) -> &Live<bool> {
        &self.0.hovering_overlay
    }

    pub fn window_entered(&self, has_files: bool) {
        if has_files {
            enter(&self.0.window_drags, &self.0.file_drag_active);
        }
    }

    /// Any drag that leaves counts, one without files too.
    pub fn window_left(&self) {
        leave(&self.0.window_drags, &self.0.file_drag_active);
    }

    pub fn window_ended(&self) {
        end(&self.0.window_drags, &self.0.file_drag_active);
    }

    pub fn overlay_entered(&self) {
        enter(&self.0.overlay_drags, &self.0.hovering_overlay);
    }

    pub fn overlay_left(&self) {
        leave(&self.0.overlay_drags, &self.0.hovering_overlay);
    }

    /// No file is over the window any more.
    pub fn drag_ended(&self) {
        end(&self.0.overlay_drags, &self.0.hovering_overlay);
        self.window_ended();
    }

    /// Pastes the paths of the files once every drop before this one is through. The files come a moment after the
    /// drop, and what counts is how things were at the drop.
    pub fn dropped(
        &self,
        files: impl Future<Output = Vec<Rc<dyn DroppedFile>>> + 'static,
        target: &DropTarget,
    ) {
        self.drag_ended();
        let Some(session_id) = target.session_id.clone().filter(|id| !id.is_empty()) else {
            return;
        };
        let files = async move {
            let with_path = |file: Rc<dyn DroppedFile>| {
                let path = file.path();
                (!path.is_empty()).then_some((file, path))
            };
            files
                .await
                .into_iter()
                .filter_map(with_path)
                .collect::<Vec<_>>()
        };
        let (drops, target) = (self.clone(), target.clone());
        if self.asks_permission(&session_id) {
            self.0.frame.host.spawn(Box::pin(async move {
                if !files.await.is_empty() {
                    drops.say_not_sent();
                }
            }));
            return;
        }
        self.deliver(Box::pin(async move {
            let files = files.await;
            if !files.is_empty() {
                drops.paste(files, &session_id, &target).await;
            }
        }));
    }

    /// Whether the agent asks for a permission now, which a pasted text would answer.
    fn asks_permission(&self, session_id: &str) -> bool {
        let sessions = self.0.frame.sessions.get();
        sessions.session_activity.get(session_id) == Some(&ActivityState::Permission)
    }

    fn say_not_sent(&self) {
        self.0.frame.host.add_toast(NewToast::timed(
            ToastVariant::Warning,
            t!("File not sent"),
            t!("Drop it again once the agent's current tool call ends."),
        ));
    }

    fn deliver(&self, delivery: LocalBoxFuture<'static, ()>) {
        self.0.waiting.borrow_mut().push_back(delivery);
        if self.0.is_delivering.replace(true) {
            return;
        }
        let drops = Rc::clone(&self.0);
        self.0.frame.host.spawn(Box::pin(async move {
            loop {
                let next = drops.waiting.borrow_mut().pop_front();
                match next {
                    Some(delivery) => delivery.await,
                    None => break,
                }
            }
            drops.is_delivering.set(false);
        }));
    }

    async fn paste(
        &self,
        files: Vec<(Rc<dyn DroppedFile>, String)>,
        session_id: &str,
        target: &DropTarget,
    ) {
        let capability = target.paste_image_capability.as_ref();
        let frame = &self.0.frame;
        let mut items = Vec::new();
        for (file, path) in files {
            let is_image = is_image(&*file);
            let normalized = if is_image && needs_image_normalization(&path, capability) {
                self.save_as_png(&*file).await
            } else {
                None
            };
            let place = terminal_file_place(
                (frame, frame, ipc_failure_toast_fields),
                Some(session_id),
                normalized.as_deref().unwrap_or(&path),
                target.shell_name.as_deref(),
                &self.0.platform,
            );
            let Some(place) = place.await else {
                return;
            };
            let quoted = quote_for_shell(&place.path, place.shell_name.as_deref());
            items.push(if is_image && normalized.is_none() {
                resolve_image_paste_text(&quoted, &place.path, capability)
            } else {
                quoted
            });
        }
        if self.asks_permission(session_id) {
            self.say_not_sent();
        } else if paste_dropped_items(&items, |text| (target.paste)(text)) {
            (target.focus)();
        }
    }

    /// The path of the picture as a PNG file, or `None` when none could be made. Then its own file has to do.
    async fn save_as_png(&self, file: &dyn DroppedFile) -> Option<String> {
        let png_bytes = Bytes(file.png().await?);
        self.0
            .frame
            .ask(SaveImage { png_bytes })
            .await
            .ok()
            .flatten()
    }
}

/// A file of the page.
struct PageFile {
    file: web_sys::File,
    path: String,
}

impl DroppedFile for PageFile {
    fn path(&self) -> String {
        self.path.clone()
    }

    fn name(&self) -> String {
        self.file.name()
    }

    fn media_type(&self) -> String {
        self.file.type_()
    }

    fn png(&self) -> LocalBoxFuture<'static, Option<Vec<u8>>> {
        let file = self.file.clone();
        Box::pin(async move { encode_image_file_as_png(&file).await })
    }
}

fn carried(event: &web_sys::Event) -> Option<web_sys::DataTransfer> {
    event.dyn_ref::<web_sys::DragEvent>()?.data_transfer()
}

/// What `useTerminalFileDrop` gives: what `FileDropOverlay` shows, and its handlers.
#[derive(Clone, PartialEq)]
pub struct TerminalFileDrop {
    pub file_drag_active: bool,
    pub hovering_overlay: bool,
    pub ondragenter: Callback<DragEvent>,
    pub ondragleave: Callback<DragEvent>,
    pub ondragover: Callback<DragEvent>,
    pub ondrop: Callback<DragEvent>,
}

/// Takes files dropped on the terminal of `target`.
#[must_use]
pub fn use_terminal_file_drop(target: DropTarget) -> TerminalFileDrop {
    let (frame, page) = (use_frame(), use_terminal_page());
    let drops = use_hook(|| FileDrop::new(frame, page.platform.clone()));
    let on_page = drops.clone();
    use_document_bubble(true, "dragenter", move |event| {
        let types = carried(&event).map(|carried| carried.types());
        on_page.window_entered(types.is_some_and(|types| types.includes(&"Files".into(), 0)));
    });
    let on_page = drops.clone();
    use_document_bubble(true, "dragleave", move |_| on_page.window_left());
    for name in ["dragend", "drop"] {
        let on_page = drops.clone();
        use_document_bubble(true, name, move |_| on_page.window_ended());
    }
    let over = drops.clone();
    let ondragenter = use_callback(move |event: DragEvent| {
        event.prevent_default();
        over.overlay_entered();
    });
    let over = drops.clone();
    let ondragleave = use_callback(move |_| over.overlay_left());
    let ondragover = use_callback(|event: DragEvent| {
        event.prevent_default();
        if let Some(carried) = event.web().as_ref().and_then(carried) {
            carried.set_drop_effect("copy");
        }
    });
    let over = drops.clone();
    let ondrop = use_callback(move |event: DragEvent| {
        event.prevent_default();
        let files = event
            .web()
            .as_ref()
            .and_then(carried)
            .and_then(|carried| carried.files());
        let files = files
            .iter()
            .flat_map(|files| (0..files.length()).filter_map(|index| files.item(index)));
        // Asked now, because the list of files is there only as long as the event. The original has each path at once.
        let files: Vec<_> = files
            .map(|file| ((page.path_for_file)(&file), file))
            .collect();
        let files = async move {
            let mut dropped = Vec::new();
            for (path, file) in files {
                let path = path.await;
                dropped.push(Rc::new(PageFile { file, path }) as Rc<dyn DroppedFile>);
            }
            dropped
        };
        over.dropped(files, &target);
    });
    TerminalFileDrop {
        file_drag_active: use_live(drops.file_drag_active()),
        hovering_overlay: use_live(drops.hovering_overlay()),
        ondragenter,
        ondragleave,
        ondragover,
        ondrop,
    }
}
