//! Files that a person drops on the page or pastes into it, on Linux. `WebKitGTK` keeps them from every page: a real drop
//! has no `files` and no `Files` among its types (<https://webkit.org/b/271957>), and the same goes for a file that was
//! copied in a file manager. An event that the page makes itself may hold files.
//!
//! So each real event with files stops here, the window's program says which files they are, and the page gets an event
//! that is like the one of Chromium. No screen knows of it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::join_all;
use js_sys::{Array, Object, Promise, Reflect};
use kangentic_shared_content::artifacts::local_artifacts::MAX_ARTIFACT_FILE_BYTES;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_kit::link::{ask_window, ask_window_for_bytes, tell_window};
use serde_json::json;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    ClipboardEvent, ClipboardEventInit, DataTransfer, DragEvent, DragEventInit, Event, EventTarget,
    File, FilePropertyBag,
};

use crate::messages::{Given, GivenFile};
use crate::window_arguments::{computer, window_arguments};

/// Where a file is, on the file itself. `file_paths.rs` reads it.
const PATH: &str = "kangenticPath";

const ADDRESSES: &str = "text/uri-list";

const EVENTS: [&str; 5] = ["dragenter", "dragover", "dragleave", "drop", "paste"];

#[derive(Default)]
struct Giving {
    drag: RefCell<Drag>,
    /// How many elements the files are over, one in the other.
    over: Cell<i32>,
    /// Goes up with each drag, so that an answer for the one before it is let go.
    number: Cell<u32>,
    /// The next paste is one that no screen took. The browser does with it what it always does.
    lets_paste_through: Cell<bool>,
}

#[derive(Default)]
enum Drag {
    #[default]
    None,
    /// The events until the window has said which files they are.
    Asks(Vec<Heard>),
    Files(Rc<Vec<GivenFile>>),
}

/// What an event of the page has to say again.
struct Heard {
    name: &'static str,
    target: EventTarget,
    about: DragEventInit,
    /// Can be read only as it is let go.
    addresses: String,
}

/// Hears them for as long as what comes back is kept. None where the browser gives the files itself.
pub fn give_files() -> Option<Vec<Listener>> {
    let arguments = window_arguments();
    let (platform, _) = computer(&arguments)?;
    if platform != "linux" || !super::title_bar_drag::is_webkit() {
        return None;
    }
    let window = page::window()?;
    let giving = Rc::new(Giving::default());
    let listeners = EVENTS.map(|name| {
        let giving = Rc::clone(&giving);
        Listener::capture(&window, name, move |event| {
            if !event.is_trusted() {
                return;
            }
            if let Some(event) = event.dyn_ref::<DragEvent>() {
                giving.dragged(event, name);
            } else if let Some(event) = event.dyn_ref::<ClipboardEvent>() {
                giving.pasted(event);
            }
        })
    });
    Some(listeners.into())
}

/// The path of a file that this module made.
pub fn path_of(file: &File) -> Option<String> {
    Reflect::get(file, &PATH.into()).ok()?.as_string()
}

/// With files in it WebKit names the list of addresses, and never a text beside it. An address that somebody drags or
/// copies out of a page has its text too.
fn hides_files(carried: &DataTransfer) -> bool {
    let types = carried.types();
    let has = |kind: &str| types.includes(&kind.into(), 0);
    has(ADDRESSES) && !has("text/plain") && !has("Files")
}

