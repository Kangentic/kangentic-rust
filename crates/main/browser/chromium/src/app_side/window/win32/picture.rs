//! The last picture of a page, in front of it while it rests. Chromium empties the window of a page that it hides, and a
//! window behind others is still seen: in the taskbar, by whoever shares it, and for a moment when it comes to the front.

use std::time::Duration;

use kangentic_browser_pane::Rect;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAP, COLORONCOLOR, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    GetDC, GetObjectW, GetPixel, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetPixel,
    SetStretchBltMode, StretchBlt, UpdateWindow,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GA_ROOT,
    GWLP_USERDATA, GetAncestor, GetClientRect, GetWindowLongPtrW, HWND_TOP, IsIconic,
    PW_RENDERFULLCONTENT, RegisterClassW, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, WM_DESTROY, WM_ERASEBKGND, WM_TIMER, WNDCLASSW, WS_CHILD,
    WS_CLIPSIBLINGS, WS_DISABLED, WS_EX_NOACTIVATE,
};
use windows::core::{PCWSTR, w};

/// The window that shows a bitmap is our own. The ready-made one paints it too late for whoever takes a picture of the window (see `show`).
const CLASS: PCWSTR = w!("AppPagePicture");
const TIMER: usize = 1;

fn of(host: HWND) -> Option<HWND> {
    // SAFETY: the call only reads, and the class name is a constant.
    unsafe { FindWindowExW(Some(host), None, CLASS, PCWSTR::null()) }.ok()
}

/// Puts the picture of now in front of the page. A minimized window has none. Without it the page is empty while it rests.
pub(super) fn keep(host: HWND) {
    let_go(host, Duration::ZERO);
    let mut area = RECT::default();
    // SAFETY: the calls only read, `host` is a window of this thread, and `area` outlives the last one.
    let has_none = unsafe {
        IsIconic(GetAncestor(host, GA_ROOT)).as_bool()
            || GetClientRect(host, &raw mut area).is_err()
    };
    if has_none {
        return;
    }
    if let Some(bitmap) = taken(host, area) {
        lay(host, area, bitmap);
    }
}

/// Puts one color in front of a page that has not drawn yet. It is a picture of one pixel, which fills the page.
pub(super) fn cover(host: HWND, [red, green, blue]: [u8; 3]) {
    let_go(host, Duration::ZERO);
    let mut area = RECT::default();
    // SAFETY: the call only reads, `host` is a window of this thread, and `area` outlives the call.
    if unsafe { GetClientRect(host, &raw mut area) }.is_err() {
        return;
    }
    // SAFETY: every handle is made here and given back here, but for the bitmap, which goes with the window that shows it.
    let bitmap = unsafe {
        let screen = GetDC(None);
        let context = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, 1, 1);
        let before = SelectObject(context, bitmap.into());
        SetPixel(
            context,
            0,
            0,
            COLORREF(u32::from_le_bytes([red, green, blue, 0])),
        );
        SelectObject(context, before);
        // The answer says only that the handle was good.
        let _ = DeleteDC(context);
        ReleaseDC(None, screen);
        bitmap
    };
    lay(host, area, bitmap);
}

