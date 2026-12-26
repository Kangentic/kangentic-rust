//! A message with buttons as Electron shows it on Windows (`message_box_win.cc`): the message as a headline over its
//! detail, a button that Windows has a word for as Windows writes it, and the others as links unless they are plain.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::{
    PFTASKDIALOGCALLBACK, TASKDIALOG_BUTTON, TASKDIALOG_COMMON_BUTTON_FLAGS, TASKDIALOGCONFIG,
    TASKDIALOGCONFIG_0, TD_ERROR_ICON, TD_WARNING_ICON, TDCBF_CANCEL_BUTTON, TDCBF_CLOSE_BUTTON,
    TDCBF_NO_BUTTON, TDCBF_OK_BUTTON, TDCBF_RETRY_BUTTON, TDCBF_YES_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_POSITION_RELATIVE_TO_WINDOW, TDF_SIZE_TO_CONTENT, TDF_USE_COMMAND_LINKS, TaskDialogIndirect,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, IDCLOSE, IDNO, IDOK, IDRETRY, IDYES};
use windows::core::{HSTRING, PCWSTR};

use crate::window_messages::ShownMessage;

/// Windows has the small numbers for its own buttons.
const FIRST_OWN: i32 = 100;

/// The button of Windows with this name, if it has one.
fn of_windows(name: &str) -> Option<(TASKDIALOG_COMMON_BUTTON_FLAGS, i32)> {
    let (flag, id) = match name.to_ascii_lowercase().as_str() {
        "ok" => (TDCBF_OK_BUTTON, IDOK),
        "yes" => (TDCBF_YES_BUTTON, IDYES),
        "no" => (TDCBF_NO_BUTTON, IDNO),
        "cancel" => (TDCBF_CANCEL_BUTTON, IDCANCEL),
        "retry" => (TDCBF_RETRY_BUTTON, IDRETRY),
        "close" => (TDCBF_CLOSE_BUTTON, IDCLOSE),
        _ => return None,
    };
    Some((flag, id.0))
}

#[derive(Debug, Default, PartialEq)]
struct Buttons {
    of_windows: TASKDIALOG_COMMON_BUTTON_FLAGS,
    own: Vec<(i32, HSTRING)>,
    /// The number of each button, in the order of the message.
    ids: Vec<i32>,
}

fn buttons_of(message: &ShownMessage) -> Buttons {
    let mut buttons = Buttons::default();
    for (own, name) in (FIRST_OWN..).zip(&message.buttons) {
        let id = match of_windows(name).filter(|_| !message.plain_buttons) {
            Some((flag, id)) => {
                buttons.of_windows |= flag;
                id
            }
            None => {
                buttons.own.push((own, HSTRING::from(name)));
                own
            }
        };
        buttons.ids.push(id);
    }
    buttons
}

/// Shows it and waits for the person, so it needs a thread that may wait. The answer is the pressed button.
pub fn show(parent: Option<isize>, message: &ShownMessage) -> windows::core::Result<usize> {
    show_with(parent, message, None)
}

