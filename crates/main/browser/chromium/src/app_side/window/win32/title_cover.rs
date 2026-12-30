//! A window nobody sees, over what the app's page calls its title bar. The page lies in a window of the browser's, and
//! Windows would give that one each press. This one is the app's, and hands a press on as one on the title bar of the
//! window around it. So Windows itself moves the window, lays it at an edge of the screen, makes it large with a double
//! click and shows its menu.

use std::cell::RefCell;
use std::collections::HashMap;

use kangentic_browser_pane::{PaneError, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CombineRgn, RGN_OR, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowExW, GA_ROOT, GetAncestor, HTCAPTION, HWND_TOP,
    PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
    SetWindowPos, ShowWindow, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCRBUTTONUP,
    WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_TRANSPARENT,
};
use windows::core::{PCWSTR, w};

use super::super::title::title_areas;
use super::{Region, system_error};

const CLASS: PCWSTR = w!("AppTitleCover");
/// Has a window show its own menu at a place of the screen. The taskbar asks with it too.
const WM_POPUPSYSTEMMENU: u32 = 0x0313;

/// What a page last said of its title bar, and the dots per inch it was laid for.
struct Title {
    areas: Vec<(bool, Rect)>,
    dots: u32,
}

thread_local! {
    /// By the window around the page, which is of this thread.
    static TITLES: RefCell<HashMap<isize, Title>> = RefCell::default();
}

/// Each screen has a scale of its own, and a window has the one of the screen it is on.
fn dots_of(host: HWND) -> u32 {
    // SAFETY: the call takes any window, and answers 0 for one that is gone.
    unsafe { GetDpiForWindow(host) }
}

/// Lays it over what the page calls its title bar, in the page's own pixels.
pub(super) fn frame(host: HWND, bounds: Rect, areas: &[(bool, Rect)]) -> Result<(), PaneError> {
    lay_for(host, bounds, areas.to_owned(), dots_of(host))
}

/// The host has a new place. On a screen with another scale the page has the same title bar in its own pixels, and says
/// nothing.
pub(super) fn fit(host: HWND, bounds: Rect) -> Result<(), PaneError> {
    let dots = dots_of(host);
    let moved = TITLES.with(|titles| {
        let titles = titles.borrow();
        let title = titles.get(&(host.0 as isize));
        let title = title.filter(|title| title.dots != dots);
        title.map(|title| title.areas.clone())
    });
    moved.map_or(Ok(()), |areas| lay_for(host, bounds, areas, dots))
}

/// The host is gone.
pub(super) fn forget(host: HWND) {
    TITLES.with(|titles| titles.borrow_mut().remove(&(host.0 as isize)));
}

fn lay_for(host: HWND, bounds: Rect, areas: Vec<(bool, Rect)>, dots: u32) -> Result<(), PaneError> {
    /// At a scale of 100 %.
    const USUAL: f64 = 96.0;
    let parts = title_areas(&areas, f64::from(dots) / USUAL);
    let title = Title { areas, dots };
    TITLES.with(|titles| titles.borrow_mut().insert(host.0 as isize, title));
    lay(host, bounds, &parts)
}

/// Lays it over these areas of `host`, which do not overlap, or takes it away when there is none.
fn lay(host: HWND, bounds: Rect, areas: &[Rect]) -> Result<(), PaneError> {
    // SAFETY: `host` is a window of this thread, and the class name is a constant. It fails when there is no cover yet.
    let there = unsafe { FindWindowExW(Some(host), None, CLASS, PCWSTR::null()) }.ok();
    if areas.is_empty() {
        if let Some(cover) = there {
            // The answer is only whether it was shown.
            // SAFETY: the cover is of this thread.
            let _ = unsafe { ShowWindow(cover, SW_HIDE) };
        }
        return Ok(());
    }
    let cover = match there {
        Some(cover) => cover,
        None => make(host)?,
    };
    let shape = Region::new(Rect::new(0, 0, 0, 0))?;
    for area in areas {
        let area = Region::new(*area)?;
        // SAFETY: both regions are alive, and the target may also be a source.
        unsafe { CombineRgn(Some(shape.0), Some(shape.0), Some(area.0), RGN_OR) };
    }
    // SAFETY: the cover is of this thread, and the region is alive.
    if unsafe { SetWindowRgn(cover, Some(shape.0), false) } == 0 {
        return Err(system_error(&windows::core::Error::from_thread()));
    }
    // Windows owns the region now, and deletes it.
    std::mem::forget(shape);
    let flags = SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: the cover is of this thread.
    unsafe {
        SetWindowPos(
            cover,
            Some(HWND_TOP),
            0,
            0,
            bounds.width,
            bounds.height,
            flags,
        )
    }
    .map_err(|error| system_error(&error))
}

