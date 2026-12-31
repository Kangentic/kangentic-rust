//! Linux, where a window is one of GTK with a number of X11.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gtk::gdk::{EventMask, EventVisibility, EventWindowState, VisibilityState, WindowState};
use gtk::glib::{self, Propagation};
use gtk::prelude::{GtkWindowExt as _, MonitorExt as _, WidgetExt as _, WidgetExtManual as _};
use kangentic_browser_pane::WindowHandle;
use raw_window_handle::{
    HasWindowHandle as _, RawDisplayHandle, RawWindowHandle, XlibDisplayHandle, XlibWindowHandle,
};
use tao::event_loop::{EventLoop, EventLoopBuilder};
use tao::monitor::MonitorHandle;
use tao::platform::unix::{
    EventLoopBuilderExtUnix as _, MonitorHandleExtUnix as _, WindowExtUnix as _,
};
use tao::window::{Window, WindowBuilder};
use tauri_runtime::dpi::{LogicalPosition, LogicalSize, PhysicalRect, Position};
use tauri_runtime::{Error, Result, RuntimeInitArgs};

use crate::cover::{Sight, Watched};

pub fn events<E: 'static>(arguments: RuntimeInitArgs, any_thread: bool) -> EventLoop<E> {
    let mut builder = EventLoopBuilder::<E>::with_user_event();
    builder.with_any_thread(any_thread);
    if let Some(app_id) = arguments.app_id {
        builder.with_app_id(app_id);
    }
    builder.build()
}

/// GTK hands the loop each step of the mouse else, and a burst of them stops it.
pub fn plain(builder: WindowBuilder) -> WindowBuilder {
    use tao::platform::unix::WindowBuilderExtUnix as _;
    builder.with_cursor_moved_event(false)
}

pub fn skip_taskbar(builder: WindowBuilder, skip: bool) -> WindowBuilder {
    use tao::platform::unix::WindowBuilderExtUnix as _;
    builder.with_skip_taskbar(skip)
}

/// It is where the builder put it.
///
/// A window manager gives the keyboard to the app's window at each press, also when a page in it has the keyboard already.
/// The page would lose it for a moment, and that ends a drag and leaves a field. So the window asks for it only while it
/// is not the active one.
pub fn made(window: &Window, _: Option<Position>) {
    window.gtk_window().connect_is_active_notify(|window| {
        window.set_accept_focus(!window.is_active());
    });
}

/// The number that X11 has for a window.
pub fn number_of(window: &Window) -> Option<isize> {
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Xlib(handle)) => Some(handle.window.cast_signed() as isize),
        _ => None,
    }
}

pub fn handle_from(number: isize) -> Option<RawWindowHandle> {
    let number = number.cast_unsigned() as std::ffi::c_ulong;
    Some(RawWindowHandle::Xlib(XlibWindowHandle::new(number)))
}

/// The windows are on the display that `DISPLAY` names, which is what no display at all stands for.
pub fn display() -> RawDisplayHandle {
    RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0))
}

/// Tells `hears` each time that the window is covered whole, or is not any more.
///
/// X11 says it, and it does not count the windows inside of this one. Most desktops of today keep a picture of each window, and then X11
/// calls none covered.
pub fn follow_cover(window: &Window, hears: impl Fn(bool) + 'static) {
    let followed = Rc::new(Followed {
        watched: RefCell::new(Watched::new(hears)),
        sight: Cell::new(Sight::Away),
    });
    let window = window.gtk_window();
    window.add_events(EventMask::VISIBILITY_NOTIFY_MASK);
    window.connect_event(move |_, event| {
        if let Some(event) = event.downcast_ref::<EventVisibility>() {
            let is_covered = event.state() == VisibilityState::FullyObscured;
            followed.see(if is_covered {
                Sight::Covered
            } else {
                Sight::Seen
            });
        } else if minimized(event.downcast_ref()) == Some(true) {
            // X11 says nothing of a window that is not there.
            followed.see(Sight::Away);
        }
        Propagation::Proceed
    });
}

struct Followed {
    watched: RefCell<Watched>,
    sight: Cell<Sight>,
}

impl Followed {
    fn see(self: &Rc<Self>, sight: Sight) {
        self.sight.set(sight);
        self.look();
    }

    fn look(self: &Rc<Self>) {
        let (news, again) = {
            let mut watched = self.watched.borrow_mut();
            let (news, again) = watched.now(self.sight.get(), Instant::now());
            (news.map(|news| (Rc::clone(&watched.hears), news)), again)
        };
        if let Some((hears, is_covered)) = news {
            hears(is_covered);
        }
        if let Some(wait) = again {
            let followed = Rc::clone(self);
            // It rings once, and looks at what holds by then.
            glib::timeout_add_local_once(wait, move || followed.look());
        }
    }
}

/// Whether this event says that the window was minimized, or that it is back.
fn minimized(event: Option<&EventWindowState>) -> Option<bool> {
    let event = event.filter(|event| event.changed_mask().contains(WindowState::ICONIFIED))?;
    Some(event.new_window_state().contains(WindowState::ICONIFIED))
}

/// Tells `hears` each time that the window is minimized, or is back. Its size says nothing of that here.
pub fn follow_minimized(window: &Window, hears: impl Fn(bool) + 'static) {
    window
        .gtk_window()
        .connect_window_state_event(move |_, event| {
            if let Some(is_minimized) = minimized(Some(event)) {
                hears(is_minimized);
            }
            Propagation::Proceed
        });
}

/// What the pages of Chromium lie in.
pub fn handle_of(window: &Window) -> Result<WindowHandle> {
    // It has no number before.
    window.gtk_window().realize();
    number_of(window)
        .map(WindowHandle)
        .ok_or_else(|| Error::CreateWebview("the window is none of X11".into()))
}

/// Whether a window that comes to the front leaves the keyboard to nobody. The browser gives it to one of its pages here.
pub const fn gives_nobody_the_keyboard(_: &Window) -> bool {
    false
}

pub fn is_enabled(window: &Window) -> bool {
    window.gtk_window().is_sensitive()
}

pub fn set_enabled(window: &Window, enabled: bool) {
    window.gtk_window().set_sensitive(enabled);
}

pub fn set_skip_taskbar(window: &Window, skip: bool) {
    // It never fails on Linux.
    drop(window.set_skip_taskbar(skip));
}

pub fn set_badge_count(window: &Window, count: Option<i64>, desktop_file: Option<String>) {
    window.set_badge_count(count, desktop_file);
}

/// The part of a screen that no bar of the desktop covers.
pub fn work_area(monitor: &MonitorHandle) -> PhysicalRect<i32, u32> {
    let free = monitor.gdk_monitor().workarea();
    let scale = monitor.scale_factor();
    let length = |length: i32| u32::try_from(length).unwrap_or_default();
    PhysicalRect {
        position: LogicalPosition::new(free.x(), free.y()).to_physical(scale),
        size: LogicalSize::new(length(free.width()), length(free.height())).to_physical(scale),
    }
}
