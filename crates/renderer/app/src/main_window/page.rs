//! The page the main window really runs in. Nothing here decides anything.

use std::cell::Cell;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use js_sys::{Array, Promise, Uint8Array};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::NotificationSound;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::panel_drag::PanelCursor;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::event_sound_player::{OpenSound, SoundSource};
use kangentic_ui_utils_board::focus_top_board_terminal::{BoardCover, top_board_terminal};
use kangentic_ui_utils_board::page::Element as _;
use kangentic_ui_utils_text::page::Frames as _;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::GatePage as _;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, HtmlAudioElement, Url};

use super::MainPage;
use crate::browser_page::{BrowserPage, on_window, thrown};
use crate::frame::{FramePage, until_dropped};

/// The document and its window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BrowserMainPage;

/// The app's own sounds, as they are in `src/renderer/assets/sounds/`.
fn built_in(sound: NotificationSound) -> (&'static str, &'static [u8]) {
    match sound {
        NotificationSound::Chime => ("chime.wav", include_bytes!("../../assets/sounds/chime.wav")),
        NotificationSound::Rise => ("rise.wav", include_bytes!("../../assets/sounds/rise.wav")),
        NotificationSound::Fall => ("fall.wav", include_bytes!("../../assets/sounds/fall.wav")),
        NotificationSound::Tick => ("tick.wav", include_bytes!("../../assets/sounds/tick.wav")),
        // These have no file of the app's, and nobody opens them.
        NotificationSound::System | NotificationSound::Off | NotificationSound::Custom => ("", &[]),
    }
}

/// An `Audio` over bytes the page holds under an address of their own.
struct Sound {
    audio: HtmlAudioElement,
    address: String,
    listeners: Cell<Vec<Listener>>,
}

impl Sound {
    fn open(name: &str, bytes: &[u8], on_over: &Rc<dyn Fn()>) -> Result<Self, JsValue> {
        let parts = Array::of1(&Uint8Array::from(bytes));
        let address = Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence(&parts)?)?;
        // The browser leaves out what stands after the `#`. The original's address has the name of the file too.
        let audio = HtmlAudioElement::new_with_src(&format!("{address}#{name}"))?;
        let listeners = ["ended", "error"].map(|name| {
            let on_over = Rc::clone(on_over);
            Listener::bubble(&audio, name, move |_| on_over())
        });
        Ok(Self {
            audio,
            address,
            listeners: Cell::new(listeners.into()),
        })
    }
}

impl OpenSound for Sound {
    fn play(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let playing: Result<Promise, JsValue> = self.audio.play();
        async move {
            let played = JsFuture::from(playing.map_err(|error| thrown(&error))?).await;
            played.map(drop).map_err(|error| thrown(&error))
        }
        .boxed_local()
    }

    fn stop(&self) {
        self.listeners.take();
        // Fails for no audio.
        let _ = self.audio.pause();
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        // Fails only for text that is no address.
        let _ = Url::revoke_object_url(&self.address);
    }
}

/// A sound the page could not even open.
struct Unopened(CaughtError);

impl OpenSound for Unopened {
    fn play(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        ready(Err(self.0.clone())).boxed_local()
    }

    fn stop(&self) {}
}

impl MainPage for BrowserMainPage {
    fn on_online(&self, listener: Box<dyn Fn()>) -> Subscription {
        on_window("online", listener)
    }

    fn on_before_unload(&self, listener: Box<dyn Fn()>) -> Subscription {
        on_window("beforeunload", listener)
    }

    fn open_sound(&self, source: SoundSource, on_over: Rc<dyn Fn()>) -> Rc<dyn OpenSound> {
        let opened = match source {
            SoundSource::BuiltIn(sound) => {
                let (name, bytes) = built_in(sound);
                Sound::open(name, bytes, &on_over)
            }
            SoundSource::Custom(bytes) => Sound::open("custom", &bytes, &on_over),
        };
        match opened {
            Ok(sound) => Rc::new(sound),
            Err(error) => Rc::new(Unopened(thrown(&error))),
        }
    }

    fn focus_board_terminal(&self, cover: &BoardCover<'_>) {
        if let Some(terminal) = top_board_terminal(&BrowserPage, cover) {
            terminal.focus();
        }
    }

    fn time_mount(&self) -> Subscription {
        let Some(performance) = page::window().and_then(|window| window.performance()) else {
            return Subscription::new(|| ());
        };
        // Fails for no name of ours, here and below.
        let _ = performance.mark("renderer-mount-start");
        let started_at = performance.now();
        let (is_over, ends) = until_dropped();
        BrowserWindow.request_frame(Box::new(move |_| {
            if is_over.get() {
                return;
            }
            // Without the marks only the entry in the browser's own timings is missing.
            let _ = performance.mark("renderer-mount-end");
            let _ = performance.measure_with_start_mark_and_end_mark(
                "[renderer] mount",
                "renderer-mount-start",
                "renderer-mount-end",
            );
            tracing::info!("[renderer] mount: {:.0}ms", performance.now() - started_at);
        }));
        ends
    }
}

impl FramePage for BrowserMainPage {
    fn on_resize(&self, run: Box<dyn Fn()>) -> Subscription {
        on_window("resize", run)
    }

    fn set_body_cursor(&self, cursor: PanelCursor) {
        if let Some(body) = page::document().and_then(|document| document.body()) {
            // Every page knows this name and these values.
            let _ = body.style().set_property("cursor", cursor.css());
        }
    }

    fn resize_terminals(&self) {
        BrowserWindow.resize_terminals();
    }
}
