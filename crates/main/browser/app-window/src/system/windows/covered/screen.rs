//! Whether the screen is off, as it is after a while without a person. Chromium counts each window as covered then.

use std::cell::Cell;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, HWND_MESSAGE,
    PBT_POWERSETTINGCHANGE, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_POWERBROADCAST,
    WNDCLASSW,
};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("AppScreenPower");

thread_local! {
    /// None until Windows has said it.
    static IS_ON: Cell<Option<bool>> = const { Cell::new(None) };
}

/// In doubt somebody looks at it.
pub(super) fn is_off() -> bool {
    IS_ON.get() == Some(false)
}

/// Hears from now on when the screen goes off and on. Windows says at once which of the two it is. Nobody sees the window that it says it to.
pub(super) fn follow() {
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        lpszClassName: CLASS,
        ..WNDCLASSW::default()
    };
    // SAFETY: the class name is a constant and `procedure` lives as long as the program. Registering the class again fails and
    // leaves the first one, which is the same. The window is of this thread, which has it until the program ends.
    unsafe {
        RegisterClassW(&raw const class);
        let (look, style) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
        let parent = Some(HWND_MESSAGE);
        let window = CreateWindowExW(
            look, CLASS, None, style, 0, 0, 0, 0, parent, None, None, None,
        );
        let window = HANDLE(window.unwrap_or_default().0);
        let what = GUID_SESSION_DISPLAY_STATUS;
        // Without it a page draws on while the screen is off.
        let _ =
            RegisterPowerSettingNotification(window, &raw const what, DEVICE_NOTIFY_WINDOW_HANDLE);
    }
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_POWERBROADCAST && w.0 == PBT_POWERSETTINGCHANGE as usize {
        // SAFETY: Windows hands in a setting with this message, and it lives until the answer. Null is no setting.
        if let Some(setting) = unsafe { (l.0 as *const POWERBROADCAST_SETTING).as_ref() }
            && setting.PowerSetting == GUID_SESSION_DISPLAY_STATUS
        {
            // 2 is a screen that is dimmed.
            let is_on = setting.Data[0] != 0;
            if IS_ON.replace(Some(is_on)) != Some(is_on) {
                super::look_in(super::TOGETHER);
            }
        }
    }
    // SAFETY: Windows calls this with the message's own arguments, and they are passed on unchanged.
    unsafe { DefWindowProcW(window, message, w, l) }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use tao::platform::windows::WindowExtWindows as _;
    use tauri_runtime::RuntimeInitArgs;
    use windows::Win32::System::SystemServices::GUID_SESSION_USER_PRESENCE;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
    use windows::core::GUID;

    use super::super::tests::far_away;
    use super::super::{TIMER, WATCHED, follow_cover, rings};
    use super::*;
    use crate::cover::Sight;

    fn says(what: GUID, status: u8) {
        let setting = POWERBROADCAST_SETTING {
            PowerSetting: what,
            DataLength: 1,
            Data: [status],
        };
        let (what, setting) = (PBT_POWERSETTINGCHANGE as usize, &raw const setting);
        let (w, l) = (WPARAM(what), LPARAM(setting as isize));
        procedure(HWND::default(), WM_POWERBROADCAST, w, l);
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn a_screen_is_off_once_windows_says_so_and_dimmed_it_is_on() {
        assert!(!is_off(), "nobody has said anything");
        for (status, expected) in [(0, true), (2, false), (0, true), (1, false)] {
            says(GUID_SESSION_DISPLAY_STATUS, status);
            assert_eq!(is_off(), expected, "{status}");
            assert_ne!(super::super::TIMER.replace(0), 0, "somebody looks again");
        }
        says(GUID_SESSION_DISPLAY_STATUS, 1);
        assert_eq!(super::super::TIMER.get(), 0, "no news");
        says(GUID_SESSION_USER_PRESENCE, 0);
        assert!(!is_off(), "it is not about the screen");
    }

    /// Takes messages until Windows has said how the screen is.
    fn wait_for_windows() {
        let until = Instant::now() + Duration::from_secs(10);
        while IS_ON.get().is_none() && Instant::now() < until {
            let mut message = MSG::default();
            // SAFETY: `message` outlives both calls.
            unsafe {
                if PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&raw const message);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(IS_ON.get().is_some());
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn windows_says_at_once_whether_the_screen_is_on() {
        follow();
        wait_for_windows();
    }

    // runs-here: its window lies outside of all screens, takes no keyboard and goes with the test
    #[test]
    fn a_window_that_would_be_seen_rests_while_the_screen_is_off() {
        let events = super::super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = far_away(&events);
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        follow_cover(&window, move |is_covered| {
            hears.borrow_mut().push(is_covered);
        });
        // Whoever follows a window hears of the screen too.
        wait_for_windows();
        // It is there for a while.
        let earlier = Instant::now().checked_sub(Duration::from_secs(20)).unwrap();
        WATCHED.with(|all| {
            let mut all = all.borrow_mut();
            let watched = all.get_mut(&window.hwnd()).unwrap();
            watched.now(Sight::Away, earlier);
            watched.now(Sight::Covered, earlier);
        });
        // No message is taken from here on, so that only this test says how the screen is.
        for (status, told) in [(0, &[true][..]), (1, &[true, false][..])] {
            says(GUID_SESSION_DISPLAY_STATUS, status);
            rings(HWND::default(), 0, TIMER.get(), 0);
            assert_eq!(*heard.borrow(), told, "{status}");
        }
    }
}
