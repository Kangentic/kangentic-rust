//! The color over a pane while an agent drives it: a see-through window above the page, in the pane's own. It moves,
//! hides and is cut with the pane, and no picture of the page has it, because it is not in the page. The mouse goes
//! through it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{PaneError, Tint};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GetClientRect, HWND_TOP,
    KillTimer, LWA_ALPHA, RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, WM_DESTROY, WM_ERASEBKGND, WM_TIMER,
    WNDCLASSW, WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};
use windows::core::{PCWSTR, w};

use super::system_error;

const CLASS: PCWSTR = w!("AppBrowserPaneTint");
const TIMER: usize = 1;
/// Windows rounds it up to its own step, about 16 ms.
const STEP_MS: u32 = 10;

struct Fade {
    color: [u8; 3],
    from: f64,
    to: f64,
    began: Instant,
    lasts: Duration,
}

impl Fade {
    /// How strong it is now, and whether it stays so.
    fn now(&self) -> (f64, bool) {
        let passed = self.began.elapsed();
        if passed >= self.lasts {
            return (self.to, true);
        }
        let part = passed.as_secs_f64() / self.lasts.as_secs_f64();
        ((self.to - self.from).mul_add(eased(part), self.from), false)
    }
}

/// `cubic-bezier(0.4, 0, 0.2, 1)`, by which the original's styles change everything. `part` is how much of the time is over.
fn eased(part: f64) -> f64 {
    let curve = |at: f64, first: f64, second: f64| {
        let left = 1.0 - at;
        3.0 * left * left * at * first + 3.0 * left * at * at * second + at * at * at
    };
    // The time only grows along the curve. Twenty halves are finer than any step of a color.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let middle = f64::midpoint(low, high);
        if curve(middle, 0.4, 0.2) < part {
            low = middle;
        } else {
            high = middle;
        }
    }
    curve(f64::midpoint(low, high), 0.0, 1.0)
}

thread_local! {
    /// By window. Never dropped: Windows ends a window of this thread after what the thread holds is gone.
    static FADES: ManuallyDrop<RefCell<HashMap<isize, Fade>>> = ManuallyDrop::new(RefCell::default());
}

fn key(window: HWND) -> isize {
    window.0 as isize
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => step(window),
        WM_ERASEBKGND => {
            let color = FADES.with(|fades| fades.borrow().get(&key(window)).map(|fade| fade.color));
            if let Some(color) = color {
                fill(window, HDC(w.0 as *mut _), color);
                return LRESULT(1);
            }
        }
        WM_DESTROY => {
            FADES.with(|fades| fades.borrow_mut().remove(&key(window)));
        }
        _ => {}
    }
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn fill(window: HWND, context: HDC, [red, green, blue]: [u8; 3]) {
    let mut area = RECT::default();
    let color = COLORREF(u32::from_le_bytes([red, green, blue, 0]));
    // SAFETY: `context` is the one Windows gave with the message, for this window. The brush is made and deleted here.
    // What fails leaves the window as it was.
    unsafe {
        if GetClientRect(window, &raw mut area).is_ok() {
            let brush = CreateSolidBrush(color);
            FillRect(context, &raw const area, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

/// Shows how strong it is by now, and takes the window away once nothing of it is left.
fn step(window: HWND) {
    let now = FADES.with(|fades| fades.borrow().get(&key(window)).map(Fade::now));
    let Some((opacity, is_over)) = now else {
        return;
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is between 0 and 255"
    )]
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    // SAFETY: `window` was made by `fade` on this thread.
    unsafe {
        // A call that fails leaves it as it was.
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA);
        if is_over {
            let _ = KillTimer(Some(window), TIMER);
            if alpha == 0 {
                let _ = DestroyWindow(window);
            }
        }
    }
}

fn of(host: HWND) -> Option<HWND> {
    // SAFETY: the call only reads, and the class name is a constant.
    unsafe { FindWindowExW(Some(host), None, CLASS, PCWSTR::null()) }.ok()
}

/// Goes from the strength it has now to the wanted one.
pub(super) fn fade(host: HWND, tint: Tint) -> Result<(), PaneError> {
    let window = match of(host) {
        Some(window) => window,
        None if tint.opacity <= 0.0 => return Ok(()),
        None => create(host)?,
    };
    FADES.with(|fades| {
        let mut fades = fades.borrow_mut();
        let from = fades.get(&key(window)).map_or(0.0, |fade| fade.now().0);
        let fade = Fade {
            color: tint.color,
            from,
            to: tint.opacity,
            began: Instant::now(),
            lasts: tint.fade,
        };
        fades.insert(key(window), fade);
    });
    step(window);
    fit(host);
    if of(host).is_some() {
        // SAFETY: `window` is there and belongs to this thread. Its procedure hears the timer.
        unsafe { SetTimer(Some(window), TIMER, STEP_MS, None) };
    }
    Ok(())
}

fn create(host: HWND) -> Result<HWND, PaneError> {
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the class again
    // fails and leaves the first one, which is the same. `host` belongs to this thread, and ends this window with itself.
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
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        let (parent, instance) = (Some(host), Some(instance));
        CreateWindowExW(
            style,
            CLASS,
            PCWSTR::null(),
            WS_CHILD,
            0,
            0,
            0,
            0,
            parent,
            None,
            instance,
            None,
        )
        .map_err(|error| system_error(&error))
    }
}

/// As large as the pane, and above its page. Does nothing where there is no tint.
pub(super) fn fit(host: HWND) {
    let Some(window) = of(host) else { return };
    let mut area = RECT::default();
    // SAFETY: both windows belong to this thread.
    unsafe {
        if GetClientRect(host, &raw mut area).is_ok() {
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            // A size that cannot be read or set leaves the last one.
            let _ = SetWindowPos(window, Some(HWND_TOP), 0, 0, area.right, area.bottom, flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values are those of the curve in a style sheet.
    #[test]
    fn a_fade_follows_the_curve_of_the_original() {
        for (part, wanted) in [(0.0, 0.0), (0.5, 0.7756), (1.0, 1.0)] {
            let now = eased(part);
            assert!((now - wanted).abs() < 0.001, "{part}: {now}");
        }
    }

    #[test]
    fn a_color_that_came_stays() {
        let fade = |lasts| Fade {
            color: [0; 3],
            from: 0.2,
            to: 0.8,
            began: Instant::now(),
            lasts,
        };
        assert_eq!(fade(Duration::ZERO).now(), (0.8, true));
        let (strength, stays) = fade(Duration::from_secs(3600)).now();
        assert!((strength - 0.2).abs() < 0.01 && !stays, "{strength}");
    }
}
