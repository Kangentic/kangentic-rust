//! What the helper asks of the system itself: its streams, the windows Chromium made, and who has the keyboard.

#[cfg(target_os = "linux")]
pub(super) use self::linux_system::*;
#[cfg(target_os = "macos")]
pub(super) use self::mac_system::*;
#[cfg(not(target_os = "macos"))]
pub(super) use self::own_program::*;
#[cfg(windows)]
pub(super) use self::windows_system::*;

/// What only differs on macOS, where the app turns Chromium's loop and Chromium outlives a browser.
#[cfg(not(target_os = "macos"))]
mod own_program {
    /// Chromium turns its own loop, and never asks.
    pub(crate) const fn turn_in(_: i64) {}

    /// This program holds one browser.
    pub(crate) const fn run_number() -> u64 {
        0
    }

    pub(crate) fn end(_: u64) {
        cef::quit_message_loop();
    }
}

#[cfg(windows)]
mod windows_system {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::{AsHandle, OwnedHandle};
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::mpsc::{Receiver, TryRecvError};
    use std::time::{Duration, Instant};

    use cef::sys;
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, SetEvent};
    use windows::Win32::UI::WindowsAndMessaging::{
        CWPRETSTRUCT, CallNextHookEx, DestroyWindow, IsChild, IsWindowVisible, MSG,
        MsgWaitForMultipleObjects, PEEK_MESSAGE_REMOVE_TYPE, PM_NOREMOVE, PM_QS_SENDMESSAGE,
        PeekMessageW, QS_SENDMESSAGE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
        SetWindowsHookExW, WH_CALLWNDPROCRET, WM_KILLFOCUS, WM_SETFOCUS,
    };

    use super::super::{on_ui, page};
    use crate::link::PaneId;

    pub(crate) const SWITCHES: [(&str, &str); 0] = [];

    /// The sandbox comes from Chromium's starter program, or is not there.
    pub(crate) const fn has_own_sandbox() -> bool {
        false
    }

    /// The app is not shipped with this program here.
    pub(crate) const fn hear_panics(_: &Path) {}

    /// The streams to the app, without the lock and the buffer Rust puts around them. Nothing else in this program
    /// reads or writes them.
    pub(crate) fn streams() -> io::Result<(File, File)> {
        let input: OwnedHandle = io::stdin().as_handle().try_clone_to_owned()?;
        let output: OwnedHandle = io::stdout().as_handle().try_clone_to_owned()?;
        Ok((input.into(), output.into()))
    }

    pub(crate) fn window(
        handle: isize,
        size: (i32, i32),
    ) -> Option<(sys::cef_window_handle_t, (i32, i32))> {
        Some((sys::HWND(handle as *mut _), size))
    }

    fn native(window: sys::cef_window_handle_t) -> HWND {
        HWND(window.0.cast())
    }

    /// The hook of `watch_focus` hears of every window.
    pub(crate) const fn made(_: sys::cef_window_handle_t) {}

    pub(crate) fn resize(window: sys::cef_window_handle_t, width: i32, height: i32) {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // A window that is gone needs no size.
        // SAFETY: the window is Chromium's own, on this thread.
        let _ = unsafe { SetWindowPos(native(window), None, 0, 0, width, height, flags) };
    }

    /// Whether this window and every one around it are shown.
    pub(crate) fn is_shown(window: sys::cef_window_handle_t) -> bool {
        // SAFETY: the call only reads, and takes any handle.
        unsafe { IsWindowVisible(native(window)) }.as_bool()
    }

    fn destroy(window: sys::cef_window_handle_t) {
        // SAFETY: as in `resize`.
        let _ = unsafe { DestroyWindow(native(window)) };
    }

    /// Take a page's window away, and say whether Chromium does that by itself. Here it would tell the app's own window
    /// to close instead.
    pub(crate) fn end_window(pane: PaneId) -> bool {
        // In a turn of its own, because Chromium is in the middle of a call.
        on_ui(move || {
            if let Some(window) = page::window(pane) {
                destroy(window);
            }
        });
        false
    }

    /// Set when an answer is there.
    fn woken() -> HANDLE {
        static WOKEN: OnceLock<isize> = OnceLock::new();
        let event = WOKEN.get_or_init(|| {
            // SAFETY: an event of this process with no name, that resets itself.
            unsafe { CreateEventW(None, false, false, None) }.map_or(0, |event| event.0 as isize)
        });
        HANDLE(*event as *mut _)
    }

    pub(crate) fn wake() {
        // Without the signal the answer is seen at the next message or at the time limit.
        // SAFETY: the event lives as long as the process.
        let _ = unsafe { SetEvent(woken()) };
    }

    /// Wait for an answer of the app's window thread. That thread may be sending a message to a window of this
    /// one, as it does when the keyboard moves, so those messages go on.
    pub(crate) fn wait_for<T>(answer: &Receiver<T>, limit: Duration) -> Option<T> {
        let end = Instant::now() + limit;
        loop {
            match answer.try_recv() {
                Ok(answer) => return Some(answer),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            let left = end.checked_duration_since(Instant::now())?;
            let left = u32::try_from(left.as_millis()).unwrap_or(u32::MAX);
            let mut message = MSG::default();
            let sent = PEEK_MESSAGE_REMOVE_TYPE(PM_NOREMOVE.0 | PM_QS_SENDMESSAGE.0);
            // SAFETY: the event lives as long as the process, and `message` outlives the call, which runs the
            // messages other threads sent and takes none from the queue.
            unsafe {
                MsgWaitForMultipleObjects(Some(&[woken()]), false, left, QS_SENDMESSAGE);
                // It only says whether a message is there.
                let _ = PeekMessageW(&mut message, None, 0, 0, sent);
            }
        }
    }

    /// Hear when a page gets the keyboard and loses it. Chromium only tells the first.
    pub(crate) fn watch_focus() {
        // Windows refuses a hook of one's own thread only when it has no memory left. The pages
        // work without it, and only who has the keyboard is not told.
        // SAFETY: `focus_moved` lives as long as the program, and hears only of this thread's windows.
        let _ = unsafe {
            SetWindowsHookExW(
                WH_CALLWNDPROCRET,
                Some(focus_moved),
                None,
                GetCurrentThreadId(),
            )
        };
    }

    extern "system" fn focus_moved(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code >= 0 {
            // SAFETY: Windows calls this with a message that lives until it returns.
            let message = unsafe { &*(l.0 as *const CWPRETSTRUCT) };
            if message.message == WM_SETFOCUS || message.message == WM_KILLFOCUS {
                let has = (message.message == WM_SETFOCUS).then_some(message.hwnd);
                let holder = has.unwrap_or(HWND(message.wParam.0 as *mut _)).0 as isize;
                // In a turn of its own, because Chromium is in the middle of a message.
                on_ui(move || tell_focus(HWND(holder as *mut _)));
            }
        }
        // SAFETY: the arguments are passed on unchanged.
        unsafe { CallNextHookEx(None, code, w, l) }
    }

    fn tell_focus(holder: HWND) {
        for (pane, window) in page::all_windows() {
            let window = native(window);
            // SAFETY: the call only reads, and takes any handle.
            let has_focus = window == holder || unsafe { IsChild(window, holder) }.as_bool();
            page::set_focus(pane, has_focus);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_system {
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsFd, OwnedFd};
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::mpsc::Receiver;
    use std::thread;
    use std::time::Duration;

    use cef::sys;
    use kangentic_crash_reports::{Hook, ProgramName};
    use kangentic_run_guard::{RunGuard, TestBox};
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt, EventMask, MapState, Window,
    };
    use x11rb::rust_connection::RustConnection;

    use super::super::{on_ui, page};
    use crate::link::PaneId;

    /// Under Wayland too, through XWayland: Wayland has no window inside the window of another program.
    pub(crate) const SWITCHES: [(&str, &str); 1] = [("ozone-platform", "x11")];

    /// Chromium makes its own sandbox here, from what the system gives every program or from `chrome-sandbox`
    /// beside this one. The test container gives neither.
    pub(crate) fn has_own_sandbox() -> bool {
        TestBox::here().is_err()
    }

    /// Writes each panic of this program down for the app's core, when it reports any. `data_dir` is the folder of the
    /// panes, in the one of the app. A page of the user is in another process, and nothing is written of that.
    pub(crate) fn hear_panics(data_dir: &Path) {
        let guard = data_dir.parent().map(RunGuard::new);
        let Some(Ok(guard)) = guard else { return };
        let is_test_box = || TestBox::here().is_ok();
        if let Some(hook) =
            Hook::of_small_program(ProgramName::Chromium, guard.data_dir(), is_test_box)
        {
            hook.listen();
        }
    }

    /// The streams to the app, without the lock and the buffer Rust puts around them. Nothing else in this program
    /// reads or writes them.
    pub(crate) fn streams() -> io::Result<(File, File)> {
        let input: OwnedFd = io::stdin().as_fd().try_clone_to_owned()?;
        let output: OwnedFd = io::stdout().as_fd().try_clone_to_owned()?;
        Ok((input.into(), output.into()))
    }

    pub(crate) fn window(
        handle: isize,
        size: (i32, i32),
    ) -> Option<(sys::cef_window_handle_t, (i32, i32))> {
        Some((handle.cast_unsigned() as sys::cef_window_handle_t, size))
    }

    fn native(window: sys::cef_window_handle_t) -> Window {
        Window::try_from(window).unwrap_or_default()
    }

    /// A connection beside Chromium's own, for the few things it has no call for.
    fn display() -> Option<&'static RustConnection> {
        static DISPLAY: OnceLock<Option<RustConnection>> = OnceLock::new();
        DISPLAY
            .get_or_init(|| x11rb::connect(None).ok().map(|(display, _)| display))
            .as_ref()
    }

    pub(crate) fn resize(window: sys::cef_window_handle_t, width: i32, height: i32) {
        let length = |length: i32| length.max(1).cast_unsigned();
        let change = ConfigureWindowAux::new()
            .width(length(width))
            .height(length(height));
        if let Some(display) = display() {
            // One that is gone is an error that needs nothing.
            let _ = display
                .configure_window(native(window), &change)
                .map(|changed| changed.check());
        }
    }

    /// Whether this window and every one around it are shown.
    pub(crate) fn is_shown(window: sys::cef_window_handle_t) -> bool {
        let state = display()
            .and_then(|display| display.get_window_attributes(native(window)).ok())
            .and_then(|state| state.reply().ok());
        state.is_some_and(|state| state.map_state == MapState::VIEWABLE)
    }

    /// Take a page's window away, and say whether Chromium does that by itself. Here it does, whatever its header
    /// says of the window around it. It does not notice when anybody else does it, and the page would run on.
    pub(crate) const fn end_window(_: PaneId) -> bool {
        true
    }

    /// `wait_for` hears an answer by itself.
    pub(crate) const fn wake() {}

    /// Wait for an answer of the app's window thread, which never waits for a window of this process.
    pub(crate) fn wait_for<T>(answer: &Receiver<T>, limit: Duration) -> Option<T> {
        answer.recv_timeout(limit).ok()
    }

    /// Hear when the keyboard comes to this window and what is in it, and when it leaves.
    pub(crate) fn made(window: sys::cef_window_handle_t) {
        let change = ChangeWindowAttributesAux::new().event_mask(EventMask::FOCUS_CHANGE);
        if let Some(display) = display() {
            // It fails for a window that is gone, and that one gets no keyboard.
            let _ = display
                .change_window_attributes(native(window), &change)
                .map(|changed| changed.check());
        }
    }

    /// Chromium only tells when a page gets the keyboard, and not when it loses it.
    pub(crate) fn watch_focus() {
        let Some(display) = display() else { return };
        thread::spawn(move || {
            while let Ok(event) = display.wait_for_event() {
                if matches!(event, Event::FocusIn(_) | Event::FocusOut(_)) {
                    on_ui(tell_focus);
                }
            }
        });
    }

    fn tell_focus() {
        let Some(display) = display() else { return };
        let mut holders = Vec::new();
        let mut next = display
            .get_input_focus()
            .ok()
            .and_then(|focus| Some(focus.reply().ok()?.focus));
        // 0 and 1 stand for nobody and for whichever window has the mouse.
        while let Some(holder) = next.filter(|holder| *holder > 1) {
            holders.push(holder);
            next = display
                .query_tree(holder)
                .ok()
                .and_then(|tree| Some(tree.reply().ok()?.parent));
        }
        for (pane, window) in page::all_windows() {
            page::set_focus(pane, holders.contains(&native(window)));
        }
    }
}

