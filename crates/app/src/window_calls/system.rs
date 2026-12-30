//! What each system does in its own way: a notice, a picture of a page, and a window that is shown without the keyboard.

use super::Error;
#[cfg(windows)]
use crate::window_messages::Place;
use crate::window_messages::{NoticeEnd, ShownNotice};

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
    use crate::shell::WebviewWindow;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, CallNextHookEx, HCBT_ACTIVATE, HHOOK,
        SetWindowsHookExW, UnhookWindowsHookEx, WH_CBT,
    };

    /// Windows lets a program come to the front only when the one that a person just started allows it.
    pub fn let_another_program_come_to_the_front() {
        // It fails when this program is not in front itself. Then the other window's button in the
        // taskbar blinks, and there is no more to do.
        // SAFETY: it takes a number and touches no memory.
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
            let hook =
                unsafe { SetWindowsHookExW(WH_CBT, Some(refuse), None, GetCurrentThreadId()) };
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

    use crate::shell::WebviewWindow;
    use serde_json::{Value, json};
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
        toast.Dismissed(&TypedEventHandler::<
            ToastNotification,
            ToastDismissedEventArgs,
        >::new(move |_, why| {
            let timed_out = why
                .as_ref()
                .map(ToastDismissedEventArgs::Reason)
                .transpose()?;
            if timed_out != Some(ToastDismissalReason::TimedOut) {
                // It fails when the notice has ended already.
                let _ = closed.send(NoticeEnd::Closed);
            }
            Ok(())
        }))?;
        toast.Failed(
            &TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_, why| {
                let code = why
                    .as_ref()
                    .map(ToastFailedEventArgs::ErrorCode)
                    .transpose()?;
                let why = code.map(|code| code.message()).unwrap_or_default();
                let _ = tell.send(NoticeEnd::Failed(why));
                Ok(())
            }),
        )?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?
            .Show(&toast)?;
        // The notice is held until here, so that it can still be clicked.
        let end = told.recv().await.unwrap_or(NoticeEnd::Closed);
        drop(toast);
        Ok(end)
    }

    pub(super) fn toast_of(notice: &ShownNotice) -> Result<ToastNotification, Error> {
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
        let clip = json!({ "x": place.x, "y": place.y, "width": place.width, "height": place.height, "scale": 1 });
        let asked = json!({ "format": "jpeg", "quality": 90, "clip": clip }).to_string();
        let (tell, told) = oneshot::channel();
        let tell = Mutex::new(Some(tell));
        window.with_webview(move |webview| {
            let answered = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |code, answer| {
                    let answer = code.map(|()| answer);
                    if let Some(tell) = tell.lock().unwrap_or_else(PoisonError::into_inner).take() {
                        // Fails only when nobody waits any more.
                        let _ = tell.send(answer);
                    }
                    Ok(())
                },
            ));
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
        Ok(answer
            .get("data")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }
}

#[cfg(own_browser)]
pub use crate::own_browser::capture;
#[cfg(webkit)]
pub use crate::webkit::capture;
#[cfg(not(windows))]
pub use elsewhere::{keeping_the_keyboard, let_another_program_come_to_the_front, show_notice};

#[cfg(not(windows))]
mod elsewhere {
    use crate::shell::WebviewWindow;
    use notify_rust::{Notification, NotificationResponse};

    use super::{Error, NoticeEnd, ShownNotice};
    use crate::window::TITLE;

    /// Only Windows has a program ask for that.
    pub fn let_another_program_come_to_the_front() {}

