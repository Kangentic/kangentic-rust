//! The last picture of a page, in front of it while it rests. Chromium empties the window of a page that it hides, and a
//! window behind others is still seen: in the taskbar, by whoever shares it, and for a moment when it comes to the front.

use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, HBITMAP, HGDIOBJ,
    ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, FindWindowExW, GA_ROOT, GetAncestor, GetClientRect, HWND_TOP,
    IMAGE_BITMAP, IsIconic, PW_RENDERFULLCONTENT, STM_GETIMAGE, STM_SETIMAGE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SendMessageW, SetTimer, SetWindowPos, WINDOW_STYLE, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_NOACTIVATE,
};
use windows::core::{PCWSTR, w};

/// Windows' own window that shows a bitmap. Nothing else in a pane's window is one.
const CLASS: PCWSTR = w!("STATIC");
/// `SS_BITMAP`
const SHOWS_BITMAP: WINDOW_STYLE = WINDOW_STYLE(0x0E);
const TIMER: usize = 1;

fn of(host: HWND) -> Option<HWND> {
    // SAFETY: the call only reads, and the class name is a constant.
    unsafe { FindWindowExW(Some(host), None, CLASS, PCWSTR::null()) }.ok()
}

/// Puts the picture of now in front of the page. A minimized window has none. Without it the page is empty while it rests.
pub(super) fn keep(host: HWND) {
    let_go(host, Duration::ZERO);
    // SAFETY: both calls only read, and `host` is a window of this thread.
    if unsafe { IsIconic(GetAncestor(host, GA_ROOT)) }.as_bool() {
        return;
    }
    let mut area = RECT::default();
    // SAFETY: `area` outlives the call.
    if unsafe { GetClientRect(host, &raw mut area) }.is_err() {
        return;
    }
    let Some(bitmap) = taken(host, area) else {
        return;
    };
    let style = WS_CHILD | WS_CLIPSIBLINGS | SHOWS_BITMAP;
    let (width, height) = (area.right, area.bottom);
    // SAFETY: the class is Windows' own. `host` belongs to this thread and ends this window with itself. The bitmap lives until
    // `end` deletes it.
    unsafe {
        let made = CreateWindowExW(
            WS_EX_NOACTIVATE,
            CLASS,
            PCWSTR::null(),
            style,
            0,
            0,
            width,
            height,
            Some(host),
            None,
            None,
            None,
        );
        let Ok(window) = made else {
            // Nobody else has it.
            let _ = DeleteObject(bitmap.into());
            return;
        };
        let (kind, image) = (WPARAM(IMAGE_BITMAP.0 as usize), LPARAM(bitmap.0 as isize));
        SendMessageW(window, STM_SETIMAGE, Some(kind), Some(image));
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // One that stays hidden leaves the page empty while it rests.
        let _ = SetWindowPos(window, Some(HWND_TOP), 0, 0, width, height, flags);
    }
}

/// What the window shows, also behind others.
fn taken(host: HWND, area: RECT) -> Option<HBITMAP> {
    // SAFETY: every handle is made here and given back here, but for the bitmap, which the caller gets.
    unsafe {
        let screen = GetDC(None);
        let context = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let before = SelectObject(context, bitmap.into());
        let is_taken = PrintWindow(host, context, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT));
        SelectObject(context, before);
        // The answers say only that the handles were good.
        let _ = DeleteDC(context);
        ReleaseDC(None, screen);
        if is_taken.as_bool() {
            return Some(bitmap);
        }
        // Nobody else has it. There is none for a window without a size.
        let _ = DeleteObject(bitmap.into());
        None
    }
}

/// Takes the picture away after this time, whatever the page does until then.
pub(super) fn let_go(host: HWND, after: Duration) {
    let Some(window) = of(host) else { return };
    if after.is_zero() {
        return end(window);
    }
    let after = u32::try_from(after.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the window belongs to this thread, and `rings` lives as long as the program.
    unsafe { SetTimer(Some(window), TIMER, after, Some(rings)) };
}

extern "system" fn rings(window: HWND, _: u32, _: usize, _: u32) {
    end(window);
}

fn end(window: HWND) {
    // SAFETY: the window was made by `keep` on this thread, and its timer goes with it. Windows deletes no bitmap that it was given.
    unsafe {
        let kind = WPARAM(IMAGE_BITMAP.0 as usize);
        let bitmap = SendMessageW(window, STM_GETIMAGE, Some(kind), None);
        // One that is gone already needs nothing more.
        let _ = DestroyWindow(window);
        let _ = DeleteObject(HGDIOBJ(bitmap.0 as *mut _));
    }
}

#[cfg(test)]
mod tests {
    use kangentic_browser_pane::Rect;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GWL_STYLE, GetMessageW, GetWindowLongPtrW, MSG, SetWindowLongPtrW,
        WS_MINIMIZE,
    };

    use super::super::{Win32Windows, handle};
    use super::*;
    use crate::app_side::window::HostWindows as _;

    // runs-here: its windows are never on the screen, and go with the test
    #[test]
    fn a_picture_lies_over_the_page_until_it_goes_and_never_twice() {
        let bounds = Rect::new(0, 0, 300, 200);
        let host = Win32Windows.create(None, bounds, Box::new(|| {})).unwrap();
        let window = handle(host);
        assert!(of(window).is_none());
        Win32Windows.keep_picture(host);
        let first = of(window).unwrap();
        let mut size = RECT::default();
        // SAFETY: `size` outlives the call.
        unsafe { GetClientRect(first, &raw mut size) }.unwrap();
        assert_eq!((size.right, size.bottom), (300, 200));

        Win32Windows.keep_picture(host);
        assert!(of(window).is_some());
        Win32Windows.let_picture_go(host, Duration::ZERO);
        assert!(of(window).is_none(), "there was one");

        // A page that never says that it has drawn does not stay behind its picture.
        Win32Windows.keep_picture(host);
        Win32Windows.let_picture_go(host, Duration::from_millis(20));
        assert!(of(window).is_some());
        while of(window).is_some() {
            let mut message = MSG::default();
            // SAFETY: `message` outlives both calls. The timer of the picture ends the wait.
            unsafe {
                GetMessageW(&raw mut message, None, 0, 0).unwrap();
                DispatchMessageW(&raw const message);
            }
        }
        Win32Windows.destroy(host);
    }

    // runs-here: its windows are never on the screen, and go with the test
    #[test]
    fn a_page_in_a_minimized_window_has_no_picture() {
        let host = Win32Windows.create(None, Rect::new(0, 0, 300, 200), Box::new(|| {}));
        let host = host.unwrap();
        // Windows would show one that is minimized the usual way.
        // SAFETY: the window around the host is of this thread, and is never shown.
        unsafe {
            let around = GetAncestor(handle(host), GA_ROOT);
            let style = GetWindowLongPtrW(around, GWL_STYLE) | WS_MINIMIZE.0 as isize;
            SetWindowLongPtrW(around, GWL_STYLE, style);
        }
        Win32Windows.keep_picture(host);
        assert!(of(handle(host)).is_none());
        Win32Windows.destroy(host);
    }
}
