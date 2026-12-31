//! Windows, where a window has a handle.

use std::num::NonZeroIsize;

use kangentic_browser_pane::WindowHandle;
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};
use tao::event_loop::{EventLoop, EventLoopBuilder};
use tao::monitor::MonitorHandle;
use tao::platform::windows::{
    EventLoopBuilderExtWindows as _, MonitorHandleExtWindows as _, WindowBuilderExtWindows as _,
    WindowExtWindows as _,
};
use tao::window::{Window, WindowBuilder};
use tauri_runtime::dpi::{PhysicalPosition, PhysicalRect, PhysicalSize, Position};
use tauri_runtime::{Result, RuntimeInitArgs};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, IsWindowEnabled};

mod covered;
mod top_edge;

pub use covered::follow_cover;

/// A minimized window takes another size, and that is heard of already.
pub fn follow_minimized(_: &Window, _: impl Fn(bool) + 'static) {}

/// The class that Tauri's own runtime gives its windows.
const CLASS: &str = "Tauri Window";

pub fn events<E: 'static>(arguments: RuntimeInitArgs, any_thread: bool) -> EventLoop<E> {
    let mut builder = EventLoopBuilder::<E>::with_user_event();
    builder.with_any_thread(any_thread);
    if let Some(hook) = arguments.msg_hook {
        builder.with_msg_hook(hook);
    }
    builder.build()
}

pub fn plain(builder: WindowBuilder) -> WindowBuilder {
    builder.with_window_classname(CLASS)
}

pub fn skip_taskbar(builder: WindowBuilder, skip: bool) -> WindowBuilder {
    builder.with_skip_taskbar(skip)
}

/// It is where the builder put it.
pub fn made(window: &Window, _: Option<Position>) {
    top_edge::follow(window);
}

fn handle(window: &Window) -> HWND {
    HWND(window.hwnd() as *mut _)
}

pub fn number_of(window: &Window) -> Option<isize> {
    Some(window.hwnd()).filter(|number| *number != 0)
}

pub fn handle_from(number: isize) -> Option<RawWindowHandle> {
    let number = NonZeroIsize::new(number)?;
    Some(RawWindowHandle::Win32(Win32WindowHandle::new(number)))
}

pub fn display() -> RawDisplayHandle {
    RawDisplayHandle::Windows(WindowsDisplayHandle::new())
}

/// What the pages of Chromium lie in.
#[expect(clippy::unnecessary_wraps, reason = "it can fail on Linux")]
pub fn handle_of(window: &Window) -> Result<WindowHandle> {
    Ok(WindowHandle(window.hwnd()))
}

/// Whether a window that comes to the front leaves the keyboard to nobody. Windows gives it to the window itself, and the
/// page lies in a window of the browser's inside that one.
pub fn gives_nobody_the_keyboard(window: &Window) -> bool {
    // SAFETY: the call only reads, and this is the thread of the windows.
    unsafe { GetFocus() == handle(window) }
}

pub fn is_enabled(window: &Window) -> bool {
    // SAFETY: the call only reads, and takes any handle.
    unsafe { IsWindowEnabled(handle(window)) }.as_bool()
}

pub fn set_enabled(window: &Window, enabled: bool) {
    // The answer is only how it was before.
    // SAFETY: the window is of this thread.
    let _ = unsafe { EnableWindow(handle(window), enabled) };
}

pub fn set_skip_taskbar(window: &Window, skip: bool) {
    // It fails when the desktop has no taskbar, and then there is nothing to skip.
    drop(window.set_skip_taskbar(skip));
}

/// Windows shows a picture over the button instead: `set_overlay_icon`.
pub fn set_badge_count(_: &Window, _: Option<i64>, _: Option<String>) {}