/// What the window shows, also behind others.
fn taken(host: HWND, area: RECT) -> Option<HBITMAP> {
    // SAFETY: every handle is made here and given back here, but for the bitmap, which the caller gets.
    unsafe {
        let screen = GetDC(None);
        let context = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let before = SelectObject(context, bitmap.into());
        // Without a bitmap Windows would paint on one of its own, and say that all is well.
        let is_taken = !bitmap.is_invalid()
            && PrintWindow(host, context, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
        SelectObject(context, before);
        // The answers say only that the handles were good.
        let _ = DeleteDC(context);
        ReleaseDC(None, screen);
        if is_taken {
            return Some(bitmap);
        }
        // Nobody else has it.
        let _ = DeleteObject(bitmap.into());
        None
    }
}

/// Lays a window with this bitmap in front of all in `host`. The bitmap goes with it.
fn lay(host: HWND, area: RECT, bitmap: HBITMAP) {
    let (width, height) = (area.right, area.bottom);
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the class again fails and
    // leaves the first one, which is the same. `host` belongs to this thread and ends this window with itself.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        RegisterClassW(&WNDCLASSW {
            // Another size shows all of the bitmap in it, and not only a new strip.
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let made = CreateWindowExW(
            WS_EX_NOACTIVATE,
            CLASS,
            PCWSTR::null(),
            // A press goes past it, to the page.
            WS_CHILD | WS_CLIPSIBLINGS | WS_DISABLED,
            0,
            0,
            width,
            height,
            Some(host),
            None,
            Some(instance),
            None,
        );
        let Ok(window) = made else {
            // Nobody else has it.
            let _ = DeleteObject(bitmap.into());
            return;
        };
        SetWindowLongPtrW(window, GWLP_USERDATA, bitmap.0 as isize);
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // One that stays hidden leaves the page empty while it rests.
        let _ = SetWindowPos(window, Some(HWND_TOP), 0, 0, width, height, flags);
        // Painted now, before the page is hidden. Else whoever shares the window sees it empty for a moment.
        let _ = UpdateWindow(window);
    }
}

/// Makes the picture as large as the page, when a window that rests takes another size.
pub(super) fn fit(host: HWND, bounds: Rect) {
    let Some(window) = of(host) else { return };
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    // One that keeps its size leaves a strip empty, until the page draws again.
    // SAFETY: the window belongs to this thread.
    let _ = unsafe { SetWindowPos(window, None, 0, 0, bounds.width, bounds.height, flags) };
}

