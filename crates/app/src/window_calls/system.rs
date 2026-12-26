//! What each system does in its own way: a notice, a picture of a page, and a window that is shown without the keyboard.

use super::Error;
use crate::window_messages::{NoticeEnd, Place, ShownNotice};

#[cfg(windows)]
pub use on_windows::{capture, show_notice};
#[cfg(all(windows, test))]
pub use quietly::NoneActivated;
#[cfg(all(windows, feature = "devtools"))]
pub use quietly::{end_menu, is_in_front};
#[cfg(windows)]
pub use quietly::{keeping_the_keyboard, let_another_program_come_to_the_front};

/// `showInactive`, which the window library does not have.
#[cfg(windows)]
mod quietly {
    use tauri::WebviewWindow;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, CallNextHookEx, HCBT_ACTIVATE, HHOOK, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_CBT,
    };

    /// Windows lets a program come to the front only when the one that a person just started allows it.
    pub fn let_another_program_come_to_the_front() {
        // SAFETY: it takes a number and touches no memory. It fails when this program is not in front itself, and then
        // the other window's button in the taskbar blinks.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }

    /// Closes the menu that this window of the system has open. The menu holds up the thread of the windows until it is
    /// gone, so this only leaves a message there.
    #[cfg(feature = "devtools")]
    pub fn end_menu(window: isize) -> windows::core::Result<()> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CANCELMODE};

        let window = HWND(window as *mut std::ffi::c_void);
        // SAFETY: the message carries no pointer. Windows refuses a window that is gone.
        unsafe { PostMessageW(Some(window), WM_CANCELMODE, WPARAM(0), LPARAM(0)) }
    }

    /// Whether a person works in this window of the system.
    #[cfg(feature = "devtools")]
    pub fn is_in_front(window: isize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        // SAFETY: it takes nothing and gives a number, which is only compared.
        let front = unsafe { GetForegroundWindow() };
        !front.is_invalid() && front.0 as isize == window
    }

    /// While it is there, no window of this thread is activated.
    pub struct NoneActivated(HHOOK);

    impl NoneActivated {
        pub fn new() -> windows::core::Result<Self> {
            // SAFETY: the hook is for this thread alone, so its function needs no library, and lives in this program.
            let hook = unsafe { SetWindowsHookExW(WH_CBT, Some(refuse), None, GetCurrentThreadId()) };
            hook.map(Self)
        }
    }

    impl Drop for NoneActivated {
        fn drop(&mut self) {
            // SAFETY: the hook is the one that `new` got, and is taken away once. It fails only when it is gone.
            let _ = unsafe { UnhookWindowsHookEx(self.0) };
        }
    }

    unsafe extern "system" fn refuse(code: i32, first: WPARAM, second: LPARAM) -> LRESULT {
        if u32::try_from(code) == Ok(HCBT_ACTIVATE) {
            return LRESULT(1);
        }
        // SAFETY: Windows gave these values to this hook, and they go on as they are.
        unsafe { CallNextHookEx(None, code, first, second) }
    }

    /// Call it on the thread of the windows. `show` runs there at once.
    pub fn keeping_the_keyboard(
        _window: &WebviewWindow,
        show: impl FnOnce() -> tauri::Result<()>,
    ) -> tauri::Result<()> {
        let none_activated = NoneActivated::new();
        if let Err(error) = &none_activated {
            eprintln!("kangentic-app: a window may take the keyboard: {error}");
        }
        show()
    }
}

#[cfg(windows)]
mod on_windows {
    use std::sync::{Mutex, PoisonError};

