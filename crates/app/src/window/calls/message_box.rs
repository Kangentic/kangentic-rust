//! A message with buttons as Electron shows it on Windows (`message_box_win.cc`): the message as a headline over its
//! detail, a button that Windows has a word for as Windows writes it, and the others as links unless they are plain.

use windows::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::UI::Controls::{
    PFTASKDIALOGCALLBACK, TASKDIALOG_BUTTON, TASKDIALOG_COMMON_BUTTON_FLAGS, TASKDIALOG_FLAGS,
    TASKDIALOG_NOTIFICATIONS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_ERROR_ICON, TD_WARNING_ICON,
    TDCBF_CANCEL_BUTTON, TDCBF_CLOSE_BUTTON, TDCBF_NO_BUTTON, TDCBF_OK_BUTTON, TDCBF_RETRY_BUTTON,
    TDCBF_YES_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW,
    TDF_SIZE_TO_CONTENT, TDF_USE_COMMAND_LINKS, TDN_BUTTON_CLICKED, TaskDialogIndirect,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, IDCLOSE, IDNO, IDOK, IDRETRY, IDYES};
use windows::core::{HRESULT, HSTRING, PCWSTR};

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

/// The headline and the text under it. A message without a detail has no headline.
fn texts_of(message: &ShownMessage) -> (Option<&str>, &str) {
    if message.detail.is_empty() {
        (None, &message.message)
    } else {
        (Some(&message.message), &message.detail)
    }
}

fn flags_of(message: &ShownMessage, buttons: &Buttons, has_parent: bool) -> TASKDIALOG_FLAGS {
    let mut flags = TDF_SIZE_TO_CONTENT | TDF_ALLOW_DIALOG_CANCELLATION;
    if !buttons.own.is_empty() && !message.plain_buttons {
        flags |= TDF_USE_COMMAND_LINKS;
    }
    if has_parent {
        flags |= TDF_POSITION_RELATIVE_TO_WINDOW;
    }
    flags
}

fn icon_of(message: &ShownMessage) -> PCWSTR {
    if message.is_error {
        TD_ERROR_ICON
    } else {
        TD_WARNING_ICON
    }
}

/// The number of the button that Enter presses. With 0 Windows chooses.
fn default_of(message: &ShownMessage, buttons: &Buttons) -> i32 {
    let button = message
        .default_button
        .and_then(|button| buttons.ids.get(button));
    button.copied().unwrap_or_default()
}

/// What the dialog's own calls need.
struct Heard {
    ids: Vec<i32>,
    /// Of a test.
    first: PFTASKDIALOGCALLBACK,
}

