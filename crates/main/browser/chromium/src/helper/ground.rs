//! What is seen of the app's own page before its first picture, on Windows.
//!
//! When Windows asks Chromium to paint the window of a page, Chromium fills it with white and draws its picture over that a little
//! later. The app's window shows before its page has one. So the whole window would be white for a moment, and that color stays
//! below the page. Here the page's own color goes over the white right after it. Both are drawn to the screen, so a slow computer
//! can still show the white in between.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GetDC, GetUpdateRect, ReleaseDC,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::WM_PAINT;

/// The number of our procedure at the window. It has no other.
const PAINTS: usize = 1;

/// Gives this window of a page a color of its own. Call it before the window is shown, and again for another color.
pub(super) fn give(page: HWND, [red, green, blue]: [u8; 3]) {
    let color = u32::from_le_bytes([red, green, blue, 0]);
    // When Windows refuses, the page is white until its first picture.
    // SAFETY: the window is of this thread, `painted` lives as long as the program, and the number is a color and no address.
    let _ = unsafe { SetWindowSubclass(page, Some(painted), PAINTS, color as usize) };
}

extern "system" fn painted(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    color: usize,
) -> LRESULT {
    let mut area = RECT::default();
    // Chromium's own painting ends the need for it, so the place is asked for before.
    // SAFETY: the call only reads, and `area` outlives it.
    let paints = message == WM_PAINT
        && unsafe { GetUpdateRect(window, Some(&raw mut area), false) }.as_bool();
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    let answer = unsafe { DefSubclassProc(window, message, w, l) };
    if paints {
        fill(window, area, COLORREF(color as u32));
    }
    answer
}

fn fill(window: HWND, area: RECT, color: COLORREF) {
    // SAFETY: the window is of this thread, and all that is made here is given back here. `area` outlives the call.
    unsafe {
        let context = GetDC(Some(window));
        let brush = CreateSolidBrush(color);
        // What stays white is white until the page's first picture.
        FillRect(context, &raw const area, brush);
        // Nobody else has it.
        let _ = DeleteObject(brush.into());
        ReleaseDC(Some(window), context);
    }
}
