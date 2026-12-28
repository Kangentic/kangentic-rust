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
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, ShowWindow};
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

/// Shows a window minimized. Windows documents this state as one that activates nothing.
pub(super) fn show_minimized_not_activated(window: isize) {
    // SAFETY: Windows checks the handle, and does nothing for one that names no window.
    let _was_visible = unsafe { ShowWindow(HWND(window as *mut _), SW_SHOWMINNOACTIVE) };
}

#[cfg(test)]
mod tests {
    use super::*;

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
