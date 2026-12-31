//! The ready-made Chromium as it draws the windows, on Windows, on Linux and in a package for macOS
//! (`crates/main/browser/app-window`). It draws the Browser panes too, so there is one browser for all of it.

use std::io::{self, Cursor};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use kangentic_app_window::ChannelBody;
use kangentic_browser_pane::{PaneSystem, ProfileName};
use kangentic_chromium_pane::AppChromium;
use kangentic_core::PANES_FOLDER;
use kangentic_run_guard::RunGuard;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeResponseBody};
use tokio::sync::oneshot;

use crate::error::AppError;
#[cfg(windows)]
use crate::shipped::BROWSER_COMMAND;
#[cfg(not(target_os = "macos"))]
use crate::shipped::chromium_program;
use crate::window::shell::{Webview, WebviewWindow};
use crate::window_messages::Place;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// The profile of the app's own pages in a preview. An installed app's page has Chromium's first
/// one. It is the jar of no project, so nothing that cleans those up takes it.
const PROFILE: &str = "kng-app";

/// The quality that the original asks for.
const JPEG_QUALITY: u8 = 90;

/// Starts the browser, which gets ready beside all that the window needs before its page.
pub fn start(
    guard: &RunGuard,
    without_graphics_card: bool,
) -> Result<Arc<dyn PaneSystem>, AppError> {
    let profile = ProfileName::from_jar(PROFILE).map_err(io::Error::other);
    let profile = profile.map_err(AppError::io("the browser cannot keep the app's page"))?;
    #[cfg(not(target_os = "macos"))]
    let program = chromium_program();
    #[cfg(windows)]
    if !program.is_file() {
        return Err(AppError::NoTool {
            path: program,
            how: format!("In a checkout, run: {BROWSER_COMMAND}"),
        });
    }
    // It is a part of this program there.
    #[cfg(target_os = "macos")]
    let program = std::path::PathBuf::new();
    let chromium = AppChromium::start(
        kangentic_app_window::window_thread(),
        guard.data_dir().join(PANES_FOLDER),
        program,
        without_graphics_card,
    );
    let panes = chromium.panes();
    kangentic_app_window::draw_with(chromium, profile);
    Ok(panes)
}

/// Call it before the first window, on its thread. Chromium lays its pages into windows of X11, so ours is one too. On a
/// desktop with Wayland it goes through `XWayland`.
///
/// `GDK_BACKEND` would do the same, and every shell and agent would get it from this program.
#[cfg(target_os = "linux")]
pub fn before_windows() -> Result<(), AppError> {
    gtk::gdk::set_allowed_backends("x11");
    gtk::init().map_err(io::Error::other).map_err(AppError::io(
        "the window needs a screen of X11, which a desktop with Wayland has through XWayland",
    ))
}

/// Hands a channel's message to the page. Tauri would keep a large one until the page asks for it.
pub fn send_to_channel(
    page: &Webview,
    callback: CallbackFn,
    index: usize,
    body: &InvokeResponseBody,
) -> bool {
    let body = match body {
        InvokeResponseBody::Json(json) => ChannelBody::Json(json),
        InvokeResponseBody::Raw(bytes) => ChannelBody::Bytes(bytes),
    };
    kangentic_app_window::send_to_channel(page.label(), callback.0, index, body)
}

/// Sends one command of the `DevTools` to the page of a window.
async fn ask(window: &WebviewWindow, method: &'static str, params: Value) -> Result<Value, Error> {
    let page = kangentic_app_window::page(window.label()).ok_or("the window is closing")?;
    let (tell, told) = oneshot::channel();
    page.with(move |pane| {
        // Fails only when nobody waits any more.
        let _ = tell.send(pane.send(None, method, params));
    });
    Ok(told.await?.await?)
}

/// `webContents.paste()`. A script of the page may not paste, and the browser around it may.
pub fn paste(window: &WebviewWindow) -> tauri::Result<()> {
    if let Some(page) = kangentic_app_window::page(window.label()) {
        page.with(|pane| {
            let paste = json!({ "type": "rawKeyDown", "commands": ["paste"] });
            // It fails for a page that is gone, and nobody pastes into that one.
            drop(pane.send(None, "Input.dispatchKeyEvent", paste));
        });
    }
    Ok(())
}

