//! Tells a page where a file is on this computer that was dropped on it: `webUtils.getPathForFile` of the original. The
//! page itself never learns it, and only the browser around it knows.

use tauri::WebviewWindow;

/// The page asks with `chrome.webview.postMessageWithAdditionalObjects`, and hears the answer there too.
#[cfg(windows)]
pub fn tell_paths(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        if let Err(error) = on_windows::answer(&webview.controller()) {
            eprintln!("kangentic-app: a dropped file has no path: {error}");
        }
    })
}

/// WebKit has nothing a page could ask, so there a dropped file has no path yet.
#[cfg(not(windows))]
#[expect(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
pub fn tell_paths(_window: &WebviewWindow) -> tauri::Result<()> {
    Ok(())
}

#[cfg(windows)]
mod on_windows {
    use serde::Deserialize;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{WebMessageReceivedEventHandler, take_pwstr};
    use windows::core::{HSTRING, Interface as _, PWSTR, Result};

    /// An object, because Tauri takes each text for a message of its own.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Asked {
        paths_for: u32,
    }

    /// Call it on the thread of the web view.
    pub fn answer(controller: &ICoreWebView2Controller) -> Result<()> {
        let asked = WebMessageReceivedEventHandler::create(Box::new(|view, message| {
            if let (Some(view), Some(message)) = (view, message)
                && let Some(answer) = paths(&message)?
            {
                // SAFETY: the view is alive, and it copies the text before this returns.
                unsafe { view.PostWebMessageAsJson(&HSTRING::from(answer))? };
            }
            Ok(())
        }));
        // SAFETY: this is the web view's thread, and WebView2 keeps its own reference to the handler.
        unsafe { controller.CoreWebView2()?.add_WebMessageReceived(&asked, &mut 0) }
    }

    /// None for a message that asks for no path.
    fn paths(message: &ICoreWebView2WebMessageReceivedEventArgs) -> Result<Option<String>> {
        let mut text = PWSTR::null();
        // SAFETY: the message is alive until its handler returns, and the out argument is a local.
        unsafe { message.WebMessageAsJson(&mut text)? };
        let Ok(asked) = serde_json::from_str::<Asked>(&take_pwstr(text)) else {
            return Ok(None);
        };
        let message = message.cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?;
        let mut count = 0;
        let mut paths = Vec::new();
        // SAFETY: as above. The list belongs to the message, and each file in it is counted by its own reference.
        unsafe {
            let files = message.AdditionalObjects()?;
            files.Count(&mut count)?;
            for index in 0..count {
                let file = files
                    .GetValueAtIndex(index)
                    .and_then(|file| file.cast::<ICoreWebView2File>());
                let mut path = PWSTR::null();
                // A file the page made itself is on no disk, and its path is empty in the original.
                let read = file.and_then(|file| file.Path(&mut path));
                paths.push(read.map(|()| take_pwstr(path)).unwrap_or_default());
            }
        }
        Ok(Some(
            serde_json::json!({ "pathsFor": asked.paths_for, "paths": paths }).to_string(),
        ))
    }
}
