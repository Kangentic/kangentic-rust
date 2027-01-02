//! What the helper asks of the system itself: its streams, the windows Chromium made, and who has the keyboard.

#[cfg(target_os = "linux")]
use self::linux_system::is_held;
#[cfg(target_os = "linux")]
pub(super) use self::linux_system::*;
#[cfg(target_os = "macos")]
pub(super) use self::mac_system::*;
#[cfg(not(target_os = "macos"))]
pub(super) use self::own_program::*;
#[cfg(windows)]
use self::windows_system::is_held;
#[cfg(windows)]
pub(super) use self::windows_system::*;

/// Only Windows lets a page that comes back take the front.
#[cfg(not(windows))]
pub(super) const fn hold_front(_: bool) {}

/// What only differs on macOS, where the app turns Chromium's loop and Chromium outlives a browser.
#[cfg(not(target_os = "macos"))]
mod own_program {
    use std::path::Path;
    use std::thread;
    use std::time::{Duration, Instant};

    use kangentic_crash_reports::{Hook, ProgramName};
    use kangentic_run_guard::{RunGuard, TestBox};

    use super::is_held;

    /// Chromium turns its own loop, and never asks.
    pub(crate) const fn turn_in(_: i64) {}

    /// This program holds one browser.
    pub(crate) const fn run_number() -> u64 {
        0
    }