/// Other programs press buttons in dialogs by number. One that this box did not make changes nothing, as in Electron.
unsafe extern "system" fn hear(
    dialog: HWND,
    told: TASKDIALOG_NOTIFICATIONS,
    first: WPARAM,
    second: LPARAM,
    data: isize,
) -> HRESULT {
    // SAFETY: it is the address that `show_with` gave, and that call waits until the dialog is gone.
    let heard = unsafe { &*(data as *const Heard) };
    if let Some(of_test) = heard.first {
        // The test only listens in. The answer to Windows is the one below.
        // SAFETY: these are the arguments that Windows gave.
        let _ = unsafe { of_test(dialog, told, first, second, data) };
    }
    let pressed = i32::try_from(first.0).unwrap_or_default();
    if told == TDN_BUTTON_CLICKED && pressed != IDCANCEL.0 && !heard.ids.contains(&pressed) {
        return S_FALSE;
    }
    S_OK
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
    let (headline, content) = texts_of(message);
    let headline = headline.map(HSTRING::from);
    let content = HSTRING::from(content);
    let parent = parent
        .map(|parent| HWND(parent as *mut _))
        // SAFETY: it only looks the window up, and a window that is gone is not enabled.
        .filter(|parent| unsafe { IsWindowEnabled(*parent) }.as_bool());
    let heard = Heard {
        ids: buttons.ids.clone(),
        first: heard,
    };
    let config = TASKDIALOGCONFIG {
        cbSize: u32::try_from(size_of::<TASKDIALOGCONFIG>()).unwrap_or_default(),
        hwndParent: parent.unwrap_or_default(),
        dwFlags: flags_of(message, &buttons, parent.is_some()),
        dwCommonButtons: buttons.of_windows,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: icon_of(message),
        },
        pszMainInstruction: headline
            .as_ref()
            .map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr())),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: u32::try_from(own.len()).unwrap_or_default(),
        pButtons: own.as_ptr(),
        nDefaultButton: default_of(message, &buttons),
        pfCallback: Some(hear),
        lpCallbackData: (&raw const heard) as isize,
        ..Default::default()
    };
    let mut pressed = 0;
    // SAFETY: the texts, the buttons and `heard` live until the call is back, and it writes only to `pressed`.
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

    use windows::Win32::UI::Controls::{TDM_CLICK_BUTTON, TDN_CREATED};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetWindowTextW, PostMessageW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        SetWindowPos,
    };
    use windows::core::BOOL;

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

    /// `ShowTaskDialogWstr` of Electron 45.8.2.
    #[test]
    fn the_box_is_put_together_as_electron_does() {
        let mut shown = message(&["Open in default browser", "Close"], false);
        let buttons = buttons_of(&shown);
        assert_eq!(texts_of(&shown), (Some("The headline"), "The detail"));
        assert_eq!(icon_of(&shown), TD_WARNING_ICON);
        assert_eq!(default_of(&shown, &buttons), 100);
        let always = TDF_SIZE_TO_CONTENT | TDF_ALLOW_DIALOG_CANCELLATION;
        assert_eq!(
            flags_of(&shown, &buttons, false),
            always | TDF_USE_COMMAND_LINKS
        );

        shown.detail.clear();
        shown.is_error = true;
        shown.default_button = Some(1);
        assert_eq!(texts_of(&shown), (None, "The headline"));
        assert_eq!(icon_of(&shown), TD_ERROR_ICON);
        assert_eq!(default_of(&shown, &buttons), IDCLOSE.0);
        for none in [None, Some(2)] {
            shown.default_button = none;
            assert_eq!(default_of(&shown, &buttons), 0);
        }

        let plain = message(&["Retry", "Quit"], true);
        let over_a_window = always | TDF_POSITION_RELATIVE_TO_WINDOW;
        assert_eq!(flags_of(&plain, &buttons_of(&plain), true), over_a_window);
    }

    /// What the dialog had in it, and the buttons to press.
    static SEEN: Mutex<(Vec<String>, Vec<i32>)> = Mutex::new((Vec::new(), Vec::new()));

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
                let presses = SEEN
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .1
                    .clone();
                for press in presses {
                    let press = WPARAM(usize::try_from(press).unwrap());
                    PostMessageW(
                        Some(dialog),
                        TDM_CLICK_BUTTON.0.cast_unsigned(),
                        press,
                        LPARAM(0),
                    )
                    .unwrap();
                }
            }
        }
        HRESULT(0)
    }

    fn pressed(shown: &ShownMessage, presses: &[i32]) -> (Vec<String>, usize) {
        *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = (Vec::new(), presses.to_vec());
        let _none = crate::window::calls::system::NoneActivated::new().unwrap();
        let answer = show_with(None, shown, Some(press_at_once)).unwrap();
        let seen = SEEN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .clone();
        (seen, answer)
    }

    /// The dialogs are off the screens and gone at once, and none takes the keyboard.
    #[test]
    fn the_dialog_of_windows_has_the_apps_own_words_and_answers() {
        let plain = message(&["Try again", "Quit"], true);
        let (texts, answer) = pressed(&plain, &[100]);
        assert!(texts.contains(&"Try again".to_owned()), "{texts:?}");
        assert!(texts.contains(&"Quit".to_owned()), "{texts:?}");
        assert_eq!(answer, 0);
        assert_eq!(pressed(&plain, &[101]).1, 1);
        // Escape.
        assert_eq!(pressed(&plain, &[IDCANCEL.0]).1, 1);

        let links = message(&["Open in default browser", "Close"], false);
        let (texts, answer) = pressed(&links, &[IDCLOSE.0]);
        assert!(
            texts.contains(&"Open in default browser".to_owned()),
            "{texts:?}"
        );
        assert_eq!(answer, 1);
        assert_eq!(pressed(&links, &[100]).1, 0);
        // It has no button of this number, so the box stays until the next one.
        assert_eq!(pressed(&links, &[IDOK.0, 100]).1, 0);
    }
}