/// Takes the picture away after this time, whatever the page does until then.
pub(super) fn let_go(host: HWND, after: Duration) {
    let Some(window) = of(host) else { return };
    if after.is_zero() {
        return end(window);
    }
    let after = u32::try_from(after.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the window belongs to this thread, and its procedure hears the timer.
    unsafe { SetTimer(Some(window), TIMER, after, None) };
}

fn end(window: HWND) {
    // One that is gone already needs nothing more.
    // SAFETY: the window was made by `lay` on this thread, and its timer goes with it.
    let _ = unsafe { DestroyWindow(window) };
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the call only reads. `lay` put the number of the bitmap there, and before that it is 0.
    let bitmap = HGDIOBJ(unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *mut _);
    match message {
        WM_ERASEBKGND => {
            show(window, HDC(w.0 as *mut _), bitmap);
            return LRESULT(1);
        }
        WM_TIMER => {
            end(window);
            return LRESULT(0);
        }
        WM_DESTROY => {
            // Nobody else has it.
            // SAFETY: no context holds it, because `show` puts back what was there.
            let _ = unsafe { DeleteObject(bitmap) };
        }
        _ => {}
    }
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn show(window: HWND, to: HDC, bitmap: HGDIOBJ) {
    let (mut area, mut taken) = (RECT::default(), BITMAP::default());
    // SAFETY: `to` is the one Windows gave with the message, for this window. The other is made and deleted here. `area` and `taken`
    // outlive the calls, and Windows hears how large `taken` is.
    unsafe {
        GetObjectW(
            bitmap,
            size_of::<BITMAP>() as i32,
            Some((&raw mut taken).cast()),
        );
        if GetClientRect(window, &raw mut area).is_ok() {
            let from = CreateCompatibleDC(Some(to));
            let before = SelectObject(from, bitmap);
            SetStretchBltMode(to, COLORONCOLOR);
            let (width, height) = (area.right, area.bottom);
            let (whole_width, whole_height) = (taken.bmWidth, taken.bmHeight);
            // Without it the window is empty until the page draws again, half a second at most.
            let _ = StretchBlt(
                to,
                0,
                0,
                width,
                height,
                Some(from),
                0,
                0,
                whole_width,
                whole_height,
                SRCCOPY,
            );
            // Windows puts the copy off, and who takes a picture of the window then gets it empty. Reading a pixel back waits for it.
            // A flush does not. `crates/app/drive-covered.mjs` sees the difference.
            GetPixel(to, 0, 0);
            SelectObject(from, before);
            // It was made above and is held by nobody.
            let _ = DeleteDC(from);
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GWL_STYLE, GetMessageW, MSG, SendMessageW, WS_MINIMIZE,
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
        // SAFETY: the call only reads.
        let takes_a_press = unsafe { IsWindowEnabled(first) };
        assert!(!takes_a_press.as_bool());
        // The window takes another size while its page rests.
        Win32Windows.place(host, Rect::new(0, 0, 500, 100)).unwrap();
        // SAFETY: `size` outlives the call.
        unsafe { GetClientRect(first, &raw mut size) }.unwrap();
        assert_eq!((size.right, size.bottom), (500, 100));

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
    fn a_picture_shows_the_bitmap_that_it_was_given() {
        let host = Win32Windows.create(None, Rect::new(0, 0, 40, 30), Box::new(|| {}));
        let host = host.unwrap();
        let orange = COLORREF(0x0000_78FF);
        // SAFETY: every handle is made here. The bitmap goes with the window, and all else is given back.
        unsafe {
            let screen = GetDC(None);
            let context = CreateCompatibleDC(Some(screen));
            let [given, shown] =
                [1, 2].map(|times| CreateCompatibleBitmap(screen, 40 * times, 30 * times));
            let empty = SelectObject(context, given.into());
            SetPixel(context, 39, 29, orange);
            SelectObject(context, empty);
            let area = RECT {
                right: 40,
                bottom: 30,
                ..Default::default()
            };
            lay(handle(host), area, given);
            SelectObject(context, shown.into());
            let window = of(handle(host)).unwrap();
            let painted = SendMessageW(
                window,
                WM_ERASEBKGND,
                Some(WPARAM(context.0 as usize)),
                None,
            );
            assert_eq!((painted.0, GetPixel(context, 39, 29)), (1, orange));
            // In a window that has become larger it is larger too, so its last corner is there.
            let larger = Rect::new(0, 0, 80, 60);
            Win32Windows.place(host, larger).unwrap();
            let to = Some(WPARAM(context.0 as usize));
            SendMessageW(window, WM_ERASEBKGND, to, None);
            assert_eq!(GetPixel(context, 79, 59), orange);
            SelectObject(context, empty);
            DeleteObject(shown.into()).unwrap();
            DeleteDC(context).unwrap();
            ReleaseDC(None, screen);
            Win32Windows.destroy(host);
            // Each rest takes a bitmap as large as the page, so it goes with its window.
            let (size, mut left) = (size_of::<BITMAP>() as i32, BITMAP::default());
            let bytes = GetObjectW(given.into(), size, Some((&raw mut left).cast()));
            assert_eq!(bytes, 0, "the bitmap is still there");
        }
    }

    // runs-here: its windows are never on the screen, and go with the test
    #[test]
    fn a_page_that_has_not_drawn_is_covered_whole_with_its_color() {
        let host = Win32Windows.create(None, Rect::new(0, 0, 40, 30), Box::new(|| {}));
        let host = host.unwrap();
        Win32Windows.cover(host, [24, 60, 200]);
        let window = of(handle(host)).unwrap();
        // SAFETY: every handle is made here and given back here.
        unsafe {
            let screen = GetDC(None);
            let context = CreateCompatibleDC(Some(screen));
            let shown = CreateCompatibleBitmap(screen, 40, 30);
            let empty = SelectObject(context, shown.into());
            let to = Some(WPARAM(context.0 as usize));
            SendMessageW(window, WM_ERASEBKGND, to, None);
            let corners = [(0, 0), (39, 29)].map(|(x, y)| GetPixel(context, x, y));
            assert_eq!(corners, [COLORREF(0x00C8_3C18); 2]);
            SelectObject(context, empty);
            DeleteObject(shown.into()).unwrap();
            DeleteDC(context).unwrap();
            ReleaseDC(None, screen);
        }
        Win32Windows.let_picture_go(host, Duration::ZERO);
        assert!(of(handle(host)).is_none());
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