fn show_with(
    parent: Option<isize>,
    message: &ShownMessage,
    heard: PFTASKDIALOGCALLBACK,
) -> windows::core::Result<usize> {
    let buttons = buttons_of(message);
    let own: Vec<TASKDIALOG_BUTTON> = buttons
        .own
        .iter()
        .map(|(id, name)| TASKDIALOG_BUTTON {
            nButtonID: *id,
            pszButtonText: PCWSTR(name.as_ptr()),
        })
        .collect();
    let title = HSTRING::from(&message.title);
    let headline = HSTRING::from(&message.message);
    let detail = HSTRING::from(&message.detail);
    // The fields of the configuration are packed, so the flags are put together before it.
    let mut flags = TDF_SIZE_TO_CONTENT | TDF_ALLOW_DIALOG_CANCELLATION;
    if !own.is_empty() && !message.plain_buttons {
        flags |= TDF_USE_COMMAND_LINKS;
    }
    let parent = parent
        .map(|parent| HWND(parent as *mut _))
        // SAFETY: it only looks the window up, and a window that is gone is not enabled.
        .filter(|parent| unsafe { IsWindowEnabled(*parent) }.as_bool());
    if parent.is_some() {
        flags |= TDF_POSITION_RELATIVE_TO_WINDOW;
    }
    let mut config = TASKDIALOGCONFIG {
        cbSize: u32::try_from(size_of::<TASKDIALOGCONFIG>()).unwrap_or_default(),
        hwndParent: parent.unwrap_or_default(),
        dwFlags: flags,
        dwCommonButtons: buttons.of_windows,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: if message.is_error {
                TD_ERROR_ICON
            } else {
                TD_WARNING_ICON
            },
        },
        cButtons: u32::try_from(own.len()).unwrap_or_default(),
        pButtons: own.as_ptr(),
        nDefaultButton: message
            .default_button
            .and_then(|button| buttons.ids.get(button).copied())
            .unwrap_or_default(),
        pfCallback: heard,
        ..Default::default()
    };
    if message.detail.is_empty() {
        config.pszContent = PCWSTR(headline.as_ptr());
    } else {
        config.pszMainInstruction = PCWSTR(headline.as_ptr());
        config.pszContent = PCWSTR(detail.as_ptr());
    }
    let mut pressed = 0;
    // SAFETY: the texts and the buttons live until the call is back, and it writes only to `pressed`.
    unsafe { TaskDialogIndirect(&raw const config, Some(&raw mut pressed), None, None) }?;
    Ok(buttons
        .ids
        .iter()
        .position(|id| *id == pressed)
        .unwrap_or_else(|| message.cancel_button.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, PoisonError};

    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Controls::{TASKDIALOG_NOTIFICATIONS, TDM_CLICK_BUTTON, TDN_CREATED};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetWindowTextW, PostMessageW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        SetWindowPos,
    };
    use windows::core::{BOOL, HRESULT};

    use super::*;

    fn message(buttons: &[&str], plain_buttons: bool) -> ShownMessage {
        ShownMessage {
            page: None,
            is_error: false,
            title: "The title".to_owned(),
            message: "The headline".to_owned(),
            detail: "The detail".to_owned(),
            buttons: buttons.iter().map(|&name| name.to_owned()).collect(),
            plain_buttons,
            default_button: Some(0),
            cancel_button: Some(1),
        }
    }

    #[test]
    fn windows_writes_the_buttons_it_has_words_for() {
        let links = buttons_of(&message(&["Open in default browser", "Close"], false));
        assert_eq!(links.of_windows, TDCBF_CLOSE_BUTTON);
        assert_eq!(links.own, [(100, HSTRING::from("Open in default browser"))]);
        assert_eq!(links.ids, [100, IDCLOSE.0]);

        let plain = buttons_of(&message(&["Retry", "Quit"], true));
        assert_eq!(plain.of_windows, TASKDIALOG_COMMON_BUTTON_FLAGS::default());
        assert_eq!(plain.ids, [100, 101]);

        let german = buttons_of(&message(&["Wiederholen", "Schließen"], false));
        assert_eq!(german.ids, [100, 101]);
    }

    /// What the dialog had in it, and the button to press.
    static SEEN: Mutex<(Vec<String>, i32)> = Mutex::new((Vec::new(), 0));

    unsafe extern "system" fn note_a_text(window: HWND, _data: LPARAM) -> BOOL {
        let mut text = [0; 200];
        // SAFETY: Windows gave the window, and the text has room of its own.
        let length = unsafe { GetWindowTextW(window, &mut text) };
        let text = String::from_utf16_lossy(&text[..usize::try_from(length).unwrap_or_default()]);
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        if !text.is_empty() {
            seen.0.push(text);
        }
        true.into()
    }

    /// Windows tells of the dialog before it shows it. It is moved off the screens there and its button is pressed.
    unsafe extern "system" fn press_at_once(
        dialog: HWND,
        told: TASKDIALOG_NOTIFICATIONS,
        _first: WPARAM,
        _second: LPARAM,
        _data: isize,
    ) -> HRESULT {
        if told == TDN_CREATED {
            let away = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            // SAFETY: the dialog is the one of this call, on this thread. The function for its parts keeps nothing.
            unsafe {
                SetWindowPos(dialog, None, -30_000, -30_000, 0, 0, away).unwrap();
                let _ = EnumChildWindows(Some(dialog), Some(note_a_text), LPARAM(0));
                let press = SEEN.lock().unwrap_or_else(PoisonError::into_inner).1;
                let press = WPARAM(usize::try_from(press).unwrap());
                PostMessageW(Some(dialog), TDM_CLICK_BUTTON.0.cast_unsigned(), press, LPARAM(0)).unwrap();
            }
        }
        HRESULT(0)
    }

    fn pressed(shown: &ShownMessage, press: i32) -> (Vec<String>, usize) {
        *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = (Vec::new(), press);
        let _none = crate::window_calls::system::NoneActivated::new().unwrap();
        let answer = show_with(None, shown, Some(press_at_once)).unwrap();
        let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner).0.clone();
        (seen, answer)
    }

    /// The dialogs are off the screens and gone at once, and none takes the keyboard.
    #[test]
    fn the_dialog_of_windows_has_the_apps_own_words_and_answers() {
        let plain = message(&["Try again", "Quit"], true);
        let (texts, answer) = pressed(&plain, 100);
        assert!(texts.contains(&"Try again".to_owned()), "{texts:?}");
        assert!(texts.contains(&"Quit".to_owned()), "{texts:?}");
        assert_eq!(answer, 0);
        assert_eq!(pressed(&plain, 101).1, 1);
        // Escape.
        assert_eq!(pressed(&plain, IDCANCEL.0).1, 1);

        let links = message(&["Open in default browser", "Close"], false);
        let (texts, answer) = pressed(&links, IDCLOSE.0);
        assert!(texts.contains(&"Open in default browser".to_owned()), "{texts:?}");
        assert_eq!(answer, 1);
        assert_eq!(pressed(&links, 100).1, 0);
    }
}