/// macOS, where this is the app itself. What touches a view is in `in_app::mac`.
#[cfg(target_os = "macos")]
mod mac_system {
    use cef::sys;

    use super::super::{in_app, on_ui, page};
    use crate::in_app::mac::{engine, views};
    use crate::link::PaneId;

    pub(crate) use engine::{run_number, turn_in, wait_for, wake};
    pub(crate) use views::is_from_nowhere;

    pub(crate) const SWITCHES: [(&str, &str); 0] = [];

    /// The view of a pane, and how large it is in points.
    pub(crate) fn window(
        handle: isize,
        _: (i32, i32),
    ) -> Option<(sys::cef_window_handle_t, (i32, i32))> {
        views::inside(handle).map(|(view, size)| (view.cast(), size))
    }

    /// Chromium makes a page in whole points, and the pane around it can have half of one.
    pub(crate) fn made(window: sys::cef_window_handle_t) {
        views::fill(window.cast());
    }

    /// The app gives pixels. The view around the page has its size in points by now.
    pub(crate) fn resize(window: sys::cef_window_handle_t, _: i32, _: i32) {
        views::fill(window.cast());
    }

    pub(crate) fn is_shown(window: sys::cef_window_handle_t) -> bool {
        views::is_shown(window.cast())
    }

    /// Take a page's view away, and say whether Chromium does that by itself. Here it would tell the app's own window
    /// to close instead. The end of its view is what ends the page.
    pub(crate) fn end_window(pane: PaneId) -> bool {
        // Never inside Chromium, which is in the middle of a call.
        engine::later(move || {
            if let Some(window) = page::window(pane) {
                views::remove(window.cast());
            }
        });
        false
    }

    /// The pages of this browser are gone, or had their time. Chromium stays for the next one.
    pub(crate) fn end(run: u64) {
        // In a turn of its own, because a page can still be on its way out.
        on_ui(move || {
            if engine::rest(run) {
                page::rest();
                in_app::hang_up();
            }
        });
    }

    /// Chromium only tells when a page gets the keyboard, and not when it loses it. So this looks after every turn.
    pub(crate) fn tell_focus() {
        for (pane, window) in page::all_windows() {
            page::set_focus(pane, views::has_keyboard(window.cast()));
        }
    }
}