impl Giving {
    fn dragged(self: &Rc<Self>, event: &DragEvent, name: &'static str) {
        let Some(carried) = event.data_transfer().filter(hides_files) else {
            return;
        };
        event.stop_immediate_propagation();
        let Some(target) = event.target() else {
            return;
        };
        let heard = Heard {
            name,
            target,
            about: about(event),
            addresses: carried.get_data(ADDRESSES).unwrap_or_default(),
        };
        match name {
            "dragenter" => {
                self.over.set(self.over.get() + 1);
                if self.over.get() == 1 {
                    self.begin();
                }
                // Chromium goes on with a dragover at once. WebKit waits for the next step of the mouse, and refuses the
                // files when the button goes up before it.
                let over = Heard {
                    name: "dragover",
                    target: heard.target.clone(),
                    about: heard.about.clone(),
                    addresses: heard.addresses.clone(),
                };
                self.say(heard);
                if self.say(over) {
                    event.prevent_default();
                    carried.set_drop_effect("copy");
                }
            }
            "dragleave" => {
                self.over.set(self.over.get() - 1);
                self.say(heard);
                if self.over.get() <= 0 && matches!(*self.drag.borrow(), Drag::Files(_)) {
                    self.end();
                }
            }
            "drop" => {
                event.prevent_default();
                self.end();
                spawn_local(async move { drop_on(heard).await });
            }
            _ => {
                if self.say(heard) {
                    event.prevent_default();
                    carried.set_drop_effect("copy");
                }
            }
        }
    }

    fn begin(self: &Rc<Self>) {
        *self.drag.borrow_mut() = Drag::Asks(Vec::new());
        let (number, giving) = (self.number.get(), Rc::clone(self));
        spawn_local(async move {
            let given = given(false).await;
            if giving.number.get() != number {
                return;
            }
            let before = giving.drag.replace(Drag::Files(Rc::new(given.files)));
            if let Drag::Asks(waiting) = before {
                for heard in waiting {
                    giving.say(heard);
                }
            }
            if giving.over.get() <= 0 {
                giving.end();
            }
        });
    }

    fn end(&self) {
        self.over.set(0);
        self.number.set(self.number.get().wrapping_add(1));
        *self.drag.borrow_mut() = Drag::None;
    }

    /// Whether a screen takes files there.
    fn say(&self, heard: Heard) -> bool {
        let files = match &mut *self.drag.borrow_mut() {
            Drag::Files(files) => Rc::clone(files),
            Drag::Asks(waiting) => {
                // The next one comes at once.
                if heard.name != "dragover" {
                    waiting.push(heard);
                }
                return false;
            }
            Drag::None => return false,
        };
        // As in Chromium, a page learns what is over it and cannot read it yet.
        let files: Vec<_> = files.iter().filter_map(|file| made(file, None)).collect();
        dispatch_drag(&heard, &files)
    }

    fn pasted(self: &Rc<Self>, event: &ClipboardEvent) {
        if self.lets_paste_through.take()
            || !event
                .clipboard_data()
                .is_some_and(|carried| hides_files(&carried))
        {
            return;
        }
        let Some(target) = event.target() else {
            return;
        };
        event.stop_immediate_propagation();
        event.prevent_default();
        let giving = Rc::clone(self);
        spawn_local(async move {
            let given = given(true).await;
            let files = read(&given.files).await;
            let was_taken = !files.is_empty() && dispatch_paste(&target, &files, &given.text);
            if !was_taken {
                giving.lets_paste_through.set(true);
                if let Err(error) = tell_window("page_paste", &[]).await {
                    // Then none comes, and the one after it is a new one.
                    giving.lets_paste_through.set(false);
                    tracing::debug!(%error, "nothing is pasted");
                }
            }
        });
    }
}

async fn given(is_pasted: bool) -> Given {
    let given = ask_window("given_files", &[("isPasted", json!(is_pasted))]).await;
    given.unwrap_or_else(|error| {
        tracing::debug!(%error, "the window does not say which files they are");
        Given::default()
    })
}

async fn drop_on(heard: Heard) {
    let files = read(&given(false).await.files).await;
    dispatch_drag(&heard, &files);
}

