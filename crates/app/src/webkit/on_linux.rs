//! WebKitGTK, and the GTK around it.

use std::cell::RefCell;
use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gtk::cairo::{Format, ImageSurface, Surface};
use gtk::gdk::{EventButton, EventType, ModifierType};
use gtk::glib::Propagation;
use gtk::prelude::*;
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;
use tauri::WebviewWindow;
use tokio::sync::oneshot;
use webkit2gtk::{SettingsExt as _, SnapshotOptions, SnapshotRegion, WebViewExt};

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

/// Whether this person can use a graphics card, with `/dev` given. WebKit draws through OpenGL without asking. Where there
/// is no card, Mesa works that out on the processor, and 8 busy terminals dropped 43% of the frames.
pub fn has_graphics_card(devices: &Path) -> bool {
    let opens = |device: &Path| File::options().read(true).write(true).open(device).is_ok();
    let cards = fs::read_dir(devices.join("dri"))
        .into_iter()
        .flatten()
        .flatten();
    let mut cards = cards.filter(|card| card.file_name().to_string_lossy().starts_with("renderD"));
    // The driver of NVIDIA can be there without the first kind, and the Linux of WSL has only the last.
    cards.any(|card| opens(&card.path()))
        || opens(&devices.join("nvidiactl"))
        || opens(&devices.join("dxg"))
}

/// WebKit reads it once, before its first page. Any value but `0` counts, and this one says that it came from here.
const NO_COMPOSITION: &str = "WEBKIT_DISABLE_COMPOSITING_MODE";
const FROM_HERE: &str = "no-graphics-card";

/// `app.disableHardwareAcceleration()`. WebGL still works. A person's own value of the variable stays.
///
/// WebKit has a setting for a page too. It is not used: changed while the first frame of a page was on its way, the page
/// stood still for good.
///
/// # Safety
///
/// Only this thread may run yet.
pub unsafe fn draw_without_graphics_card() {
    if env::var_os(NO_COMPOSITION).is_none() {
        // SAFETY: nobody reads the environment meanwhile, because the caller promises that there is no other thread.
        unsafe { env::set_var(NO_COMPOSITION, FROM_HERE) };
    }
}

/// The variable to take away from what this program starts, when it came from here.
pub fn variable_of_the_window() -> Option<&'static str> {
    env::var_os(NO_COMPOSITION)
        .is_some_and(|value| value == FROM_HERE)
        .then_some(NO_COMPOSITION)
}
/// `webContents.paste()`. A script of the page may not paste, and the browser around it may.
pub fn paste(page: &WebviewWindow) -> tauri::Result<()> {
    page.with_webview(|webview| webview.inner().execute_editing_command("Paste"))
}

/// For dictation. WebKitGTK gives a page no `navigator.mediaDevices` until this is on. Whether the page may listen is
/// asked on its own, and `pages.rs` answers. Call it before the page is there.
pub fn turn_on_microphone(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        if let Some(settings) = WebViewExt::settings(&webview.inner()) {
            settings.set_enable_media_stream(true);
        }
    })
}

thread_local! {
    /// The last press of the first button on a page. There is one mouse, and one thread for the windows.
    static PRESS: RefCell<Option<EventButton>> = const { RefCell::new(None) };
}

/// Keeps each press, so that [`drag_window`] can start from it.
pub fn remember_presses(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        webview.inner().connect_button_press_event(|_, press| {
            if press.button() == 1 && press.event_type() == EventType::ButtonPress {
                PRESS.set(Some(press.clone()));
            }
            Propagation::Proceed
        });
    })
}

