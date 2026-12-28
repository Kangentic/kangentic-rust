//! What the main window on Windows has to know before it is made, so that it is right from its first moment on the screen.
//!
//! The window shows long before the browser in it draws. A color or a place that is put right afterwards would be seen.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SetWindowPlacement,
    USER_DEFAULT_SCREEN_DPI, WINDOWPLACEMENT,
};
use windows::core::w;

/// How far the page lies inside the window's corner, in pixels of the glass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Border {
    /// The right side and the bottom have as much.
    pub left: i32,
    pub top: i32,
}

/// Tells a maximized window which place it goes back to. Nothing on the screen changes.
pub fn restore_to(window: HWND, place: RECT) -> windows::core::Result<()> {
    let mut now = WINDOWPLACEMENT {
        length: u32::try_from(size_of::<WINDOWPLACEMENT>()).unwrap_or_default(),
        ..WINDOWPLACEMENT::default()
    };
    // SAFETY: `now` says its own size and outlives both calls. Windows refuses a window that is gone.
    unsafe {
        GetWindowPlacement(window, &raw mut now)?;
        now.rcNormalPosition = place;
        SetWindowPlacement(window, &raw const now)
    }
}

/// Whether Windows shows its programs dark. The window library asks the same once there is a window.
pub fn prefers_dark() -> bool {
    let mut is_light = 1_u32;
    let mut size = u32::try_from(size_of::<u32>()).unwrap_or_default();
    // SAFETY: the value goes into a number of the size that is told, and both outlive the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut is_light).cast()),
            Some(&raw mut size),
        )
    };
    // Without the value Windows is light.
    read.is_ok() && is_light == 0
}

/// The border of a window without the system's title bar, on a display with this scale. The window library keeps it free
/// around the page, for the shadow and to make the window larger.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a scale is between 1 and 5"
)]
pub fn border(scale: f64) -> Border {
    let dpi = (f64::from(USER_DEFAULT_SCREEN_DPI) * scale).round() as u32;
    // SAFETY: both take numbers and give one. An unknown display gives 0.
    let left = unsafe {
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    };
    // Windows 11 needs a line at the top, and Windows 10 none.
    let top = if is_windows_11() {
        scale.round() as i32
    } else {
        0
    };
    Border { left, top }
}

fn is_windows_11() -> bool {
    let build = sysinfo::System::kernel_version().and_then(|build| build.parse::<u32>().ok());
    build.is_some_and(|build| build >= 22_000)
}