/// The part of the page as a JPEG in base64, as sharp as it is on the screen.
///
/// Chromium could cut it out itself, but it moves the page on the screen for that, and the mouse is over nothing meanwhile.
pub async fn capture(window: &WebviewWindow, place: Place) -> Result<Option<String>, Error> {
    let about = ask(window, "Page.getLayoutMetrics", json!({})).await?;
    let width = about.pointer("/cssLayoutViewport/clientWidth");
    let width = width.and_then(Value::as_f64).ok_or("a page of no size")?;
    let whole = json!({ "format": "png", "optimizeForSpeed": true });
    let mut answer = ask(window, "Page.captureScreenshot", whole).await?;
    let Some(Value::String(picture)) = answer.get_mut("data").map(Value::take) else {
        return Ok(None);
    };
    let part = tokio::task::spawn_blocking(move || part_of(&picture, width, place));
    Ok(Some(part.await??))
}

/// Cuts a part out of the picture of a page that is `width` wide in its own pixels. Both are in base64.
fn part_of(picture: &str, width: f64, place: Place) -> Result<String, Error> {
    let picture = image::load_from_memory(&STANDARD.decode(picture)?)?;
    let scale = f64::from(picture.width()) / width;
    let edge = |at: f64, most: u32| (at * scale).round().clamp(0.0, f64::from(most)) as u32;
    let (left, top) = (
        edge(place.x, picture.width()),
        edge(place.y, picture.height()),
    );
    let right = edge(place.x + place.width, picture.width());
    let bottom = edge(place.y + place.height, picture.height());
    let part = picture.crop_imm(
        left,
        top,
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    );
    let mut jpeg = Cursor::new(Vec::new());
    part.into_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY))?;
    Ok(STANDARD.encode(jpeg.into_inner()))
}

/// What the script gives, or what its promise ends with. Null for one that throws.
pub async fn run_script(window: &WebviewWindow, script: String) -> Result<Value, Error> {
    let asked = json!({ "expression": script, "awaitPromise": true, "returnByValue": true });
    let mut answer = ask(window, "Runtime.evaluate", asked).await?;
    if answer.get("exceptionDetails").is_some() {
        return Ok(Value::Null);
    }
    let value = answer.pointer_mut("/result/value").map(Value::take);
    Ok(value.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use image::{ImageFormat, Rgb, RgbImage};

    use super::*;

    #[test]
    fn a_part_of_a_page_is_cut_out_in_the_pixels_of_the_screen() {
        // A page of 40 by 20 on a screen of twice as many pixels, with one bright place.
        let place = Place {
            x: 10.0,
            y: 5.0,
            width: 8.0,
            height: 6.0,
        };
        let is_in_it = |x, y| (20..36).contains(&x) && (10..22).contains(&y);
        let page = RgbImage::from_fn(
            80,
            40,
            |x, y| Rgb([if is_in_it(x, y) { 250 } else { 5 }; 3]),
        );
        let mut file = Cursor::new(Vec::new());
        page.write_to(&mut file, ImageFormat::Png).unwrap();
        let page = STANDARD.encode(file.into_inner());
        let read = |place| {
            let part = part_of(&page, 40.0, place).unwrap();
            image::load_from_memory(&STANDARD.decode(part).unwrap())
                .unwrap()
                .into_rgb8()
        };
        let part = read(place);
        assert_eq!(part.dimensions(), (16, 12));
        assert!(part.pixels().all(|pixel| pixel.0[0] > 200));
        // What lies beside the page is in no picture.
        let over_the_edge = Place { x: 35.0, ..place };
        assert_eq!(read(over_the_edge).dimensions(), (10, 12));
        let nothing = Place { x: 50.0, ..place };
        assert!(part_of(&page, 40.0, nothing).is_err());
    }
}
