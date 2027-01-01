//! Panes' windows on Windows. Chromium's own window sits inside, and belongs to the helper's process. Windows sends
//! it a message and waits when its parent goes away, so destroying a window is left until Chromium says that it is
//! out of it. It also does when the keyboard moves away from a page, which is why the helper takes such messages
//! while it waits for an answer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use kangentic_browser_pane::{PaneError, Rect, Tint, WindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_DIFF, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetParent, GetWindowThreadProcessId, HWND_TOP,
    IsChild, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetParent, SetWindowPos, ShowWindow, WM_DESTROY, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::{Host, HostWindows};

mod picture;
mod tint;
mod title_cover;

const CLASS: PCWSTR = w!("AppChromiumPane");

thread_local! {
    /// Who hears that a window is gone. The windows belong to this thread too.
    static GONE: RefCell<HashMap<isize, Box<dyn FnOnce() + Send>>> = RefCell::default();
    /// The window around every pane that is not in one of the app's. It is never shown.
    static PARKED: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_DESTROY {
        let gone = GONE.with(|gone| gone.borrow_mut().remove(&(window.0 as isize)));
        title_cover::forget(window);
        if let Some(gone) = gone {
            gone();
        }
    }
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn system_error(error: &windows::core::Error) -> PaneError {
    PaneError::System {
        code: error.code().0,
        // `error.message()` can be the text of an older error on this thread.
        message: error.code().message(),
    }
}

fn handle(host: Host) -> HWND {
    HWND(host.0 as *mut _)
}

/// A window of the app that this thread may put a child in.
fn parent_of(window: WindowHandle) -> Result<HWND, PaneError> {
    let window = HWND(window.0 as *mut _);
    // SAFETY: both calls only read. An invalid handle answers thread 0, which is never this thread.
    let is_ours = unsafe { GetWindowThreadProcessId(window, None) == GetCurrentThreadId() };
    is_ours.then_some(window).ok_or(PaneError::BadWindow)
}

fn parked() -> Result<HWND, PaneError> {
    if let Some(parked) = PARKED.with(|parked| *parked.borrow()) {
        return Ok(parked);
    }
    let made = make(None, Rect::new(0, 0, 1, 1))?;
    PARKED.with(|parked| *parked.borrow_mut() = Some(made));
    Ok(made)
}

/// A hidden window: a child of `parent`, or one of its own that never comes to the front.
fn make(parent: Option<HWND>, bounds: Rect) -> Result<HWND, PaneError> {
    let (style, extended) = match parent {
        Some(_) => (
            WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            Default::default(),
        ),
        None => (
            WS_POPUP | WS_CLIPCHILDREN,
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        ),
    };
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the class
    // again fails and leaves the first one, which is the same. `parent` belongs to this thread.
    unsafe {
        let instance = GetModuleHandleW(None)
            .map_err(|error| system_error(&error))?
            .into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        CreateWindowExW(
            extended,
            CLASS,
            PCWSTR::null(),
            style,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            parent,
            None,
            Some(instance),
            None,
        )
        .map_err(|error| system_error(&error))
    }
}

/// Give the keyboard to the window around a pane when the pane has it. Windows leaves it in a window that is
/// hidden, and the user would go on typing into a page nobody sees.
fn release_keyboard(window: HWND) {
    // SAFETY: the calls take any window. They move the keyboard inside this app, and never bring it to the front.
    unsafe {
        if IsChild(window, GetFocus()).as_bool()
            && let Ok(parent) = GetParent(window)
        {
            // The keyboard then stays in the hidden page until the user clicks elsewhere.
            let _ = SetFocus(Some(parent));
        }
    }
}

pub(super) struct Win32Windows;

impl HostWindows for Win32Windows {
    fn create(
        &self,
        parent: Option<WindowHandle>,
        bounds: Rect,
        gone: Box<dyn FnOnce() + Send>,
    ) -> Result<Host, PaneError> {
        let parent = match parent {
            Some(parent) => parent_of(parent)?,
            None => parked()?,
        };
        let host = Host(make(Some(parent), bounds)?.0 as isize);
        GONE.with(|all| all.borrow_mut().insert(host.0, gone));
        Ok(host)
    }

    fn destroy(&self, host: Host) {
        // SAFETY: `host` was made by `create` on this thread. One that is already gone is an error that needs
        // nothing done.
        let _ = unsafe { DestroyWindow(handle(host)) };
    }

    fn place(&self, host: Host, bounds: Rect) -> Result<(), PaneError> {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: `host` is a pane's own window on this thread.
        unsafe {
            SetWindowPos(
                handle(host),
                None,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                flags,
            )
        }
        .map_err(|error| system_error(&error))?;
        tint::fit(handle(host));
        picture::fit(handle(host), bounds);
        title_cover::fit(handle(host), bounds)
    }

    fn raise(&self, host: Host) -> Result<(), PaneError> {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: `host` is a pane's own window on this thread.
        unsafe { SetWindowPos(handle(host), Some(HWND_TOP), 0, 0, 0, 0, flags) }
            .map_err(|error| system_error(&error))
    }

    fn show(&self, host: Host, is_shown: bool) {
        if !is_shown {
            release_keyboard(handle(host));
        }
        let command = if is_shown { SW_SHOWNOACTIVATE } else { SW_HIDE };
        // The answer is only whether it was shown.
        // SAFETY: `host` is a pane's own window on this thread.
        let _ = unsafe { ShowWindow(handle(host), command) };
    }

    fn take_input(&self, host: Host, takes: bool) -> Result<(), PaneError> {
        // Windows looks past a window that is turned off, and gives the mouse to the one under it.
        // SAFETY: `host` is a pane's own window on this thread. The answer is only whether it was off before.
        let _ = unsafe { EnableWindow(handle(host), takes) };
        Ok(())
    }

    fn tint(&self, host: Host, tint: Tint) -> Result<(), PaneError> {
        tint::fade(handle(host), tint)
    }

    fn keep_picture(&self, host: Host) {
        picture::keep(handle(host));
    }

    fn cover(&self, host: Host, color: [u8; 3]) {
        picture::cover(handle(host), color);
    }

    fn let_picture_go(&self, host: Host, after: Duration) {
        picture::let_go(handle(host), after);
    }

    fn set_parent(&self, host: Host, parent: WindowHandle) -> Result<(), PaneError> {
        let parent = parent_of(parent)?;
        // SAFETY: both windows belong to this thread.
        unsafe { SetParent(handle(host), Some(parent)) }
            .map(|_| ())
            .map_err(|error| system_error(&error))
    }

    fn cut(&self, host: Host, bounds: Rect, holes: &[Rect]) -> Result<(), PaneError> {
        let window = handle(host);
        if holes.is_empty() {
            // SAFETY: `window` is a pane's own window on this thread. No region means the whole window.
            unsafe { SetWindowRgn(window, None, true) };
            return Ok(());
        }
        let region = Region::new(Rect::new(0, 0, bounds.width, bounds.height))?;
        for hole in holes {
            let hole = Region::new(*hole)?;
            // SAFETY: both regions are alive, and the target may also be a source.
            unsafe { CombineRgn(Some(region.0), Some(region.0), Some(hole.0), RGN_DIFF) };
        }
        // SAFETY: `window` is a pane's own window on this thread, and the region is alive.
        if unsafe { SetWindowRgn(window, Some(region.0), true) } == 0 {
            return Err(system_error(&windows::core::Error::from_thread()));
        }
        // Windows owns the region now, and deletes it.
        std::mem::forget(region);
        Ok(())
    }

    fn frame(
        &self,
        host: Host,
        bounds: Rect,
        areas: &[(bool, Rect)],
        _: f64,
    ) -> Result<(), PaneError> {
        title_cover::frame(handle(host), bounds, areas)
    }
}

struct Region(HRGN);

impl Region {
    fn new(area: Rect) -> Result<Self, PaneError> {
        // SAFETY: the call takes any numbers.
        let region =
            unsafe { CreateRectRgn(area.x, area.y, area.x + area.width, area.y + area.height) };
        if region.is_invalid() {
            return Err(system_error(&windows::core::Error::from_thread()));
        }
        Ok(Self(region))
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: this is the only owner. A region that Windows takes over is forgotten.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

    use super::*;

    // runs-here: its windows are never shown, and go with the test
    #[test]
    fn a_pane_that_takes_no_input_is_turned_off_until_it_does_again() {
        let bounds = Rect::new(0, 0, 100, 100);
        let pane = Win32Windows.create(None, bounds, Box::new(|| {})).unwrap();
        // SAFETY: it only reads, and the pane is a window of this thread.
        let is_on = || unsafe { IsWindowEnabled(handle(pane)) }.as_bool();
        assert!(is_on());
        for takes in [false, false, true] {
            Win32Windows.take_input(pane, takes).unwrap();
            assert_eq!(is_on(), takes);
        }
        Win32Windows.destroy(pane);
    }
}
