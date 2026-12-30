//! The same for macOS. The checks take the keyboard there, so nobody can use the Mac while they run. The terminal that
//! starts them needs the permission to record the screen, or every picture shows the desktop instead of the window.

use std::cell::RefCell;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::mpsc::channel;
use std::time::Duration;

use kangentic_browser_pane::{Rect, WindowHandle};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEvent, NSEventModifierFlags, NSEventType, NSResponder,
    NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use tauri::Manager;

use crate::app_window::{AppHandle, WebviewWindow, handle_of};
use crate::rig::{LIMIT, Outcome};

static APP: OnceLock<(AppHandle, WindowHandle)> = OnceLock::new();

thread_local! {
    static SECOND: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
}

/// The rest of this file asks the app's main thread, and not every question brings a window along.
pub fn start(window: &WebviewWindow) -> Outcome {
    let _ = APP.set((window.app_handle().clone(), handle_of(window)?));
    Ok(())
}

fn on_main_thread<T: Send + 'static>(
    work: impl FnOnce(MainThreadMarker) -> Option<T> + Send + 'static,
) -> Outcome<T> {
    let (sender, receiver) = channel();
    let (app, _) = APP.get().ok_or("the checks have not started")?;
    app.run_on_main_thread(move || drop(sender.send(MainThreadMarker::new().and_then(work))))?;
    Ok(receiver.recv_timeout(LIMIT)?.ok_or("the window is gone")?)
}

fn window_of(main: MainThreadMarker, handle: WindowHandle) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(main).windows();
    windows
        .iter()
        .find(|window| Retained::as_ptr(window) as isize == handle.0)
}

/// Nobody uses this Mac meanwhile.
pub const fn is_in_front() -> bool {
    false
}

fn address(holder: &NSResponder) -> isize {
    std::ptr::from_ref(holder) as isize
}

pub fn keyboard_holder(top: WindowHandle) -> isize {
    on_main_thread(move |main| Some(address(&*window_of(main, top)?.firstResponder()?)))
        .unwrap_or(0)
}

pub fn is_inside(outer: WindowHandle, view: isize) -> bool {
    on_main_thread(move |main| {
        let window = window_of(main, outer)?;
        let holder = window.firstResponder()?;
        let is_it = address(&holder) == view;
        let holder = holder.downcast::<NSView>().ok()?;
        Some(is_it && holder.isDescendantOf(&*window.contentView()?))
    })
    .unwrap_or(false)
}

/// Where the letters lie on an American keyboard.
const LETTERS: [(char, u16); 27] = [
    ('a', 0),
    ('b', 11),
    ('c', 8),
    ('d', 2),
    ('e', 14),
    ('f', 3),
    ('g', 5),
    ('h', 4),
    ('i', 34),
    ('j', 38),
    ('k', 40),
    ('l', 37),
    ('m', 46),
    ('n', 45),
    ('o', 31),
    ('p', 35),
    ('q', 12),
    ('r', 15),
    ('s', 1),
    ('t', 17),
    ('u', 32),
    ('v', 9),
    ('w', 13),
    ('x', 7),
    ('y', 16),
    ('z', 6),
    (' ', 49),
];
/// F9, and the character the system gives it.
const F9: (char, u16) = ('\u{F70C}', 101);
const TAB: (char, u16) = ('\u{9}', 48);

/// Press and release a key, the way the keyboard does: the app gets the event, and its window finds who has the
/// keyboard.
fn press(character: char, code: u16) {
    let is_function = character == F9.0;
    let pressed = on_main_thread(move |main| {
        let (_, top) = APP.get()?;
        let window = window_of(main, *top)?.windowNumber();
        let characters = NSString::from_str(&character.to_string());
        let modifiers = if is_function {
            NSEventModifierFlags::Function
        } else {
            NSEventModifierFlags::empty()
        };
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind, NSPoint::ZERO, modifiers, 0.0, window, None, &characters, &characters, false, code,
            )?;
            NSApplication::sharedApplication(main).postEvent_atStart(&event, false);
        }
        Some(())
    });
    if let Err(error) = pressed {
        println!("FAILED  a key was not pressed: {error}");
    }
}

/// The window has the keyboard already, as [`keyboard_holder`] said.
pub fn type_into(_: isize, letter: char) {
    match LETTERS.iter().find(|(known, _)| *known == letter) {
        Some((_, code)) => press(letter, *code),
        None => println!("FAILED  no key for {letter}"),
    }
}

/// The checks name keys as Windows does.
pub fn press_in(holder: isize, virtual_key: usize, _: isize) {
    match u8::try_from(virtual_key).map(char::from) {
        Ok('\u{78}') => press(F9.0, F9.1),
        Ok('\u{9}') => press(TAB.0, TAB.1),
        Ok(letter) => type_into(holder, letter.to_ascii_lowercase()),
        Err(_) => println!("FAILED  no key {virtual_key}"),
    }
}