/// The part of a screen that the taskbar leaves free.
pub fn work_area(monitor: &MonitorHandle) -> PhysicalRect<i32, u32> {
    let mut about = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `about` outlives the call and says how large it is. A screen that is gone is an error.
    let is_there = unsafe { GetMonitorInfoW(HMONITOR(monitor.hmonitor() as *mut _), &mut about) };
    if !is_there.as_bool() {
        return PhysicalRect {
            position: monitor.position(),
            size: monitor.size(),
        };
    }
    let free = about.rcWork;
    PhysicalRect {
        position: PhysicalPosition::new(free.left, free.top),
        size: PhysicalSize::new(
            (free.right - free.left).cast_unsigned(),
            (free.bottom - free.top).cast_unsigned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use tauri_runtime::Icon;
    use tauri_runtime::window::WindowBuilder as _;
    use tauri_utils::config::WindowConfig;
    use windows::Win32::UI::WindowsAndMessaging::{
        GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetParent, GetWindow, GetWindowLongPtrW,
        WS_EX_NOREDIRECTIONBITMAP,
    };

    use super::*;
    use crate::builder::Builder;

    fn class_of(window: &Window) -> String {
        let mut name = [0; 64];
        // SAFETY: it only reads, and `name` outlives the call.
        let length = unsafe { GetClassNameW(handle(window), &mut name) };
        String::from_utf16_lossy(&name[..usize::try_from(length).unwrap()])
    }

    // runs-here: its windows are never on the screen, and go with the test
    #[test]
    fn a_window_is_made_as_the_app_describes_it() {
        let events = events::<()>(RuntimeInitArgs::default(), true);
        let config = WindowConfig {
            visible: false,
            decorations: false,
            drag_drop_enabled: false,
            width: 300.0,
            height: 200.0,
            window_classname: Some("AnotherClass".to_owned()),
            ..WindowConfig::default()
        };
        let window = Builder::with_config(&config).build(&events).unwrap();
        assert_eq!(class_of(&window), "AnotherClass");
        assert!(!window.is_decorated() && !window.is_visible());

        let icon = Icon {
            rgba: vec![255; 16].into(),
            width: 2,
            height: 2,
        };
        let small = || Builder::new().visible(false).skip_taskbar(true);
        let small = |change: fn(Builder, HWND) -> Builder| {
            change(small(), handle(&window)).build(&events).unwrap()
        };
        let over = small(|builder, owner| builder.owner(owner).no_redirection_bitmap(true));
        let inside = small(Builder::parent);
        assert_eq!(class_of(&over), CLASS);
        // SAFETY: these only read, and all three windows are of this thread.
        unsafe {
            assert_eq!(GetWindow(handle(&over), GW_OWNER), Ok(handle(&window)));
            assert_eq!(GetParent(handle(&inside)), Ok(handle(&window)));
            let style = GetWindowLongPtrW(handle(&over), GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_EX_NOREDIRECTIONBITMAP.0, 0);
        }
        assert!(Builder::new().icon(icon).unwrap().has_icon());
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn a_window_is_known_by_its_number_and_can_be_turned_off() {
        let events = events::<()>(RuntimeInitArgs::default(), true);
        let window = Builder::new().visible(false).build(&events).unwrap();
        let number = number_of(&window).unwrap();
        assert_eq!(handle_of(&window).unwrap(), WindowHandle(number));
        let Some(RawWindowHandle::Win32(known)) = handle_from(number) else {
            panic!("it has no handle");
        };
        assert_eq!(known.hwnd.get(), number);
        assert!(handle_from(0).is_none());
        for enabled in [false, true] {
            set_enabled(&window, enabled);
            assert_eq!(is_enabled(&window), enabled);
        }
        // Only a window that is shown has the keyboard.
        assert!(!gives_nobody_the_keyboard(&window));
    }

    // runs-here: it only asks which screens there are
    #[test]
    fn the_free_part_of_a_screen_lies_on_that_screen() {
        let events = events::<()>(RuntimeInitArgs::default(), true);
        for monitor in events.available_monitors() {
            let (free, corner, size) = (work_area(&monitor), monitor.position(), monitor.size());
            assert!(free.size.width > 0 && free.size.height > 0);
            assert!(free.position.x >= corner.x && free.position.y >= corner.y);
            assert!(free.size.width <= size.width && free.size.height <= size.height);
        }
    }
}
