//! The Windows calls: power requests, and showing a window minimized without giving it the focus.

use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Power::{
    POWER_REQUEST_TYPE, PowerClearRequest, PowerCreateRequest, PowerRequestExecutionRequired,
    PowerRequestSystemRequired, PowerSetRequest,
};
use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, SW_SHOWMINNOACTIVE, SetWindowLongPtrW, ShowWindow,
    WS_EX_NOACTIVATE,
};
use windows::core::PWSTR;

use super::NativeCallError;
use super::stay_awake::{Hold, PowerRequest, PowerRequests, PowerSaveBlocker, STAY_AWAKE_REASON};

/// Requests that keep the system on.
pub(super) struct SystemRequired;

struct Request {
    handle: OwnedHandle,
    kind: POWER_REQUEST_TYPE,
}

impl Request {
    fn create(kind: POWER_REQUEST_TYPE) -> Result<Self, NativeCallError> {
        let mut reason: Vec<u16> = STAY_AWAKE_REASON.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(reason.as_mut_ptr()),
            },
        };
        // SAFETY: the context and its text, which ends in a zero, outlive the call. Windows copies the text.
        let handle = unsafe { PowerCreateRequest(&raw const context) }
            // The original hands the bad handle on, so its report names the call that refuses it.
            .map_err(|_| NativeCallError("PowerSetRequest failed"))?;
        // SAFETY: the call made this handle for us, and nothing else has it.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        Ok(Self { handle, kind })
    }
}

impl PowerRequests for SystemRequired {
    fn create(&self) -> Result<Box<dyn PowerRequest>, NativeCallError> {
        Ok(Box::new(Request::create(PowerRequestSystemRequired)?))
    }
}

impl PowerRequest for Request {
    fn set(&self) -> Result<(), NativeCallError> {
        // SAFETY: the handle is an open power request.
        unsafe { PowerSetRequest(HANDLE(self.handle.as_raw_handle()), self.kind) }
            .map_err(|_| NativeCallError("PowerSetRequest failed"))
    }

    fn clear(&self) -> Result<(), NativeCallError> {
        // SAFETY: the handle is an open power request.
        unsafe { PowerClearRequest(HANDLE(self.handle.as_raw_handle()), self.kind) }
            .map_err(|_| NativeCallError("PowerClearRequest failed"))
    }

    fn close(self: Box<Self>) -> Result<(), NativeCallError> {
        // SAFETY: the handle is ours, and this gives it up.
        unsafe { CloseHandle(HANDLE(self.handle.into_raw_handle())) }
            .map_err(|_| NativeCallError("CloseHandle failed"))
    }
}

/// What Chromium does for Electron's `prevent-app-suspension`. Closing the handle ends the request.
pub(super) struct ExecutionRequired;

impl PowerSaveBlocker for ExecutionRequired {
    fn start(&self) -> Hold {
        let request = Request::create(PowerRequestExecutionRequired).and_then(|request| {
            request.set()?;
            Ok(request)
        });
        if let Err(error) = &request {
            tracing::warn!("[STAY-AWAKE] {error}");
        }
        Box::new(request.ok())
    }
}

/// Shows a window minimized. Windows documents this state as one that activates nothing. But while no window has the
/// front, as after one has closed, Windows gives it to the next one that is shown, a minimized one too. It leaves out
/// one with `WS_EX_NOACTIVATE`. That style goes again at once, so that a click on the taskbar works as ever.
pub(super) fn show_minimized_not_activated(window: isize) {
    let window = HWND(window as *mut _);
    // SAFETY: Windows checks the handle in each call, and does nothing for one that names no window. The number set is
    // a style and no pointer.
    unsafe {
        let styles = GetWindowLongPtrW(window, GWL_EXSTYLE);
        SetWindowLongPtrW(window, GWL_EXSTYLE, styles | WS_EX_NOACTIVATE.0 as isize);
        let _was_visible = ShowWindow(window, SW_SHOWMINNOACTIVE);
        SetWindowLongPtrW(window, GWL_EXSTYLE, styles);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, IsIconic, RegisterClassW, WM_SIZE,
        WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    use super::*;

    thread_local! {
        /// Whether Windows could pick the window, each time it got its size on the way to the screen.
        static COULD_BE_PICKED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }

    fn can_be_picked(window: HWND) -> bool {
        // SAFETY: Windows checks the handle.
        let styles = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
        styles & WS_EX_NOACTIVATE.0 as isize == 0
    }

    unsafe extern "system" fn note(
        window: HWND,
        message: u32,
        first: WPARAM,
        second: LPARAM,
    ) -> LRESULT {
        if message == WM_SIZE {
            COULD_BE_PICKED.with_borrow_mut(|seen| seen.push(can_be_picked(window)));
        }
        // SAFETY: the values are those that Windows gave.
        unsafe { DefWindowProcW(window, message, first, second) }
    }

    /// Windows gives the front away only while no window has it, and no test can make that so on a desk. So this looks at
    /// what keeps Windows from it. `crates/app/drive/drive-front.mjs` plays it with the app on a computer of GitHub.
    // runs-here: a small window of its own, minimized at once and without a place in the taskbar
    #[test]
    fn windows_cannot_pick_a_window_while_it_is_shown_minimized() {
        let class = WNDCLASSW {
            lpfnWndProc: Some(note),
            lpszClassName: w!("kangentic-shown-minimized"),
            ..WNDCLASSW::default()
        };
        // SAFETY: the class and its name outlive the calls, and `note` is a window procedure.
        let window = unsafe {
            assert_ne!(RegisterClassW(&raw const class), 0);
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!("shown minimized"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                200,
                100,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        COULD_BE_PICKED.take();

        show_minimized_not_activated(window.0 as isize);

        assert_eq!(COULD_BE_PICKED.take(), [false]);
        // SAFETY: Windows checks the handle.
        assert!(unsafe { IsIconic(window) }.as_bool());
        // Whoever clicks it in the taskbar gets it with the keyboard.
        assert!(can_be_picked(window));
        // SAFETY: the window is of this thread.
        unsafe { DestroyWindow(window) }.unwrap();
    }

    /// The fallback's own request. Its failure shows only in the log, so a blocker that holds proves nothing.
    #[test]
    fn windows_takes_the_request_of_the_fallback() {
        let request = Request::create(PowerRequestExecutionRequired).unwrap();
        request.set().unwrap();
        request.clear().unwrap();
        // Windows refuses to clear what is not set, so the set above was real.
        assert!(request.clear().is_err());
    }
}