pub fn open_second_window(_: &WebviewWindow, at: Rect) -> Outcome<WindowHandle> {
    on_main_thread(move |main| {
        let area = NSRect::new(
            NSPoint::new(at.x.into(), at.y.into()),
            NSSize::new(at.width.into(), at.height.into()),
        );
        // SAFETY: the arguments are plain values, and the window frees itself with its last holder only.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(main),
                area,
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.orderFrontRegardless();
        let handle = WindowHandle(Retained::as_ptr(&window) as isize);
        SECOND.with(|second| *second.borrow_mut() = Some(window));
        Some(handle)
    })
}

pub fn close_second_window(_: &WebviewWindow, _: WindowHandle) -> Outcome {
    on_main_thread(|_| {
        SECOND.with(|second| second.borrow_mut().take())?.close();
        Some(())
    })
}

pub struct Picture {
    width: i32,
    height: i32,
    /// Bytes from one line to the next, and from one point to the next.
    line: usize,
    point: usize,
    /// The lowest line comes first.
    is_upside_down: bool,
    /// The lines above the inside of the window, which are its title.
    above: i32,
    pixels: Vec<u8>,
}

impl Picture {
    /// Red, green and blue. The system changes the colors for the screen and back, which costs a little.
    pub fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let y = y + self.above;
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return [0; 3];
        }
        let line = if self.is_upside_down {
            self.height - 1 - y
        } else {
            y
        };
        let start =
            line.unsigned_abs() as usize * self.line + x.unsigned_abs() as usize * self.point;
        let nearest = |value: u8| {
            [0, 160, 192]
                .into_iter()
                .find(|known| value.abs_diff(*known) < 8)
        };
        match self.pixels.get(start..start + 3) {
            Some([blue, green, red]) => {
                [*red, *green, *blue].map(|value| nearest(value).unwrap_or(value))
            }
            _ => [0; 3],
        }
    }

    /// Reads a BMP, which is a head with the sizes and then plain bytes.
    fn read(file: &[u8], inside: i32) -> Option<Self> {
        let number = |at: usize| Some(i32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        let start = usize::try_from(number(10)?).ok()?;
        let (width, height) = (number(18)?, number(22)?);
        let bits = usize::from(u16::from_le_bytes(file.get(28..30)?.try_into().ok()?));
        Some(Self {
            width,
            height: height.abs(),
            line: (usize::try_from(width).ok()? * bits).div_ceil(32) * 4,
            point: bits / 8,
            is_upside_down: height > 0,
            above: height.abs() - inside,
            pixels: file.get(start..)?.to_vec(),
        })
    }
}

fn use_tool(program: &str, arguments: &[&str]) -> Outcome {
    let output = Command::new(program).args(arguments).output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!("{program}: {}", String::from_utf8_lossy(&output.stderr)).into())
}

/// What a window looks like to the user, wherever it is on the screen.
pub fn picture(_: &WebviewWindow, of: WindowHandle) -> Outcome<Picture> {
    let (number, inside) = on_main_thread(move |main| {
        let window = window_of(main, of)?;
        let inside = window.contentView()?.bounds().size.height * window.backingScaleFactor();
        Some((window.windowNumber(), inside.round() as i32))
    })?;
    let folder = tempfile::tempdir()?;
    let (taken, plain) = (
        folder.path().join("taken.png"),
        folder.path().join("plain.bmp"),
    );
    let (taken, plain) = (taken.to_string_lossy(), plain.to_string_lossy());
    let window = format!("-l{number}");
    use_tool("/usr/sbin/screencapture", &["-x", "-o", &window, &taken])?;
    // The picture has the colors of this screen. The pages have those of the web.
    let web = "/System/Library/ColorSync/Profiles/sRGB Profile.icc";
    use_tool(
        "/usr/bin/sips",
        &["-m", web, "-s", "format", "bmp", &taken, "--out", &plain],
    )?;
    let file = std::fs::read(&*plain)?;
    Ok(Picture::read(&file, inside).ok_or("the picture cannot be read")?)
}

#[derive(Default, Clone, Copy)]
pub struct Usage {
    /// The same as the working set. What is shared counts once for each process, so a sum is too large.
    pub private: usize,
    pub working_set: usize,
    /// Processor time since the process started.
    pub processor: Duration,
}

pub fn usage(process: u32) -> Option<Usage> {
    let arguments = ["-o", "rss=,time=", "-p", &process.to_string()];
    let output = Command::new("/bin/ps").args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let mut parts = text.split_whitespace();
    let memory = parts.next()?.parse::<usize>().ok()? * 1024;
    // Hours, minutes and seconds, as far as there are any.
    let seconds = parts.next()?.split(':').try_fold(0.0, |sum, part| {
        part.parse::<f64>().ok().map(|part| sum * 60.0 + part)
    })?;
    Some(Usage {
        private: memory,
        working_set: memory,
        processor: Duration::from_secs_f64(seconds),
    })
}
