//! WebKitGTK, and the GTK around it.

use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gtk::cairo::{Format, ImageSurface, Surface};
use gtk::prelude::*;
use image::codecs::jpeg::JpegEncoder;
use image::{RgbImage, imageops};
use tauri::WebviewWindow;
use tokio::sync::oneshot;
use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt as _};

use super::JPEG_QUALITY;
use crate::window_messages::Place;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Call it before the first window. The panes lie in the window as windows of X11, so the window has to be one too. On a
/// desktop with Wayland it goes through `XWayland`. Where that is missing the app still opens, without panes.
///
/// `GDK_BACKEND` would do the same, and every shell and agent would get it from this program.
pub fn before_windows() {
    gtk::gdk::set_allowed_backends("x11,wayland");
}

/// Whether the window is one of Wayland. Call it on the thread of the windows.
pub fn is_wayland() -> bool {
    gtk::gdk::Display::default().is_some_and(|display| display.backend().is_wayland())
}

/// `force-prefers-no-reduced-motion` of the original: the app's movement never follows the system. WebKit asks GTK, and
/// what a program sets there itself goes before the desktop's own.
pub fn keep_moving() {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(true);
    }
}

/// `webContents.paste()`. A script of the page may not paste, and the browser around it may.
pub fn paste(page: &WebviewWindow) -> tauri::Result<()> {
    page.with_webview(|webview| webview.inner().execute_editing_command("Paste"))
}

/// Tells of the files that are dragged over the page. The page hears of a drop after this.
pub fn remember_drops(
    window: &WebviewWindow,
    remember: impl Fn(Vec<PathBuf>) + Send + 'static,
) -> tauri::Result<()> {
    window.with_webview(move |webview| {
        webview
            .inner()
            .connect_drag_data_received(move |_, _, _, _, data, _, _| {
                let files = data.uris();
                let files: Vec<_> = files
                    .iter()
                    .filter_map(|file| gtk::gio::File::for_uri(file).path())
                    .collect();
                if !files.is_empty() {
                    remember(files);
                }
            });
    })
}

/// The part of the page as a JPEG in base64, as sharp as it is on the screen.
pub async fn capture(window: &WebviewWindow, place: Place) -> Result<Option<String>, Error> {
    let (tell, told) = oneshot::channel();
    window.with_webview(move |webview| {
        let view = webview.inner();
        let width = f64::from(view.allocated_width());
        view.snapshot(
            SnapshotRegion::Visible,
            SnapshotOptions::NONE,
            None::<&gtk::gio::Cancellable>,
            move |drawn| {
                let drawn = drawn.map_err(|error| error.to_string());
                // Fails only when nobody waits any more.
                let _ = tell.send(drawn.and_then(|drawn| part_of(drawn, width, place)));
            },
        );
    })?;
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY).encode_image(&told.await??)?;
    Ok(Some(STANDARD.encode(jpeg)))
}

/// Cuts a part out of the drawn page, whose width in the page's own pixels is given.
fn part_of(drawn: Surface, width: f64, place: Place) -> Result<RgbImage, String> {
    let drawn = ImageSurface::try_from(drawn).map_err(|_| "the page was drawn elsewhere")?;
    if !matches!(drawn.format(), Format::ARgb32 | Format::Rgb24) {
        return Err(format!("the page was drawn as {:?}", drawn.format()));
    }
    let size = |length: i32| u32::try_from(length).map_err(|error| error.to_string());
    let (columns, rows, stride) = (
        size(drawn.width())?,
        size(drawn.height())?,
        size(drawn.stride())? as usize,
    );
    let mut whole = RgbImage::new(columns, rows);
    drawn
        .with_data(|bytes| {
            for (row, line) in whole.rows_mut().zip(bytes.chunks_exact(stride)) {
                for (pixel, drawn) in row.zip(line.as_chunks::<4>().0) {
                    let [_, red, green, blue] = u32::from_ne_bytes(*drawn).to_be_bytes();
                    pixel.0 = [red, green, blue];
                }
            }
        })
        .map_err(|error| error.to_string())?;
    let scale = f64::from(columns) / width.max(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a page has far fewer pixels, and none below zero"
    )]
    let pixels = |length: f64| (length * scale).round().max(0.0) as u32;
    // A part that reaches out of the page is cut off there.
    let part = imageops::crop_imm(
        &whole,
        pixels(place.x),
        pixels(place.y),
        pixels(place.width),
        pixels(place.height),
    );
    Ok(part.to_image())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pixels of the glass for each of the page's: red on the left half and blue on the right.
    fn page() -> Surface {
        let mut drawn = ImageSurface::create(Format::ARgb32, 8, 4).unwrap();
        let stride = usize::try_from(drawn.stride()).unwrap();
        {
            let mut bytes = drawn.data().unwrap();
            for line in bytes.chunks_exact_mut(stride) {
                for (column, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let color: u32 = if column < 4 { 0xffff_0000 } else { 0xff00_00ff };
                    *pixel = color.to_ne_bytes();
                }
            }
        }
        drawn.as_ref().clone()
    }

    #[test]
    fn a_part_of_the_page_is_cut_in_the_pixels_of_the_glass() {
        let place = |x, width| Place {
            x,
            y: 0.0,
            width,
            height: 1.0,
        };
        let left = part_of(page(), 4.0, place(1.0, 1.0)).unwrap();
        assert_eq!(left.dimensions(), (2, 2));
        assert_eq!(left.get_pixel(0, 0).0, [0xff, 0, 0]);
        // It reaches out of the page.
        let right = part_of(page(), 4.0, place(3.0, 9.0)).unwrap();
        assert_eq!(right.dimensions(), (2, 2));
        assert_eq!(right.get_pixel(1, 1).0, [0, 0, 0xff]);
    }
}