fn make(host: HWND) -> Result<HWND, PaneError> {
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the class again fails
    // and leaves the first one, which is the same. `host` is of this thread, and the cover goes with it.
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
            WS_EX_TRANSPARENT,
            CLASS,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(host),
            None,
            Some(instance),
            None,
        )
        .map_err(|error| system_error(&error))
    }
}

extern "system" fn procedure(cover: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let told = match message {
        WM_NCHITTEST => return LRESULT(HTCAPTION as isize),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => message,
        WM_NCRBUTTONUP => WM_POPUPSYSTEMMENU,
        // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
        _ => return unsafe { DefWindowProcW(cover, message, w, l) },
    };
    // SAFETY: both calls take any window. The place of the mouse is on the screen, so it is the same for both.
    unsafe {
        let window = GetAncestor(cover, GA_ROOT);
        // It fails when too much waits for the window, and then the press does nothing.
        let _ = PostMessageW(Some(window), told, w, l);
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        ChildWindowFromPoint, GetParent, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
    };

    use super::super::{Win32Windows, handle};
    use super::*;
    use crate::app_side::window::HostWindows as _;

    // runs-here: its windows are never on the screen, and go with the test
    #[test]
    fn a_title_bar_has_the_scale_of_the_screen_its_window_is_on() {
        let bounds = Rect::new(0, 0, 300, 200);
        let host = Win32Windows.create(None, bounds, Box::new(|| {})).unwrap();
        let window = handle(host);
        // SAFETY: it only reads, and the host is a window of this thread.
        let is_bar = |y| unsafe { ChildWindowFromPoint(window, POINT { x: 10, y }) } != window;
        let bar = vec![(true, Rect::new(0, 0, 300, 20))];
        let here = dots_of(window);
        let end = 20 * i32::try_from(here).unwrap() / 96;
        lay_for(window, bounds, bar, here * 2).unwrap();
        assert!(is_bar(end * 2 - 1) && !is_bar(end * 2));
        // The page says nothing when its window comes to another screen.
        Win32Windows.place(host, bounds).unwrap();
        assert!(is_bar(end - 1) && !is_bar(end));
        Win32Windows.destroy(host);
        assert!(TITLES.with(|titles| titles.borrow().is_empty()));
    }

    // runs-here: its windows are never on the screen, and go with the test
    #[test]
    fn a_cover_lies_over_the_title_bar_and_nowhere_else() {
        let bounds = Rect::new(0, 0, 300, 200);
        let host = Win32Windows.create(None, bounds, Box::new(|| {})).unwrap();
        // SAFETY: it only reads, and the host is a window of this thread.
        let at = |x, y| unsafe { ChildWindowFromPoint(handle(host), POINT { x, y }) };
        let bar = (true, Rect::new(0, 0, 300, 20));
        let button = (false, Rect::new(100, 0, 50, 20));
        Win32Windows
            .frame(host, bounds, &[bar, button], 1.0)
            .unwrap();
        let cover = at(10, 10);
        assert_ne!(cover, handle(host));
        assert_eq!(at(200, 19), cover);
        assert_eq!([at(120, 10), at(10, 20)], [handle(host); 2]);
        // SAFETY: the cover is a window of this thread, and the message takes any numbers.
        let hit = unsafe { SendMessageW(cover, WM_NCHITTEST, None, None) };
        assert_eq!(hit.0, HTCAPTION as isize);

        // The window around it gets each press, and shows its menu after one with the right button.
        // SAFETY: it only reads, and the host is a window of this thread.
        let around = unsafe { GetParent(handle(host)) }.unwrap();
        let press = (WPARAM(HTCAPTION as usize), LPARAM(10 << 16 | 10));
        for (message, told) in [
            (WM_NCLBUTTONDOWN, WM_NCLBUTTONDOWN),
            (WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDBLCLK),
            (WM_NCRBUTTONUP, WM_POPUPSYSTEMMENU),
        ] {
            let mut got = MSG::default();
            // SAFETY: both windows are of this thread, and `got` outlives the call.
            let is_there = unsafe {
                SendMessageW(cover, message, Some(press.0), Some(press.1));
                PeekMessageW(&mut got, Some(around), told, told, PM_REMOVE).as_bool()
            };
            assert!(is_there);
            assert_eq!((got.wParam, got.lParam), press);
        }

        // A page that is drawn anew says so again, with other areas or none.
        let lower = (true, Rect::new(0, 100, 300, 20));
        Win32Windows.frame(host, bounds, &[lower], 1.0).unwrap();
        assert_eq!([at(10, 10), at(10, 110)], [handle(host), cover]);
        Win32Windows.frame(host, bounds, &[], 1.0).unwrap();
        // SAFETY: it only reads.
        let is_shown = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                cover,
                windows::Win32::UI::WindowsAndMessaging::GWL_STYLE,
            )
        } as u32
            & windows::Win32::UI::WindowsAndMessaging::WS_VISIBLE.0
            != 0;
        assert!(!is_shown);
        Win32Windows.destroy(host);
    }
}
