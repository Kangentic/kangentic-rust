//! The upper edge of a window that draws its own title bar, where a press makes the window higher.
//!
//! Windows keeps the other three edges outside of what such a window shows. This one lies over the page, and the page is in a
//! window of the browser's, which would get the press. So a strip that nobody sees lies over that one.

use tao::platform::windows::WindowExtWindows as _;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GWL_STYLE, GetClientRect, GetParent, GetWindowLongPtrW,
    GetWindowRect, HTTOP, HWND_TOP, IsZoomed, PostMessageW, RegisterClassW, SM_CYFRAME,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW, SetWindowPos, WM_CREATE,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_PARENTNOTIFY, WM_SIZE, WM_STYLECHANGED,
    WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_TRANSPARENT, WS_THICKFRAME,
};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("AppTopEdge");
/// The number of our procedure at the window. It has no other.
const FOLLOWS: usize = 1;

/// Lays the strip over a window, and keeps it as wide as the window is.
pub fn follow(window: &Window) {
    let window = HWND(window.hwnd() as *mut _);
    let Some(strip) = make(window) else {
        // The window can still be made higher at its lower edge.
        return;
    };
    // SAFETY: the window is of this thread, and `around` lives as long as the program. The strip goes with the window.
    let follows = unsafe { SetWindowSubclass(window, Some(around), FOLLOWS, strip.0 as usize) };
    if follows.as_bool() {
        lay(window, strip);
    }
}

fn make(window: HWND) -> Option<HWND> {
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the class again fails
    // and leaves the first one, which is the same.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_TRANSPARENT,
            CLASS,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(window),
            None,
            Some(instance),
            None,
        )
        .ok()
    }
}

/// Whether a window has an upper edge to press on: it can change its size, and Windows draws no title bar over what it
/// shows. Of the frame it keeps one pixel there, which is less than an edge.
const fn has_edge(style: u32, window: RECT, shown_from: POINT, edge: i32) -> bool {
    style & WS_THICKFRAME.0 != 0 && shown_from.y - window.top < edge
}

/// Over all else in the window, or nowhere while the window fills the screen.
fn lay(window: HWND, strip: HWND) {
    let (mut whole, mut inside, mut shown_from) =
        (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: both windows are of this thread, and what the calls write to outlives them.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        // Without a size it lies nowhere, which is right for a window that is closing.
        let _ = GetClientRect(window, &mut inside);
        let is_known = GetWindowRect(window, &mut whole).is_ok()
            && ClientToScreen(window, &mut shown_from).as_bool();
        let height = GetSystemMetricsForDpi(SM_CYFRAME, GetDpiForWindow(window));
        let is_there =
            is_known && has_edge(style, whole, shown_from, height) && !IsZoomed(window).as_bool();
        let shows = if is_there {
            SWP_SHOWWINDOW
        } else {
            SWP_HIDEWINDOW
        };
        // It fails for a window that is closing.
        let _ = SetWindowPos(
            strip,
            Some(HWND_TOP),
            0,
            0,
            inside.right,
            height,
            shows | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Hears of the window's size, and of each page that comes over the strip.
extern "system" fn around(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    strip: usize,
) -> LRESULT {
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    let answer = unsafe { DefSubclassProc(window, message, w, l) };
    // The low half says what happened to the child, and a press on one comes this way too.
    let is_new_page = message == WM_PARENTNOTIFY && w.0 & 0xFFFF == WM_CREATE as usize;
    if is_new_page || matches!(message, WM_SIZE | WM_STYLECHANGED) {
        lay(window, HWND(strip as *mut _));
    }
    answer
}

extern "system" fn procedure(strip: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTOP as isize),
        // The window itself is what grows.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            // SAFETY: both calls take any window. The place of the mouse is on the screen, so it is the same for both.
            unsafe {
                if let Ok(window) = GetParent(strip) {
                    // It fails when too much waits for the window, and then the press does nothing.
                    let _ = PostMessageW(Some(window), message, WPARAM(HTTOP as usize), l);
                }
            }
            LRESULT(0)
        }
        // SAFETY: as in `around`.
        _ => unsafe { DefWindowProcW(strip, message, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::WS_CAPTION;

    use super::*;

    #[test]
    fn only_a_window_without_a_title_bar_that_changes_its_size_has_the_edge() {
        let window = RECT {
            top: 52,
            ..RECT::default()
        };
        let shown_from = |y| POINT { x: 0, y };
        let sizes = (WS_CAPTION | WS_THICKFRAME).0;
        assert!(has_edge(sizes, window, shown_from(52), 4));
        assert!(has_edge(sizes, window, shown_from(53), 4));
        assert!(!has_edge(sizes, window, shown_from(83), 4));
        assert!(!has_edge(WS_CAPTION.0, window, shown_from(53), 4));
    }
}
