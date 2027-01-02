//! What is seen of the app's own page before its first picture, on Windows.
//!
//! When Windows asks Chromium to paint the window of a page, Chromium fills it with white and draws its picture over that a little
//! later. The app's window shows before its page has one. So the whole window would be white for a moment, and that color stays
//! below the page.
//!
//! Until the page's program begins, the page is nothing but its own color. So then we paint that color and Chromium hears nothing of it.
//! Afterwards Chromium has to hear of it, to draw its picture again. There the color goes over the white right after it. Both are drawn
//! to the screen, so a slow computer could show the white in between, but by then the page's picture is there or comes at once.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetDC, GetUpdateRect, HDC,
    PAINTSTRUCT, ReleaseDC,
};
use windows::Win32::UI::Shell::{DefSubclassProc, GetWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::WM_PAINT;

use crate::first_color::FirstColor;

/// The number of our procedure at the window. It has no other.
const PAINTS: usize = 1;

/// Gives this window of a page a color of its own. Call it before the window is shown, and again for another color.
/// `has_begun` says whether the page's program has called already.
pub(super) fn give(page: HWND, color: [u8; 3], has_begun: bool) {
    keep(page, FirstColor::new(color, has_begun));
}

/// The page's program begins, and draws soon.
pub(super) fn begins(page: HWND) {
    if let Some(known) = known(page) {
        keep(page, known.begun());
    }
}

fn known(page: HWND) -> Option<FirstColor> {
    let mut known = 0;
    // SAFETY: the window is of this thread, and `known` outlives the call.
    let has = unsafe { GetWindowSubclass(page, Some(painted), PAINTS, Some(&raw mut known)) };
    has.as_bool().then(|| FirstColor::of_number(known))
}

fn keep(page: HWND, color: FirstColor) {
    // When Windows refuses, the page is white until its first picture.
    // SAFETY: the window is of this thread, `painted` lives as long as the program, and the number is a color and no address.
    let _ = unsafe { SetWindowSubclass(page, Some(painted), PAINTS, color.number()) };
}

extern "system" fn painted(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    color: usize,
) -> LRESULT {
    let color = FirstColor::of_number(color);
    let plain = COLORREF(color.color());
    if message == WM_PAINT && color.is_all() {
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: the window is of this thread, and `paint` outlives both calls. Without a context nothing is drawn.
        unsafe {
            let context = BeginPaint(window, &raw mut paint);
            fill(context, paint.rcPaint, plain);
            // It always answers yes.
            let _ = EndPaint(window, &raw const paint);
        }
        return LRESULT(0);
    }
    let mut area = RECT::default();
    // Chromium's own painting ends the need for it, so the place is asked for before.
    // SAFETY: the call only reads, and `area` outlives it.
    let paints = message == WM_PAINT
        && unsafe { GetUpdateRect(window, Some(&raw mut area), false) }.as_bool();
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    let answer = unsafe { DefSubclassProc(window, message, w, l) };
    if paints {
        // SAFETY: the window is of this thread, and the context is given back here.
        unsafe {
            let context = GetDC(Some(window));
            fill(context, area, plain);
            ReleaseDC(Some(window), context);
        }
    }
    answer
}

fn fill(context: HDC, area: RECT, color: COLORREF) {
    // SAFETY: the brush that is made here is given back here. `area` outlives the call.
    unsafe {
        let brush = CreateSolidBrush(color);
        // What stays white is white until the page's first picture.
        FillRect(context, &raw const area, brush);
        // Nobody else has it.
        let _ = DeleteObject(brush.into());
    }
}
