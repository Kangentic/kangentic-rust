//! The child window a pane's page draws in. Hiding, cutting and moving a pane all act on this window. The
//! page is never told it is hidden, because a screenshot of a page that knows never answers.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_DIFF, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetParent, GetWindowThreadProcessId,
    HWND_MESSAGE, HWND_TOP, IsChild, IsWindow, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetParent, SetWindowPos, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_SIZE, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS,
};
use windows::core::{PCWSTR, w};

use crate::geometry::Rect;
use crate::{PaneError, WindowHandle};

const CLASS: PCWSTR = w!("AppBrowserPane");

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_DESTROY {
        super::pane::host_destroyed(window);
    }
    if message == WM_SIZE {
        super::tint::fit(window);
    }
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// A window of the app that this thread may put a child in.
pub(super) fn parent(window: WindowHandle) -> Result<HWND, PaneError> {
    let window = HWND(window.0 as *mut _);
    // SAFETY: both calls only read. An invalid handle answers thread 0, which is never this thread.
    let is_ours = unsafe { GetWindowThreadProcessId(window, None) == GetCurrentThreadId() };
    is_ours.then_some(window).ok_or(PaneError::BadWindow)
}

/// A hidden child of `parent`.
pub(super) fn create_child(parent: HWND, bounds: Rect) -> Result<HWND, PaneError> {
    create(parent, WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, bounds)
}

/// A window that is never on the screen, for work on a profile that has no pane.
pub(super) fn create_offscreen() -> Result<HWND, PaneError> {
    create(HWND_MESSAGE, WINDOW_STYLE(0), Rect::default())
}

fn create(parent: HWND, style: WINDOW_STYLE, bounds: Rect) -> Result<HWND, PaneError> {
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the
    // class again fails and leaves the first one, which is the same. `parent` belongs to this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        Ok(CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            PCWSTR::null(),
            style,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            Some(parent),
            None,
            Some(instance),
            None,
        )?)
    }
}

pub(super) fn exists(window: HWND) -> bool {
    // SAFETY: the call only reads, and takes any value.
    unsafe { IsWindow(Some(window)) }.as_bool()
}

pub(super) fn destroy(window: HWND) {
    // SAFETY: `window` was made by `create` on this thread. One that is already gone is an error that
    // needs nothing done.
    let _ = unsafe { DestroyWindow(window) };
}

pub(super) fn place(window: HWND, bounds: Rect) -> Result<(), PaneError> {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: `window` is a pane's own window on this thread.
    unsafe {
        SetWindowPos(
            window,
            None,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            flags,
        )
    }?;
    Ok(())
}

/// Above every other child of its parent, the app's own screen included, without taking the keyboard.
pub(super) fn raise(window: HWND) -> Result<(), PaneError> {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: `window` is a pane's own window on this thread.
    unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, flags) }?;
    Ok(())
}

pub(super) fn show(window: HWND, is_shown: bool) {
    if !is_shown {
        release_keyboard(window);
    }
    let command = if is_shown { SW_SHOWNOACTIVATE } else { SW_HIDE };
    // The answer is only whether it was shown.
    // SAFETY: `window` is a pane's own window on this thread.
    let _ = unsafe { ShowWindow(window, command) };
}

/// Windows looks past a window that is turned off, and gives the mouse to the one under it.
pub(super) fn take_input(window: HWND, takes: bool) {
    // The answer is only whether it was off before.
    // SAFETY: `window` is a pane's own window on this thread.
    let _ = unsafe { EnableWindow(window, takes) };
}

/// Give the keyboard to the window around a pane when the pane has it. Windows leaves it in a window that is
/// hidden, and the user would go on typing into a page nobody sees.
pub(super) fn release_keyboard(window: HWND) {
    // SAFETY: the calls take any window. They move the keyboard inside this app, and never bring it to the
    // front.
    unsafe {
        if IsChild(window, GetFocus()).as_bool()
            && let Ok(parent) = GetParent(window)
        {
            // The keyboard then stays in the hidden page until the user clicks elsewhere.
            let _ = SetFocus(Some(parent));
        }
    }
}

pub(super) fn set_parent(window: HWND, parent: HWND) -> Result<(), PaneError> {
    // SAFETY: both windows belong to this thread.
    unsafe { SetParent(window, Some(parent)) }?;
    Ok(())
}

/// Show the window everywhere except under these holes, measured from its own corner. The holes also let
/// the mouse through.
pub(super) fn cut(window: HWND, width: i32, height: i32, holes: &[Rect]) -> Result<(), PaneError> {
    if holes.is_empty() {
        // SAFETY: `window` is a pane's own window on this thread. No region means the whole window.
        unsafe { SetWindowRgn(window, None, true) };
        return Ok(());
    }
    let region = Region::new(Rect::new(0, 0, width, height))?;
    for hole in holes {
        let hole = Region::new(*hole)?;
        // SAFETY: both regions are alive, and the target may also be a source.
        unsafe { CombineRgn(Some(region.0), Some(region.0), Some(hole.0), RGN_DIFF) };
    }
    // SAFETY: `window` is a pane's own window on this thread, and the region is alive.
    if unsafe { SetWindowRgn(window, Some(region.0), true) } == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    // Windows owns the region now, and deletes it.
    std::mem::forget(region);
    Ok(())
}

struct Region(HRGN);

impl Region {
    fn new(area: Rect) -> Result<Self, PaneError> {
        // SAFETY: the call takes any numbers.
        let region =
            unsafe { CreateRectRgn(area.x, area.y, area.x + area.width, area.y + area.height) };
        if region.is_invalid() {
            return Err(windows::core::Error::from_thread().into());
        }
        Ok(Self(region))
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: this is the only owner. `cut` forgets the one region it hands to Windows.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}
