//! What the checks read from the system itself.

#[cfg(windows)]
#[path = "desktop_windows.rs"]
mod windows_desktop;
#[cfg(windows)]
pub use windows_desktop::*;

#[cfg(target_os = "linux")]
#[path = "desktop_x11.rs"]
mod x11_desktop;
#[cfg(target_os = "linux")]
pub use x11_desktop::*;

#[cfg(target_os = "macos")]
#[path = "desktop_mac.rs"]
mod mac_desktop;
#[cfg(target_os = "macos")]
pub use mac_desktop::*;

use crate::app_window::WebviewWindow;
use crate::rig::{LIMIT, Outcome};

/// Run a script in the app's own page.
#[cfg(not(target_os = "macos"))]
pub fn app_eval(window: &WebviewWindow, code: &str) -> Outcome<serde_json::Value> {
    let page = kangentic_app_window::page(window.label()).ok_or("the window has no page")?;
    let asked = serde_json::json!({ "expression": code, "returnByValue": true });
    let (sender, receiver) = std::sync::mpsc::channel();
    page.with(move |pane| drop(sender.send(pane.send(None, "Runtime.evaluate", asked))));
    let answer = receiver.recv_timeout(LIMIT)?;
    // This thread has a runtime of its own, which can wait for nothing more meanwhile.
    let waits = std::thread::spawn(move || -> Outcome<serde_json::Value> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        let mut answer =
            runtime.block_on(async { tokio::time::timeout(LIMIT, answer).await })??;
        Ok(answer["result"]["value"].take())
    });
    waits.join().map_err(|_| "the script was not asked")?
}

/// Run a script in the app's own page.
#[cfg(target_os = "macos")]
pub fn app_eval(window: &WebviewWindow, code: &str) -> Outcome<serde_json::Value> {
    let (sender, receiver) = std::sync::mpsc::channel();
    window.eval_with_callback(code, move |answer| drop(sender.send(answer)))?;
    let answer = receiver.recv_timeout(LIMIT)?;
    // WebKit writes nothing for `undefined`.
    if answer.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    Ok(serde_json::from_str(&answer)?)
}

/// Point the app's keys at its own page. This does not bring the app to the front.
#[cfg(not(target_os = "linux"))]
pub fn focus_app(window: &WebviewWindow) -> Outcome {
    Ok(AsRef::<tauri::Webview<crate::app_window::Wry>>::as_ref(window).set_focus()?)
}