    pub async fn show_notice(notice: ShownNotice, _app_id: &str) -> Result<NoticeEnd, Error> {
        // It waits for the person on a thread of its own.
        let waiting = tokio::task::spawn_blocking(move || {
            let mut shown = Notification::new();
            shown
                .appname(TITLE)
                .summary(&notice.title)
                .body(&notice.body);
            #[cfg(target_os = "linux")]
            {
                // The desktop takes the app's picture from there.
                shown.hint(notify_rust::Hint::DesktopEntry(
                    crate::shipped::PRODUCT.to_owned(),
                ));
                if notice.silent == Some(true) {
                    shown.hint(notify_rust::Hint::SuppressSound(true));
                }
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

    // runs-here: it goes to the list of Windows without a sound or a popup, and is taken out again
    #[test]
    fn windows_takes_a_notice_of_an_app_that_no_shortcut_names() {
        use kangentic_startup::windows::DEV_PROCESS_APP_ID;
        use windows::UI::Notifications::ToastNotificationManager;
        use windows::core::HSTRING;

        let id = format!("test-{}", std::process::id());
        let toast = on_windows::toast_of(&ShownNotice {
            title: "A test of the port".to_owned(),
            body: "It goes by itself".to_owned(),
            silent: Some(true),
            id: Some(id.clone()),
            group: "tests".to_owned(),
        })
        .unwrap();
        toast.SetSuppressPopup(true).unwrap();
        let app = HSTRING::from(DEV_PROCESS_APP_ID);
        ToastNotificationManager::CreateToastNotifierWithId(&app)
            .unwrap()
            .Show(&toast)
            .unwrap();
        let history = ToastNotificationManager::History().unwrap();
        let is_listed = || {
            let listed = history.GetHistoryWithId(&app).unwrap();
            listed.into_iter().any(|toast| toast.Tag().unwrap() == *id)
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !is_listed() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(is_listed());
        history
            .RemoveGroupedTagWithId(&HSTRING::from(&id), &HSTRING::from("tests"), &app)
            .unwrap();
    }
}

/// A desktop of its own, whose service for notices does what a person does.
#[cfg(all(test, target_os = "linux"))]
#[expect(
    clippy::unwrap_used,
    reason = "a test, which clippy knows only by a bare cfg(test)"
)]
mod on_a_desktop {
    use std::collections::HashMap;
    use std::process::Command;

    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
    use zbus::OwnedVariant;
    use zbus::object_server::SignalEmitter;

    use super::*;

    const OWN_DESKTOP: &str = "KANGENTIC_TEST_DESKTOP";

    #[derive(Debug, PartialEq, Eq)]
    struct Shown {
        app: String,
        title: String,
        body: String,
        actions: Vec<String>,
        is_silent: bool,
        entry: String,
    }

    struct Service(UnboundedSender<Shown>);

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Service {
        #[expect(clippy::too_many_arguments, reason = "the desktops agreed on them")]
        async fn notify(
            &self,
            app: String,
            _replaces: u32,
            _icon: String,
            title: String,
            body: String,
            actions: Vec<String>,
            hints: HashMap<String, OwnedVariant>,
            _timeout: i32,
            #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        ) -> u32 {
            let entry = hints
                .get("desktop-entry")
                .and_then(|entry| entry.downcast_ref::<String>().ok());
            let is_silent = hints
                .get("suppress-sound")
                .and_then(|silent| silent.downcast_ref::<bool>().ok());
            let is_clicked = title == "Click me";
            self.0
                .send(Shown {
                    app,
                    title,
                    body,
                    actions,
                    is_silent: is_silent.unwrap_or_default(),
                    entry: entry.unwrap_or_default(),
                })
                .unwrap();
            let emitter = emitter.into_owned();
            // After the answer, as a person is slower than it.
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let says = async {
                    if is_clicked {
                        Self::action_invoked(&emitter, 7, "default").await
                    } else {
                        Self::notification_closed(&emitter, 7, 2).await
                    }
                };
                zbus::block_on(says).unwrap();
            });
            7
        }

        fn get_capabilities(&self) -> Vec<String> {
            vec!["actions".to_owned(), "body".to_owned()]
        }

        #[zbus(signal)]
        async fn action_invoked(
            emitter: &SignalEmitter<'_>,
            id: u32,
            action: &str,
        ) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn notification_closed(
            emitter: &SignalEmitter<'_>,
            id: u32,
            reason: u32,
        ) -> zbus::Result<()>;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the VM"]
    async fn a_desktop_shows_a_notice_and_says_whether_it_was_clicked() {
        if std::env::var_os(OWN_DESKTOP).is_none() {
            let test = "window_calls::system::on_a_desktop::a_desktop_shows_a_notice_and_says_whether_it_was_clicked";
            let ran = Command::new("dbus-run-session")
                .arg("--")
                .arg(std::env::current_exe().unwrap())
                .args([test, "--exact", "--ignored", "--nocapture"])
                .env(OWN_DESKTOP, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            let why = String::from_utf8_lossy(&ran.stderr);
            assert!(
                ran.status.success() && said.contains("1 passed"),
                "{said}{why}"
            );
            return;
        }
        let (tell, mut told) = unbounded_channel();
        let _service = zbus::connection::Builder::session()
            .name("org.freedesktop.Notifications")
            .serve_at("/org/freedesktop/Notifications", Service(tell))
            .build()
            .await
            .unwrap();
        let notice = |title: &str, silent| ShownNotice {
            title: title.to_owned(),
            body: "It waits for you".to_owned(),
            silent,
            id: Some("one".to_owned()),
            group: "tasks".to_owned(),
        };
        let shown = |title: &str, is_silent| Shown {
            app: "Kangentic Port".to_owned(),
            title: title.to_owned(),
            body: "It waits for you".to_owned(),
            actions: vec!["default".to_owned(), "default".to_owned()],
            is_silent,
            entry: "KangenticPort".to_owned(),
        };
        let end = show_notice(notice("Click me", Some(true)), "")
            .await
            .unwrap();
        assert_eq!(end, NoticeEnd::Clicked);
        assert_eq!(told.recv().await.unwrap(), shown("Click me", true));
        let end = show_notice(notice("Put me away", None), "").await.unwrap();
        assert_eq!(end, NoticeEnd::Closed);
        assert_eq!(told.recv().await.unwrap(), shown("Put me away", false));
    }
}