    use serde_json::{Value, json};
    use tauri::WebviewWindow;
    use tokio::sync::{mpsc, oneshot};
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        ToastDismissalReason, ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification,
        ToastNotificationManager,
    };
    use windows::core::{HSTRING, IInspectable};

    use super::{Error, NoticeEnd, Place, ShownNotice};

    /// Shows it, and waits until the person clicks it or puts it away. One that only slid into the list of Windows can
    /// still be clicked there.
    pub async fn show_notice(notice: ShownNotice, app_id: &str) -> Result<NoticeEnd, Error> {
        let (tell, mut told) = mpsc::unbounded_channel();
        let toast = toast_of(&notice)?;
        let clicked = tell.clone();
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            move |_, _| {
                // Fails only when it has ended already.
                let _ = clicked.send(NoticeEnd::Clicked);
                Ok(())
            },
        ))?;
        let closed = tell.clone();
        toast.Dismissed(
            &TypedEventHandler::<ToastNotification, ToastDismissedEventArgs>::new(move |_, why| {
                let timed_out = why.as_ref().map(ToastDismissedEventArgs::Reason).transpose()?;
                if timed_out != Some(ToastDismissalReason::TimedOut) {
                    let _ = closed.send(NoticeEnd::Closed);
                }
                Ok(())
            }),
        )?;
        toast.Failed(
            &TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_, why| {
                let code = why.as_ref().map(ToastFailedEventArgs::ErrorCode).transpose()?;
                let why = code.map(|code| code.message()).unwrap_or_default();
                let _ = tell.send(NoticeEnd::Failed(why));
                Ok(())
            }),
        )?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?.Show(&toast)?;
        // The notice is held until here, so that it can still be clicked.
        let end = told.recv().await.unwrap_or(NoticeEnd::Closed);
        drop(toast);
        Ok(end)
    }

    fn toast_of(notice: &ShownNotice) -> Result<ToastNotification, Error> {
        let page = XmlDocument::new()?;
        page.LoadXml(&HSTRING::from(xml_of(notice)))?;
        let toast = ToastNotification::CreateToastNotification(&page)?;
        if let Some(id) = &notice.id {
            toast.SetTag(&HSTRING::from(id))?;
        }
        toast.SetGroup(&HSTRING::from(&notice.group))?;
        Ok(toast)
    }

    pub(super) fn xml_of(notice: &ShownNotice) -> String {
        let silent = if notice.silent == Some(true) {
            r#"<audio silent="true"/>"#
        } else {
            ""
        };
        format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{silent}</toast>"#,
            as_xml(&notice.title),
            as_xml(&notice.body),
        )
    }

    /// XML has no other control characters than these three, not even written as numbers.
    fn as_xml(text: &str) -> String {
        let mut xml = String::with_capacity(text.len());
        for letter in text.chars() {
            match letter {
                '&' => xml.push_str("&amp;"),
                '<' => xml.push_str("&lt;"),
                '>' => xml.push_str("&gt;"),
                '\t' | '\n' | '\r' => xml.push(letter),
                '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
                other => xml.push(other),
            }
        }
        xml
    }

    /// The part of the page as a JPEG in base64, as sharp as it is on the screen.
    pub async fn capture(window: &WebviewWindow, place: Place) -> Result<Option<String>, Error> {
        let clip =
            json!({ "x": place.x, "y": place.y, "width": place.width, "height": place.height, "scale": 1 });
        let asked = json!({ "format": "jpeg", "quality": 90, "clip": clip }).to_string();
        let (tell, told) = oneshot::channel();
        let tell = Mutex::new(Some(tell));
        window.with_webview(move |webview| {
            let answered =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, answer| {
                    let answer = code.map(|()| answer);
                    if let Some(tell) = tell.lock().unwrap_or_else(PoisonError::into_inner).take() {
                        // Fails only when nobody waits any more.
                        let _ = tell.send(answer);
                    }
                    Ok(())
                }));
            // SAFETY: Tauri runs this on the thread of the web view. Both texts outlive the call, and WebView2 keeps
            // its own reference to the handler.
            let sent = unsafe {
                webview.controller().CoreWebView2().and_then(|view| {
                    let method = HSTRING::from("Page.captureScreenshot");
                    view.CallDevToolsProtocolMethod(&method, &HSTRING::from(asked), &answered)
                })
            };
            if let Err(error) = sent {
                // The handler went with the call, so the one who waits hears that nobody answers.
                eprintln!("kangentic-app: no picture of the page: {error}");
            }
        })?;
        let answer: Value = serde_json::from_str(&told.await??)?;
        Ok(answer.get("data").and_then(Value::as_str).map(str::to_owned))
    }
}

#[cfg(not(windows))]
pub use elsewhere::{capture, keeping_the_keyboard, let_another_program_come_to_the_front, show_notice};

#[cfg(not(windows))]
mod elsewhere {
    use notify_rust::{Notification, NotificationResponse};
    use tauri::WebviewWindow;

    use super::{Error, NoticeEnd, Place, ShownNotice};

    /// Only Windows has a program ask for that.
    pub fn let_another_program_come_to_the_front() {}

    pub async fn show_notice(notice: ShownNotice, _app_id: &str) -> Result<NoticeEnd, Error> {
        // It waits for the person on a thread of its own.
        let waiting = tokio::task::spawn_blocking(move || {
            let mut shown = Notification::new();
            shown.summary(&notice.title).body(&notice.body);
            #[cfg(target_os = "linux")]
            if notice.silent == Some(true) {
                shown.hint(notify_rust::Hint::SuppressSound(true));
            }
            if cfg!(target_os = "linux") {
                // Without an action the desktop never says that it was clicked.
                shown.action("default", "default");
            }
            let mut end = NoticeEnd::Closed;
            shown
                .show()?
                .wait_for_response(|response: &NotificationResponse| {
                    if !matches!(response, NotificationResponse::Closed(_)) {
                        end = NoticeEnd::Clicked;
                    }
                })?;
            Ok::<_, notify_rust::error::Error>(end)
        });
        Ok(waiting.await??)
    }

    pub fn keeping_the_keyboard(
        window: &WebviewWindow,
        show: impl FnOnce() -> tauri::Result<()>,
    ) -> tauri::Result<()> {
        window.set_focusable(false)?;
        let shown = show();
        window.set_focusable(true)?;
        shown
    }

    /// The web views there have no such call that Tauri passes on, so a report about the app goes without its picture.
    pub async fn capture(_window: &WebviewWindow, _place: Place) -> Result<Option<String>, Error> {
        Ok(None)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_notice_keeps_its_text_and_can_be_silent() {
        let mut notice = ShownNotice {
            title: "a < b & c".to_owned(),
            body: "one\u{1b}\ntwo".to_owned(),
            silent: Some(true),
            id: None,
            group: "tasks".to_owned(),
        };
        let xml = on_windows::xml_of(&notice);
        assert!(
            xml.contains("<text>a &lt; b &amp; c</text><text>one\ntwo</text>"),
            "{xml}"
        );
        assert!(xml.contains("silent"));
        notice.silent = None;
        assert!(!on_windows::xml_of(&notice).contains("silent"));
    }
}
