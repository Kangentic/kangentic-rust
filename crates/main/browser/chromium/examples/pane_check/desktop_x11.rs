//! The same for Linux, from the X server. It runs on a screen that nobody sees (`xvfb-run`), so it presses keys the
//! way a keyboard does.

#![expect(
    clippy::expect_used,
    reason = "without a screen there is nothing to check"
)]

use std::sync::OnceLock;
use std::time::Duration;

use kangentic_browser_pane::{Rect, WindowHandle};
use tauri::Webview;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt, CreateWindowAux, ImageFormat,
    InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window, WindowClass,
};
use x11rb::protocol::xtest;
use x11rb::rust_connection::RustConnection;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

use crate::app_window::{WebviewWindow, Wry, handle_of};
use crate::rig::Outcome;

fn display() -> &'static (RustConnection, Window) {
    static DISPLAY: OnceLock<(RustConnection, Window)> = OnceLock::new();
    DISPLAY.get_or_init(|| {
        let (display, screen) = x11rb::connect(None).expect("an X server, such as xvfb-run gives");
        let root = display.setup().roots[screen].root;
        (display, root)
    })
}

/// Nobody uses this screen.
pub const fn is_in_front() -> bool {
    false
}

pub fn keyboard_holder(_: WindowHandle) -> isize {
    let focus = display()
        .0
        .get_input_focus()
        .ok()
        .and_then(|focus| focus.reply().ok());
    focus.map_or(0, |focus| focus.focus as isize)
}

fn press(key: u8) -> Outcome {
    let (display, root) = display();
    for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
        xtest::fake_input(display, kind, key, CURRENT_TIME, *root, 0, 0, 0)?.check()?;
    }
    Ok(())
}

/// The window has the keyboard already, as [`keyboard_holder`] said.
pub fn type_into(_: isize, letter: char) {
    let setup = display().0.setup();
    let (first, last) = (setup.min_keycode, setup.max_keycode);
    let keys = display()
        .0
        .get_keyboard_mapping(first, last - first + 1)
        .expect("a server")
        .reply()
        .expect("keys");
    let per_key = usize::from(keys.keysyms_per_keycode);
    let at = keys
        .keysyms
        .chunks(per_key)
        .position(|symbols| symbols[0] == letter as u32);
    let key = u8::try_from(at.expect("a key for the letter")).expect("few keys");
    press(first + key).expect("the key is pressed");
}

/// Linux counts the same keys from 8.
pub fn press_in(_: isize, _: usize, scan_code: isize) {
    press(u8::try_from(scan_code + 8).expect("a plain key")).expect("the key is pressed");
}

pub fn focus_app(window: &WebviewWindow) -> Outcome {
    let top = u32::try_from(handle_of(window)?.0)?;
    display()
        .0
        .set_input_focus(InputFocus::PARENT, top, CURRENT_TIME)?
        .check()?;
    AsRef::<Webview<Wry>>::as_ref(window).set_focus()?;
    Ok(())
}

/// Click with the mouse at a place in the window.
pub fn click_at(window: WindowHandle, x: i32, y: i32) -> Outcome {
    let (display, root) = display();
    let (x, y) = (i16::try_from(x)?, i16::try_from(y)?);
    let at = display
        .translate_coordinates(u32::try_from(window.0)?, *root, x, y)?
        .reply()?;
    let input = |kind, button| -> Outcome {
        Ok(xtest::fake_input(
            display,
            kind,
            button,
            CURRENT_TIME,
            *root,
            at.dst_x,
            at.dst_y,
            0,
        )?
        .check()?)
    };
    input(MOTION_NOTIFY_EVENT, 0)?;
    input(BUTTON_PRESS_EVENT, 1)?;
    input(BUTTON_RELEASE_EVENT, 1)
}

pub fn open_second_window(_: &WebviewWindow, at: Rect) -> Outcome<WindowHandle> {
    let (display, root) = display();
    let window = display.generate_id()?;
    let (x, y) = (i16::try_from(at.x)?, i16::try_from(at.y)?);
    let (width, height) = (u16::try_from(at.width)?, u16::try_from(at.height)?);
    let (kind, look) = (
        WindowClass::INPUT_OUTPUT,
        CreateWindowAux::new().background_pixel(0),
    );
    display
        .create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            *root,
            x,
            y,
            width,
            height,
            0,
            kind,
            COPY_FROM_PARENT,
            &look,
        )?
        .check()?;
    display.map_window(window)?.check()?;
    Ok(WindowHandle(window as isize))
}

pub fn close_second_window(_: &WebviewWindow, second: WindowHandle) -> Outcome {
    Ok(display()
        .0
        .destroy_window(u32::try_from(second.0)?)?
        .check()?)
}

pub struct Picture {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

impl Picture {
    /// Red, green and blue.
    pub fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let start = usize::try_from((y * self.width + x) * 4).unwrap_or_default();
        match self.pixels.get(start..start + 4) {
            Some([blue, green, red, _])
                if (0..self.width).contains(&x) && (0..self.height).contains(&y) =>
            {
                [*red, *green, *blue]
            }
            _ => [0; 3],
        }
    }
}

/// What is on the screen where this window is, the windows in it included.
pub fn picture(_: &WebviewWindow, of: WindowHandle) -> Outcome<Picture> {
    let (display, window) = (&display().0, u32::try_from(of.0)?);
    let area = display.get_geometry(window)?.reply()?;
    let image = display
        .get_image(
            ImageFormat::Z_PIXMAP,
            window,
            0,
            0,
            area.width,
            area.height,
            !0,
        )?
        .reply()?;
    Ok(Picture {
        width: area.width.into(),
        height: area.height.into(),
        pixels: image.data,
    })
}

pub fn is_inside(outer: WindowHandle, window: isize) -> bool {
    let mut at = u32::try_from(window).unwrap_or(NONE);
    while at > 1 {
        let Some(tree) = display()
            .0
            .query_tree(at)
            .ok()
            .and_then(|tree| tree.reply().ok())
        else {
            return false;
        };
        if tree.parent as isize == outer.0 {
            return true;
        }
        at = tree.parent;
    }
    false
}

#[derive(Default, Clone, Copy)]
pub struct Usage {
    /// Memory only this process has, in bytes. Shared pages are left out, so processes add up.
    pub private: usize,
    pub working_set: usize,
    /// Processor time since the process started.
    pub processor: Duration,
}

pub fn usage(process: u32) -> Option<Usage> {
    let memory = std::fs::read_to_string(format!("/proc/{process}/smaps_rollup")).ok()?;
    let sum = |names: &[&str]| -> usize {
        let lines = memory
            .lines()
            .filter(|line| names.iter().any(|name| line.starts_with(name)));
        lines
            .filter_map(|line| line.split_whitespace().nth(1)?.parse::<usize>().ok())
            .sum::<usize>()
            * 1024
    };
    let status = std::fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
    let times = status
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .skip(11)
        .take(2);
    // Linux counts these in hundredths of a second.
    let ticks: u64 = times.filter_map(|time| time.parse::<u64>().ok()).sum();
    Some(Usage {
        private: sum(&["Private_Clean", "Private_Dirty"]),
        working_set: sum(&["Rss"]),
        processor: Duration::from_millis(ticks * 10),
    })
}