/// Moves the window with the mouse, from where the button was pressed. `start_dragging` of Tauri begins where the mouse
/// is by now, also when the button is up again, and then the window hangs on the mouse until the next press.
pub fn drag_window(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        let page = webview.inner();
        let (Some(press), Some(own)) = (PRESS.take(), page.window()) else {
            return;
        };
        let is_down = press.device().is_some_and(|mouse| {
            own.device_position(&mouse)
                .3
                .contains(ModifierType::BUTTON1_MASK)
        });
        if !is_down {
            return;
        }
        // The window manager takes the mouse. WebKit would wait for the end of the press, and take the next one for a
        // second button.
        let mut release = press.clone();
        release.as_mut().type_ = gtk::gdk::ffi::GDK_BUTTON_RELEASE;
        release.as_mut().state |= gtk::gdk::ffi::GDK_BUTTON1_MASK;
        page.event(&release);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a screen has far fewer pixels"
        )]
        let (x, y) = (press.root().0.round() as i32, press.root().1.round() as i32);
        own.toplevel().begin_move_drag(1, x, y, press.time());
    })
}

/// The names Pango has for the font that a person chose for each kind of text. No font is called so.
const STAND_INS: [&str; 4] = ["Monospace", "Sans", "Serif", "System-ui"];

/// The family of every font of this computer.
pub async fn font_families(window: &WebviewWindow) -> Result<Vec<String>, Error> {
    let (tell, told) = oneshot::channel();
    window.with_webview(move |webview| {
        let families = webview.inner().pango_context().list_families();
        let names = families.iter().map(|family| family.name().to_string());
        let is_font = |name: &String| {
            !STAND_INS
                .iter()
                .any(|other| other.eq_ignore_ascii_case(name))
        };
        // Nobody waits any more when the window is gone.
        let _ = tell.send(names.filter(is_font).collect());
    })?;
    Ok(told.await?)
}

/// What the desktop takes a file for by its name, such as `image/png`. Empty for one that it does not know.
pub fn media_type(file: &Path) -> String {
    let (kind, _) = gtk::gio::content_type_guess(Some(file), None);
    if kind == "application/octet-stream" {
        String::new()
    } else {
        kind.into()
    }
}

/// Tells of what is dragged over the page: its files, or none when it is an address. The page hears of it after this.
pub fn remember_drops(
    window: &WebviewWindow,
    remember: impl Fn(Vec<PathBuf>) + Send + 'static,
) -> tauri::Result<()> {
    window.with_webview(move |webview| {
        webview
            .inner()
            .connect_drag_data_received(move |_, _, _, _, data, _, _| {
                let given = data.uris();
                // It is asked for each kind of thing that the other program gives, and most hold no address.
                if !given.is_empty() {
                    let files = given.iter();
                    remember(
                        files
                            .filter_map(|file| gtk::gio::File::for_uri(file).path())
                            .collect(),
                    );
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
    let scale = f64::from(columns) / width.max(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a page has far fewer pixels, and none below zero"
    )]
    let pixels = |length: f64| (length * scale).round().max(0.0) as u32;
    // A part that reaches out of the page is cut off there.
    let (left, top) = (pixels(place.x).min(columns), pixels(place.y).min(rows));
    let mut part = RgbImage::new(
        pixels(place.width).min(columns - left),
        pixels(place.height).min(rows - top),
    );
    drawn
        .with_data(|bytes| {
            let lines = bytes.chunks_exact(stride).skip(top as usize);
            for (row, line) in part.rows_mut().zip(lines) {
                for (pixel, drawn) in row.zip(line.as_chunks::<4>().0.iter().skip(left as usize)) {
                    let [_, red, green, blue] = u32::from_ne_bytes(*drawn).to_be_bytes();
                    pixel.0 = [red, green, blue];
                }
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(part)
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
    fn a_card_counts_only_when_it_can_be_opened() {
        let devices = tempfile::tempdir().unwrap();
        assert!(!has_graphics_card(devices.path()));
        let cards = devices.path().join("dri");
        fs::create_dir(&cards).unwrap();
        // It shows pictures, and draws none.
        fs::write(cards.join("card0"), "").unwrap();
        assert!(!has_graphics_card(devices.path()));
        // Nobody can open a folder to write in it, as with a card that belongs to another group.
        fs::create_dir(cards.join("renderD128")).unwrap();
        assert!(!has_graphics_card(devices.path()));
        fs::write(cards.join("renderD129"), "").unwrap();
        assert!(has_graphics_card(devices.path()));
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