    pub(crate) fn end(_: u64) {
        cef::quit_message_loop();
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

    /// How long the browser of the app's last run may take to end.
    const LAST_LIMIT: Duration = Duration::from_secs(10);

    /// Chromium starts on no folder that another one still has. The app can be back before its last browser has ended, as
    /// after a crash of it.
    pub(crate) fn wait_for_the_last(data_dir: &Path) {
        wait_while_held(data_dir, LAST_LIMIT);
    }

    pub(super) fn wait_while_held(data_dir: &Path, limit: Duration) {
        let end = Instant::now() + limit;
        while is_held(data_dir) && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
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
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, SetEvent};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
    use windows::Win32::UI::WindowsAndMessaging::{
        CWPRETSTRUCT, CallNextHookEx, DestroyWindow, GW_CHILD, GWL_STYLE, GetClientRect, GetWindow,
        GetWindowLongPtrW, IsChild, IsWindowVisible, LSFW_LOCK, LSFW_UNLOCK,
        LockSetForegroundWindow, MSG, MsgWaitForMultipleObjects, PEEK_MESSAGE_REMOVE_TYPE,
        PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW, QS_SENDMESSAGE, SW_HIDE, SW_SHOWNOACTIVATE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, SetWindowsHookExW, ShowWindow, WH_CALLWNDPROCRET, WM_KILLFOCUS, WM_SETFOCUS,
        WS_THICKFRAME,
    };

    use super::super::{ground, on_ui, page};
    use crate::link::PaneId;

    pub(crate) const SWITCHES: [(&str, &str); 0] = [];

    /// The sandbox comes from Chromium's starter program, or is not there.
    pub(crate) const fn has_own_sandbox() -> bool {
        false
    }

    /// Whether a browser that still runs has the folder. Chromium keeps a file open there and lets nobody else write it. Windows
    /// takes the file away with the process, also after a crash.
    pub(super) fn is_held(data_dir: &Path) -> bool {
        const ERROR_SHARING_VIOLATION: i32 = 32;
        let lock = File::options().write(true).open(data_dir.join("lockfile"));
        lock.is_err_and(|error| error.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
    }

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

    /// Chromium gives the keyboard to each page that comes back after a crash, and brings the app to the front for it. Nobody can answer
    /// that. Windows only does it for a program that may take the front, and the same ones may lock it. A person who clicks or
    /// presses Alt opens the lock.
    pub(crate) fn hold_front(holds: bool) {
        let how = if holds { LSFW_LOCK } else { LSFW_UNLOCK };
        // It fails for a program that may not take the front. Then there is nothing to hold.
        // SAFETY: the call takes no pointer.
        let _ = unsafe { LockSetForegroundWindow(how) };
    }

    fn native(window: sys::cef_window_handle_t) -> HWND {
        HWND(window.0.cast())
    }

    /// Chromium's window of a page has edges to pull it by, though it lies inside another one. Windows makes such a window no larger
    /// than the screen, and the page an agent works in may be. So the edges go, and it gets the size it was made with.
    pub(crate) fn made(window: sys::cef_window_handle_t) {
        let around = native(window);
        // SAFETY: both windows are Chromium's own, on this thread, and `inside` outlives the call. A call that fails leaves the window
        // as it was, and then only a page larger than the screen is cut.
        unsafe {
            let Ok(page) = GetWindow(around, GW_CHILD) else {
                return;
            };
            let style = GetWindowLongPtrW(page, GWL_STYLE) & !(WS_THICKFRAME.0 as isize);
            SetWindowLongPtrW(page, GWL_STYLE, style);
            let mut inside = RECT::default();
            if GetClientRect(around, &mut inside).is_ok() {
                let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
                // The page then keeps the size of the screen until its next change of size.
                let _ = SetWindowPos(page, None, 0, 0, inside.right, inside.bottom, flags);
            }
        }
    }

    /// The color of the page's own window until the page has a picture.
    pub(crate) fn give_ground(window: sys::cef_window_handle_t, color: [u8; 3], has_begun: bool) {
        // SAFETY: the call only reads, and takes any window.
        if let Ok(page) = unsafe { GetWindow(native(window), GW_CHILD) } {
            ground::give(page, color, has_begun);
        }
    }

    /// The page's program begins. From now on Chromium paints the page's window.
    pub(crate) fn page_begins(window: sys::cef_window_handle_t) {
        // SAFETY: the call only reads, and takes any window.
        if let Ok(page) = unsafe { GetWindow(native(window), GW_CHILD) } {
            ground::begins(page);
        }
    }

    pub(crate) fn resize(window: sys::cef_window_handle_t, width: i32, height: i32) {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // A window that is gone needs no size.
        // SAFETY: the window is Chromium's own, on this thread.
        let _ = unsafe { SetWindowPos(native(window), None, 0, 0, width, height, flags) };
    }

    /// Hide the page's own window, or show it. Chromium tells a page that it is hidden for this one alone: it does not look at the
    /// windows around it, which are the app's.
    pub(crate) fn rest(window: sys::cef_window_handle_t, rests: bool) {
        let how = if rests { SW_HIDE } else { SW_SHOWNOACTIVATE };
        // SAFETY: both windows are Chromium's own, on this thread.
        unsafe {
            if let Ok(page) = GetWindow(native(window), GW_CHILD) {
                // It answers whether the window was shown before.
                let _ = ShowWindow(page, how);
            }
        }
    }

    /// How large the screen of this window draws, and 1 for a window that is gone.
    pub(crate) fn scale_of(window: sys::cef_window_handle_t) -> f64 {
        // SAFETY: the call only reads, and takes any handle.
        let dots = unsafe { GetDpiForWindow(native(window)) };
        if dots == 0 {
            1.0
        } else {
            f64::from(dots) / 96.0
        }
    }

    /// Whether somebody holds Ctrl on the keyboard now.
    pub(crate) fn holds_control() -> bool {
        // SAFETY: the call only reads. A number below 0 means that the key is down.
        unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0 }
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

    #[cfg(test)]
    mod tests {
        use std::os::windows::fs::OpenOptionsExt;
        use std::path::Path;
        use std::thread;
        use std::time::{Duration, Instant};

        use super::super::own_program::wait_while_held;
        use super::{File, is_held};

        /// The file of a browser that runs, opened as Chromium does.
        fn browser_on(folder: &Path) -> File {
            const FILE_SHARE_READ: u32 = 1;
            let mut as_chromium_does = File::options();
            as_chromium_does.write(true).create(true).truncate(true);
            as_chromium_does.share_mode(FILE_SHARE_READ);
            as_chromium_does.open(folder.join("lockfile")).unwrap()
        }

        #[test]
        fn a_folder_is_held_while_a_browser_has_its_file_and_not_by_one_left_behind() {
            let folder = tempfile::tempdir().unwrap();
            assert!(!is_held(folder.path()));
            let browser = browser_on(folder.path());
            assert!(is_held(folder.path()));
            drop(browser);
            assert!(!is_held(folder.path()));
        }

        #[test]
        fn a_start_waits_for_the_last_browser_and_not_for_ever() {
            let folder = tempfile::tempdir().unwrap();
            let browser = browser_on(folder.path());
            let limit = Duration::from_millis(60);
            let start = Instant::now();
            wait_while_held(folder.path(), limit);
            assert!(start.elapsed() >= limit);
            assert!(is_held(folder.path()));

            let ends = thread::spawn(move || {
                thread::sleep(Duration::from_millis(60));
                drop(browser);
            });
            let start = Instant::now();
            wait_while_held(folder.path(), Duration::from_secs(30));
            assert!(start.elapsed() < Duration::from_secs(30));
            assert!(!is_held(folder.path()));
            ends.join().unwrap();
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_system {
    mod drops;

    use std::cell::RefCell;
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsFd, OwnedFd};
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::mpsc::Receiver;
    use std::thread;
    use std::time::Duration;

    use cef::{ImplDisplay, sys};
    use kangentic_run_guard::TestBox;
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xinput::{self, ConnectionExt as _, Device, XIEventMask};
    use x11rb::protocol::xproto::{
        AtomEnum, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt, EventMask,
        InputFocus, KeyButMask, MapState, PropMode, Window,
    };
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    use super::super::{on_ui, page};
    use crate::link::PaneId;

    /// Under Wayland too, through XWayland: Wayland has no window inside the window of another program.
    pub(crate) const SWITCHES: [(&str, &str); 1] = [("ozone-platform", "x11")];

    /// Chromium makes its own sandbox here, from what the system gives every program or from `chrome-sandbox`
    /// beside this one. The test container gives neither.
    pub(crate) fn has_own_sandbox() -> bool {
        TestBox::here().is_err()
    }

    /// Whether a program of this name has the folder. Chromium writes `<computer>-<process>` into a link there, and a link
    /// that a crash left behind can name a process that is another program by now.
    pub(super) fn is_held(data_dir: &Path) -> bool {
        let name = |process: &str| std::fs::read(format!("/proc/{process}/comm")).ok();
        let holder = std::fs::read_link(data_dir.join("SingletonLock")).ok();
        let holder = holder.as_deref().and_then(Path::to_str);
        let process = holder.and_then(|holder| holder.rsplit('-').next());
        process
            .and_then(name)
            .is_some_and(|holder| name("self") == Some(holder))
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

    /// Say of a page's window that it is minimized, or that it is not. CEF hands that on to Chromium's own window inside, whose page then
    /// draws nothing. An empty list wakes it, and none at all would not be handed on.
    pub(crate) fn rest(window: sys::cef_window_handle_t, rests: bool) {
        let Some(display) = display() else { return };
        let atom = |name: &[u8]| Some(display.intern_atom(false, name).ok()?.reply().ok()?.atom);
        let atoms = (atom(b"_NET_WM_STATE"), atom(b"_NET_WM_STATE_HIDDEN"));
        let (Some(state), Some(hidden)) = atoms else {
            return;
        };
        let says: &[u32] = if rests { &[hidden] } else { &[] };
        let window = native(window);
        // One that is gone is an error that needs nothing.
        let _ = display
            .change_property32(PropMode::REPLACE, window, state, AtomEnum::ATOM, says)
            .map(|changed| changed.check());
    }

    /// How large the screen draws. X11 has one scale for all of them.
    pub(crate) fn scale_of(_: sys::cef_window_handle_t) -> f64 {
        cef::display_get_primary().map_or(1.0, |screen| screen.device_scale_factor().into())
    }

    /// Whether somebody holds Ctrl on the keyboard now.
    pub(crate) fn holds_control() -> bool {
        let held = |display: &RustConnection| {
            let root = display.setup().roots.first()?.root;
            let pointer = display.query_pointer(root).ok()?.reply().ok()?;
            Some(pointer.mask.contains(KeyButMask::CONTROL))
        };
        display().and_then(held).unwrap_or_default()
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

    /// The windows around this one, without the screen's own.
    fn around(window: Window) -> Vec<Window> {
        let mut found = Vec::new();
        let mut next = Some(window);
        while let Some(tree) = next.and_then(|window| {
            let tree = display()?.query_tree(window).ok()?.reply().ok()?;
            (tree.parent != tree.root && tree.parent > 1).then_some(tree)
        }) {
            found.push(tree.parent);
            next = Some(tree.parent);
        }
        found
    }

    /// The window that has the keyboard, and those around it up to the screen's own.
    fn holders() -> Vec<Window> {
        let Some(display) = display() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut next = display
            .get_input_focus()
            .ok()
            .and_then(|focus| Some(focus.reply().ok()?.focus));
        // 0 and 1 stand for nobody and for whichever window has the mouse.
        while let Some(holder) = next.filter(|holder| *holder > 1) {
            found.push(holder);
            next = display
                .query_tree(holder)
                .ok()
                .and_then(|tree| Some(tree.reply().ok()?.parent));
        }
        found
    }

    /// A window manager gives the keyboard to the app's window at each press. One of the pages takes it from there.
    pub(crate) fn watch_around(window: sys::cef_window_handle_t) {
        let change = ChangeWindowAttributesAux::new().event_mask(EventMask::FOCUS_CHANGE);
        let Some(display) = display() else { return };
        for window in around(native(window)) {
            // It fails for a window that is gone, and that one gets no keyboard.
            let _ = display
                .change_window_attributes(window, &change)
                .map(|changed| changed.check());
        }
        // It may have the keyboard already.
        on_ui(tell_focus);
    }

    thread_local! {
        /// The pages that somebody pressed or that the app gave the keyboard, the latest last.
        static LATEST: RefCell<Vec<PaneId>> = const { RefCell::new(Vec::new()) };
    }

    fn note(pane: PaneId) {
        LATEST.with(|latest| {
            let mut latest = latest.borrow_mut();
            latest.retain(|known| *known != pane && page::with(*known, |_| ()).is_some());
            latest.push(pane);
        });
    }

    /// The app wants the keyboard in this page. While another program has it, the page only gets it once the app's window
    /// does.
    pub(crate) fn give_keyboard(pane: PaneId, window: sys::cef_window_handle_t) {
        note(pane);
        let window_of_app = around(native(window));
        if holders()
            .iter()
            .any(|holder| window_of_app.contains(holder))
        {
            take_keyboard(pane, window);
        }
    }

    /// Chromium asks the window manager for the keyboard, which does not know a window inside another one.
    fn take_keyboard(pane: PaneId, window: sys::cef_window_handle_t) {
        let Some(display) = display() else { return };
        note(pane);
        let mut holder = native(window);
        while let Some(inner) = display
            .query_tree(holder)
            .ok()
            .and_then(|tree| tree.reply().ok()?.children.last().copied())
        {
            holder = inner;
        }
        // It fails for a page that is gone or out of sight, and nobody types into that one.
        let _ = display
            .set_input_focus(InputFocus::PARENT, holder, x11rb::CURRENT_TIME)
            .map(|given| given.check());
    }

    /// Hear when the keyboard comes to this window and what is in it, and when it leaves. And take what is dropped on it.
    pub(crate) fn made(window: sys::cef_window_handle_t) {
        let change = ChangeWindowAttributesAux::new().event_mask(EventMask::FOCUS_CHANGE);
        if let Some(display) = display() {
            // It fails for a window that is gone, and that one gets no keyboard.
            let _ = display
                .change_window_attributes(native(window), &change)
                .map(|changed| changed.check());
            drops::stand_before(display, &around(native(window)));
        }
    }

    /// Hear of each press of a person's mouse, wherever it is. What an agent presses in a page is none.
    fn watch_presses(display: &RustConnection) -> Option<()> {
        display.xinput_xi_query_version(2, 2).ok()?.reply().ok()?;
        let presses = xinput::EventMask {
            deviceid: Device::ALL_MASTER.into(),
            mask: vec![XIEventMask::RAW_BUTTON_PRESS],
        };
        for screen in &display.setup().roots {
            display
                .xinput_xi_select_events(screen.root, std::slice::from_ref(&presses))
                .ok()?
                .check()
                .ok()?;
        }
        Some(())
    }

    /// Chromium only tells when a page gets the keyboard, and not when it loses it.
    pub(crate) fn watch_focus() {
        /// The numbers from here on are the wheel's.
        const WHEEL: u32 = 4;
        let Some(display) = display() else { return };
        // A screen without XInput 2.2 tells of no press. Then the page that had the keyboard last keeps it.
        let _ = watch_presses(display);
        thread::spawn(move || {
            while let Ok(event) = display.wait_for_event() {
                match event {
                    Event::FocusIn(_) | Event::FocusOut(_) => on_ui(tell_focus),
                    Event::XinputRawButtonPress(press) if press.detail < WHEEL => {
                        // Now, because the mouse can be elsewhere before Chromium has time.
                        let windows = under_the_mouse();
                        on_ui(move || pressed(&windows));
                    }
                    Event::ClientMessage(message) => on_ui(move || drops::heard(&message)),
                    _ => {}
                }
            }
        });
    }

    /// The windows under the mouse, from the outermost to the innermost.
    fn under_the_mouse() -> Vec<Window> {
        let under = |window: Window| {
            let pointer = display()?.query_pointer(window).ok()?.reply().ok()?;
            Some(pointer.child).filter(|child| *child != x11rb::NONE)
        };
        let screens = display().map(|display| &display.setup().roots);
        let mut found = Vec::new();
        for screen in screens.into_iter().flatten() {
            let mut next = under(screen.root);
            while let Some(window) = next {
                found.push(window);
                next = under(window);
            }
        }
        found
    }

    /// Somebody pressed the mouse over these. The page among them takes the keyboard, and what lies over a page is none.
    fn pressed(under: &[Window]) {
        let windows = page::all_windows();
        let page = under.iter().find_map(|window| {
            let mut pages = windows.iter();
            pages.find(|(_, page)| native(*page) == *window)
        });
        if let Some((pane, page)) = page {
            take_keyboard(*pane, *page);
        }
    }

    /// Whether a window around this one has the keyboard, or the hidden one that GTK keeps beside the page for it.
    fn is_beside(holders: &[Window], window: Window) -> bool {
        let around = around(window);
        holders.iter().take(2).any(|holder| around.contains(holder)) && !holders.contains(&window)
    }

    fn tell_focus() {
        let holders = holders();
        let windows = page::all_windows();
        let beside: Vec<PaneId> = windows
            .iter()
            .filter(|(_, window)| is_beside(&holders, native(*window)))
            .filter(|(pane, window)| page::is_own(*pane) || is_shown(*window))
            .map(|(pane, _)| *pane)
            .collect();
        let own = beside.iter().copied().find(|pane| page::is_own(*pane));
        // The app's window has it. The page that had it last takes it, and else the app's own.
        let takes = own.map(|own| LATEST.with(|latest| latest_of(&latest.borrow(), &beside, own)));
        for (pane, window) in windows {
            if takes == Some(pane) {
                take_keyboard(pane, window);
            } else {
                page::set_focus(pane, holders.contains(&native(window)));
            }
        }
    }

    fn latest_of(latest: &[PaneId], beside: &[PaneId], own: PaneId) -> PaneId {
        let mut latest = latest.iter().rev().copied();
        latest.find(|pane| beside.contains(pane)).unwrap_or(own)
    }

    #[cfg(test)]
    mod tests {
        use super::{is_held, latest_of};

        #[test]
        fn a_folder_is_held_by_a_browser_that_runs_and_by_no_link_of_an_old_one() {
            let folder = tempfile::tempdir().unwrap();
            assert!(!is_held(folder.path()));
            let lock = folder.path().join("SingletonLock");
            // This test has its own name. Process 1 has another one, and the last number is nobody's.
            for (process, held) in [(std::process::id(), true), (1, false), (u32::MAX, false)] {
                std::os::unix::fs::symlink(format!("my-computer-{process}"), &lock).unwrap();
                assert_eq!(is_held(folder.path()), held, "{process}");
                std::fs::remove_file(&lock).unwrap();
            }
        }

        #[test]
        fn the_page_that_had_the_keyboard_last_gets_it_back() {
            const OWN: u64 = 1;
            assert_eq!(latest_of(&[], &[OWN, 2], OWN), OWN);
            assert_eq!(latest_of(&[OWN, 2], &[OWN, 2], OWN), 2);
            assert_eq!(latest_of(&[2, OWN], &[OWN, 2], OWN), OWN);
            // One that is hidden, or in another window, does not.
            assert_eq!(latest_of(&[OWN, 3, 2], &[OWN, 3], OWN), 3);
            assert_eq!(latest_of(&[2], &[OWN, 3], OWN), OWN);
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

    /// Nobody asks for it here.
    pub(crate) const fn rest(_: sys::cef_window_handle_t, _: bool) {}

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
