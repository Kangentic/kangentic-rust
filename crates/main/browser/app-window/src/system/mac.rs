//! macOS, where a window is an `NSWindow`. Written without a Mac: it compiles, and nobody has seen it run.

use std::ffi::c_void;
use std::ptr::NonNull;

use kangentic_browser_pane::WindowHandle;
use objc2_app_kit::{NSResponder, NSScreen, NSWindow};
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use tao::event_loop::{EventLoop, EventLoopBuilder};
use tao::monitor::MonitorHandle;
use tao::platform::macos::{
    ActivationPolicy as LibraryPolicy, MonitorHandleExtMacOS as _, WindowBuilderExtMacOS as _,
    WindowExtMacOS as _,
};
use tao::window::{Window, WindowBuilder};
use tauri_runtime::dpi::{LogicalSize, PhysicalRect, Position};
use tauri_runtime::{ActivationPolicy, Result, RuntimeInitArgs};
use tauri_utils::TitleBarStyle;

/// The windows are always on the main thread here.
pub fn events<E: 'static>(_: RuntimeInitArgs, _: bool) -> EventLoop<E> {
    EventLoopBuilder::<E>::with_user_event().build()
}

/// macOS would else put a second window into the first one, as a tab.
pub fn plain(builder: WindowBuilder) -> WindowBuilder {
    title_bar(builder, TitleBarStyle::Visible).with_automatic_window_tabbing(false)
}

/// macOS has no taskbar.
pub fn skip_taskbar(builder: WindowBuilder, _: bool) -> WindowBuilder {
    builder
}

/// Whether the title bar lets the page through, and whether the page lies under it.
const fn parts_of(style: TitleBarStyle) -> (bool, bool) {
    match style {
        TitleBarStyle::Transparent => (true, false),
        TitleBarStyle::Overlay => (true, true),
        _ => (false, true),
    }
}

pub fn title_bar(builder: WindowBuilder, style: TitleBarStyle) -> WindowBuilder {
    let (is_transparent, is_over_page) = parts_of(style);
    builder
        .with_titlebar_transparent(is_transparent)
        .with_fullsize_content_view(is_over_page)
}

pub fn set_title_bar(window: &Window, style: TitleBarStyle) {
    let (is_transparent, is_over_page) = parts_of(style);
    window.set_titlebar_transparent(is_transparent);
    window.set_fullsize_content_view(is_over_page);
}

/// The library takes the place of a new window for that of its page, so it is told once more.
pub fn made(window: &Window, position: Option<Position>) {
    if let Some(position) = position.filter(|_| window.fullscreen().is_none()) {
        window.set_outer_position(position);
    }
}

/// The address of the view that fills a window.
pub fn number_of(window: &Window) -> Option<isize> {
    Some(window.ns_view() as isize).filter(|address| *address != 0)
}

pub fn handle_from(number: isize) -> Option<RawWindowHandle> {
    let view = NonNull::new(number as *mut c_void)?;
    Some(RawWindowHandle::AppKit(AppKitWindowHandle::new(view)))
}

pub fn display() -> RawDisplayHandle {
    RawDisplayHandle::AppKit(AppKitDisplayHandle::new())
}

/// Nobody has seen yet what Chromium does in a covered window here.
pub fn follow_cover(_: &Window, _: impl Fn(bool) + 'static) {}

/// The same for a minimized one.
pub fn follow_minimized(_: &Window, _: impl Fn(bool) + 'static) {}

/// What the pages of Chromium lie in.
#[expect(clippy::unnecessary_wraps, reason = "it can fail on Linux")]
pub fn handle_of(window: &Window) -> Result<WindowHandle> {
    Ok(WindowHandle(window.ns_window() as isize))
}

/// Whether a window that comes to the front leaves the keyboard to nobody, as a new one does. macOS gives it back to what
/// had it before.
pub fn gives_nobody_the_keyboard(window: &Window) -> bool {
    // SAFETY: the library holds its window while there is a reference to it, and this runs on the main thread.
    let Some(window) = (unsafe { window.ns_window().cast::<NSWindow>().as_ref() }) else {
        return false;
    };
    let view = window.contentView();
    let view = view.as_deref().map(|view| -> &NSResponder { view });
    window.firstResponder().is_none_or(|holder| {
        holder.downcast_ref::<NSWindow>().is_some()
            || view.is_some_and(|view| std::ptr::eq(view, &raw const *holder))
    })
}

/// A window of macOS cannot be switched off. The app never asks for it.
pub const fn is_enabled(_: &Window) -> bool {
    true
}

pub const fn set_enabled(_: &Window, _: bool) {}

pub const fn set_skip_taskbar(_: &Window, _: bool) {}

pub fn set_badge_count(window: &Window, count: Option<i64>, _: Option<String>) {
    window.set_badge_label(count.map(|count| count.to_string()));
}

pub const fn policy_of(policy: ActivationPolicy) -> LibraryPolicy {
    match policy {
        ActivationPolicy::Accessory => LibraryPolicy::Accessory,
        ActivationPolicy::Prohibited => LibraryPolicy::Prohibited,
        _ => LibraryPolicy::Regular,
    }
}

/// The part of a screen that neither the menu bar nor the Dock covers.
pub fn work_area(monitor: &MonitorHandle) -> PhysicalRect<i32, u32> {
    let screen = monitor.ns_screen().map(<*mut c_void>::cast::<NSScreen>);
    // SAFETY: the library hands out a screen that it holds, and only on the main thread, where this runs.
    let Some(screen) = screen.and_then(|screen| unsafe { screen.as_ref() }) else {
        return PhysicalRect {
            position: monitor.position(),
            size: monitor.size(),
        };
    };
    let (whole, free) = (screen.frame(), screen.visibleFrame());
    let scale = monitor.scale_factor();
    let mut position = monitor.position().to_logical::<f64>(scale);
    position.x += free.origin.x - whole.origin.x;
    // macOS counts from the bottom.
    position.y += (whole.origin.y + whole.size.height) - (free.origin.y + free.size.height);
    PhysicalRect {
        position: position.to_physical(scale),
        size: LogicalSize::new(free.size.width, free.size.height).to_physical(scale),
    }
}
