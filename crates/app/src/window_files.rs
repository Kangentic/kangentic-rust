//! Tells a page where a file is on this computer that was dropped on it: `webUtils.getPathForFile` of the original. The
//! page itself never learns it, and only the browser around it knows.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(target_os = "linux")]
use std::sync::PoisonError;

#[cfg(target_os = "linux")]
use tauri::Manager as _;
#[cfg(target_os = "linux")]
use tauri::ipc::Response;
use tauri::{State, WebviewWindow};

#[cfg(target_os = "linux")]
use crate::messages::{Given, GivenFile};
use crate::window_calls::KeptClipboard;

/// The page asks with `chrome.webview.postMessageWithAdditionalObjects`, and hears the answer there too.
#[cfg(windows)]
pub fn tell_paths(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        if let Err(error) = on_windows::answer(&webview.controller()) {
            eprintln!("kangentic-app: a dropped file has no path: {error}");
        }
    })
}

/// WebKit has nothing a page could ask. So the window remembers what was dragged over it, and the page asks for one by its
/// name and size with [`file_path`].
#[cfg(target_os = "linux")]
pub fn tell_paths(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    crate::webkit::remember_drops(window, move |files| {
        let dropped = app.state::<DroppedFiles>();
        *dropped.0.lock().unwrap_or_else(PoisonError::into_inner) = files;
    })
}

/// macOS remembers the last drag by itself.
#[cfg(target_os = "macos")]
#[expect(clippy::unnecessary_wraps, reason = "it can fail on the other systems")]
pub fn tell_paths(_window: &WebviewWindow) -> tauri::Result<()> {
    Ok(())
}

/// The files that a person just dropped on the page or pasted into it. The page keeps their names, and asks for each with
/// [`given_file`].
#[cfg(target_os = "linux")]
#[tauri::command(async)]
pub fn given_files(
    is_pasted: bool,
    dropped: State<'_, DroppedFiles>,
    clipboard: State<'_, KeptClipboard>,
) -> Given {
    let mut kept = dropped.0.lock().unwrap_or_else(PoisonError::into_inner);
    if is_pasted {
        *kept = clipboard.files();
    }
    let given = kept.iter().filter_map(|path| {
        Some(GivenFile {
            name: path.file_name()?.to_string_lossy().into_owned(),
            path: path.to_string_lossy().into_owned(),
            media_type: crate::webkit::media_type(path),
            size: fs::metadata(path).ok()?.len(),
        })
    });
    Given {
        files: given.collect(),
        text: if is_pasted {
            clipboard.read_text()
        } else {
            String::new()
        },
    }
}

/// What is in one of them. The page can ask for no other file.
#[cfg(target_os = "linux")]
#[tauri::command(async)]
pub fn given_file(path: String, dropped: State<'_, DroppedFiles>) -> Result<Response, String> {
    let kept = dropped.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let given = kept.iter().find(|given| given.to_string_lossy() == path);
    let given = given.ok_or("nobody gave this file")?;
    fs::read(given)
        .map(Response::new)
        .map_err(|error| error.to_string())
}

/// The files that were last dragged over a window, or pasted. Empty but on Linux.
#[derive(Default)]
pub struct DroppedFiles(Mutex<Vec<PathBuf>>);

/// Where a file is that the page got from a drop or from the clipboard. Empty for one that is on no disk, as in the
/// original. The page learns only of files that a person gave it just now.
#[tauri::command(async)]
#[cfg_attr(windows, expect(clippy::needless_pass_by_value, reason = "Tauri gives it"))]
pub fn file_path(
    name: String,
    size: u64,
    is_pasted: bool,
    dropped: State<'_, DroppedFiles>,
    clipboard: State<'_, KeptClipboard>,
) -> String {
    #[cfg(windows)]
    let given: Vec<PathBuf> = {
        let _ = (is_pasted, &dropped.0, &clipboard);
        Vec::new()
    };
    #[cfg(not(windows))]
    let given = if is_pasted {
        clipboard.files()
    } else {
        #[cfg(target_os = "linux")]
        let given = dropped.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        #[cfg(target_os = "macos")]
        let given = {
            let _ = &dropped.0;
            crate::webkit::dropped_files()
        };
        given
    };
    path_among(&given, &name, size)
}

/// WebKit gives a folder a size of its own.
fn path_among(given: &[PathBuf], name: &str, size: u64) -> String {
    let is_it = |path: &&PathBuf| {
        path.file_name().is_some_and(|own| own.to_string_lossy() == name)
            && fs::metadata(path).is_ok_and(|about| about.is_dir() || about.len() == size)
    };
    let found = given.iter().find(is_it);
    found.map_or_else(String::new, |path| path.to_string_lossy().into_owned())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_and_its_size() {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        fs::create_dir_all(place("other")).unwrap();
        fs::write(place("notes.txt"), "four").unwrap();
        fs::write(place("other/notes.txt"), "longer").unwrap();
        let given = [place("notes.txt"), place("other/notes.txt"), place("other")];
        let found = |name, size| path_among(&given, name, size);
        assert_eq!(found("notes.txt", 4), place("notes.txt").to_string_lossy());
        assert_eq!(found("notes.txt", 6), place("other/notes.txt").to_string_lossy());
        assert_eq!(found("other", 0), place("other").to_string_lossy());
        assert_eq!(found("notes.txt", 5), "");
        assert_eq!(found("image.png", 4), "");
    }
}
