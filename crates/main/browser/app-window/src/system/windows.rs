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

mod top_edge;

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
