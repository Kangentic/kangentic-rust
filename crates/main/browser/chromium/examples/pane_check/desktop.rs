//! What the checks read from the system itself.

#[cfg(windows)]
#[path = "../../../pane/examples/pane_check/desktop.rs"]
mod windows_desktop;
/// The same as for the other engine, because the app's own window is the same.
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

/// Run a script in the app's own page.
#[cfg(not(windows))]
pub fn app_eval(
    window: &tauri::WebviewWindow,
    code: &str,
) -> crate::rig::Outcome<serde_json::Value> {
    let (sender, receiver) = std::sync::mpsc::channel();
    window.eval_with_callback(code, move |answer| drop(sender.send(answer)))?;
    let answer = receiver.recv_timeout(crate::rig::LIMIT)?;
    // WebKit writes nothing for `undefined`.
    if answer.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    Ok(serde_json::from_str(&answer)?)
}

/// Point the app's keys at its own page.
#[cfg(target_os = "macos")]
pub fn focus_app(window: &tauri::WebviewWindow) -> crate::rig::Outcome {
    Ok(AsRef::<tauri::Webview>::as_ref(window).set_focus()?)
}
