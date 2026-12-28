//! The window that a page is in, and a picture of a part of the page.

use std::fmt;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::LocalBoxFuture;
use kangentic_pop_out::MessageTarget;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, WindowCaptureRegionRect};
use serde_json::Value;

use crate::app::Failure;

const JPEG_QUALITY: u8 = 90;

/// A window of the app.
pub trait AppWindow: MessageTarget {
    fn minimize(&self);
    fn maximize(&self);
    fn unmaximize(&self);
    fn restore(&self);
    fn show(&self);
    fn focus(&self);
    /// Closes it as the user would.
    fn close(&self);
    /// `flashFrame`: asks for the user's eyes, or stops.
    fn flash(&self, flashes: bool);
    fn is_maximized(&self) -> bool;
    fn is_minimized(&self) -> bool;
    fn is_focused(&self) -> bool;
    /// `once('focus', then)`
    fn once_focused(&self, then: Box<dyn FnOnce()>);
}

/// A picture of a page: `NativeImage`.
pub trait PagePicture {
    fn is_empty(&self) -> bool;

    /// `toJPEG`
    fn to_jpeg(&self, quality: u8) -> Vec<u8>;
}

/// The pages of the app, by the number each has.
pub trait Pages {
    fn main_window(&self) -> Rc<dyn AppWindow>;

    /// `BrowserWindow.fromWebContents`: the window that shows the page.
    fn window_of(&self, page_id: u32) -> Option<Rc<dyn AppWindow>>;

    /// `getZoomFactor`
    fn zoom(&self, page_id: u32) -> f64;

    /// `capturePage`
    fn capture(
        &self,
        page_id: u32,
        place: WindowCaptureRegionRect,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PagePicture>, Failure>>;
}

/// The messages about a page's own window. Each is about the page that sent it.
#[derive(Clone)]
pub struct WindowMessages {
    pub pages: Rc<dyn Pages>,
}

/// `isCaptureRect`
fn capture_rect(value: &Value) -> Option<[f64; 4]> {
    let part = |name: &str| value[name].as_f64();
    let rect = [part("x")?, part("y")?, part("width")?, part("height")?];
    (rect[2] > 0.0 && rect[3] > 0.0).then_some(rect)
}

impl WindowMessages {
    /// `resolveSenderWindow`: the main one for a page that is in none.
    fn window_of(&self, page_id: u32) -> Rc<dyn AppWindow> {
        let window = self.pages.window_of(page_id);
        window.unwrap_or_else(|| self.pages.main_window())
    }

    /// `IPC.WINDOW_MINIMIZE`
    pub fn minimize(&self, page_id: u32) {
        self.window_of(page_id).minimize();
    }

    /// `IPC.WINDOW_MAXIMIZE`, which also undoes it.
    pub fn maximize(&self, page_id: u32) {
        let window = self.window_of(page_id);
        if window.is_maximized() {
            window.unmaximize();
        } else {
            window.maximize();
        }
    }

    /// `IPC.WINDOW_CLOSE`
    pub fn close(&self, page_id: u32) {
        self.window_of(page_id).close();
    }

    /// `IPC.WINDOW_FLASH_FRAME`
    pub fn flash_frame(&self, page_id: u32, flashes: bool) {
        self.window_of(page_id).flash(flashes);
    }

    /// `IPC.WINDOW_IS_FOCUSED`
    #[must_use]
    pub fn is_focused(&self, page_id: u32) -> bool {
        self.window_of(page_id).is_focused()
    }

    /// `IPC.WINDOW_CAPTURE_REGION`: a part of the page as the address of a picture. `None` when there is none.
    pub async fn capture_region(&self, page_id: u32, rect: &Value) -> Option<String> {
        let rect = capture_rect(rect)?;
        let zoom = self.pages.zoom(page_id);
        let [x, y, width, height] = rect.map(|part| Number::new(js::round(part * zoom)));
        let place = WindowCaptureRegionRect {
            x,
            y,
            width,
            height,
        };
        let picture = self.pages.capture(page_id, place).await.ok()?;
        if picture.is_empty() {
            return None;
        }
        let picture = STANDARD.encode(picture.to_jpeg(JPEG_QUALITY));
        Some(format!("data:image/jpeg;base64,{picture}"))
    }
}

impl fmt::Debug for WindowMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WindowMessages")
            .finish_non_exhaustive()
    }
}