/// The files with what is in them. No screen takes a larger one, and it says so by the size, so that is not read.
///
/// The window gives only the files of the last drag. So all are asked for at once.
async fn read(given: &[GivenFile]) -> Vec<File> {
    let files = given.iter().map(|given| async move {
        let bytes = if given.size <= MAX_ARTIFACT_FILE_BYTES {
            // A folder has none, and nor has a file that this person may not read.
            ask_window_for_bytes("given_file", &[("path", json!(given.path))])
                .await
                .ok()
        } else {
            None
        };
        let file = made(given, bytes.as_ref())?;
        if bytes.is_none() {
            cannot_be_read(&file);
        }
        Some(file)
    });
    join_all(files).await.into_iter().flatten().collect()
}

/// Whoever reads it hears that it cannot be read, as of such a file in Chromium. Without this it would be an empty one.
fn cannot_be_read(file: &File) {
    let refuses = Closure::<dyn Fn() -> Promise>::new(|| {
        Promise::reject(&js_sys::Error::new("The requested file could not be read"))
    });
    set_own(file, "arrayBuffer", &refuses.into_js_value());
}

fn set_own(file: &File, name: &str, value: &JsValue) {
    let property = Object::new();
    // Fail only on an object that is frozen, and these are new.
    let _ = Reflect::set(&property, &"value".into(), value);
    let _ = Reflect::define_property(file, &name.into(), &property);
}

fn made(given: &GivenFile, bytes: Option<&js_sys::Uint8Array>) -> Option<File> {
    let about = FilePropertyBag::new();
    about.set_type(&given.media_type);
    let parts = bytes.map_or_else(Array::new, |bytes| Array::of1(bytes));
    let file = File::new_with_u8_array_sequence_and_options(&parts, &given.name, &about).ok()?;
    set_own(&file, PATH, &given.path.as_str().into());
    if bytes.is_none() {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a file is far smaller than 8 PiB"
        )]
        set_own(&file, "size", &(given.size as f64).into());
    }
    Some(file)
}

fn carrying(files: &[File]) -> Option<DataTransfer> {
    let carried = DataTransfer::new().ok()?;
    for file in files {
        carried.items().add_with_file(file).ok()?;
    }
    Some(carried)
}

/// Whether somebody took it.
fn dispatch(target: &EventTarget, event: Option<impl AsRef<Event>>) -> bool {
    event.is_some_and(|event| !target.dispatch_event(event.as_ref()).unwrap_or(true))
}

fn dispatch_drag(heard: &Heard, files: &[File]) -> bool {
    let carried = carrying(files);
    // No file is a link that was offered without its text.
    if let Some(carried) = carried.as_ref().filter(|_| files.is_empty()) {
        // Without it the drop carries no address.
        let _ = carried.set_data(ADDRESSES, &heard.addresses);
    }
    heard.about.set_data_transfer(carried.as_ref());
    let event = DragEvent::new_with_event_init_dict(heard.name, &heard.about).ok();
    dispatch(&heard.target, event)
}

fn dispatch_paste(target: &EventTarget, files: &[File], text: &str) -> bool {
    let about = ClipboardEventInit::new();
    about.set_bubbles(true);
    about.set_cancelable(true);
    about.set_composed(true);
    let carried = carrying(files);
    if let Some(carried) = carried.as_ref().filter(|_| !text.is_empty()) {
        // A file manager copies the path as a text too. Without it the paste carries the files alone.
        let _ = carried.set_data("text/plain", text);
    }
    about.set_clipboard_data(carried.as_ref());
    dispatch(
        target,
        ClipboardEvent::new_with_event_init_dict("paste", &about).ok(),
    )
}

fn about(event: &DragEvent) -> DragEventInit {
    let about = DragEventInit::new();
    about.set_bubbles(true);
    about.set_cancelable(event.cancelable());
    about.set_composed(true);
    about.set_client_x(event.client_x());
    about.set_client_y(event.client_y());
    about.set_screen_x(event.screen_x());
    about.set_screen_y(event.screen_y());
    about.set_alt_key(event.alt_key());
    about.set_ctrl_key(event.ctrl_key());
    about.set_meta_key(event.meta_key());
    about.set_shift_key(event.shift_key());
    about.set_related_target(event.related_target().as_ref());
    about
}
