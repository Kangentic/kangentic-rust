//! Tells a page where a file is on this computer that was dropped on it: `webUtils.getPathForFile` of the original. The
//! page itself never learns it, and only the browser around it knows.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(own_browser)]
use std::sync::{MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use tokio::task::block_in_place;

#[cfg(own_browser)]
use crate::shell::Manager as _;
use crate::shell::{State, WebviewWindow};
use crate::window_calls::KeptClipboard;

/// Chromium tells a page only the names. So the window remembers what was dragged over it, and the page asks for
/// one by its name and size with [`file_path`].
#[cfg(own_browser)]
pub fn tell_paths(window: &WebviewWindow) -> tauri::Result<()> {
    if let Some(page) = kangentic_app_window::page(window.label()) {
        let app = window.app_handle().clone();
        page.on_dragged(move |files| *app.state::<DroppedFiles>().held() = files);
    }
    Ok(())
}

/// WebKit needs no help: macOS remembers the last drag by itself.
#[cfg(webkit)]
#[expect(clippy::unnecessary_wraps, reason = "it can fail on the other systems")]
pub fn tell_paths(_window: &WebviewWindow) -> tauri::Result<()> {
    Ok(())
}

/// The files that were last dragged over a window. Empty where another browser draws the app.
#[derive(Default)]
pub struct DroppedFiles(Mutex<Vec<PathBuf>>);

#[cfg(own_browser)]
impl DroppedFiles {
    /// Only for a moment: the main thread waits for it.
    fn held(&self) -> MutexGuard<'_, Vec<PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where a file is that the page got from a drop or from the clipboard. Empty for one that is on no disk, as in the
/// original. The page learns only of files that a person gave it just now.
#[tauri::command(async)]
pub fn file_path(
    name: String,
    size: u64,
    modified: f64,
    is_pasted: bool,
    dropped: State<'_, DroppedFiles>,
    clipboard: State<'_, KeptClipboard>,
) -> String {
    let given = if is_pasted {
        block_in_place(|| clipboard.files())
    } else {
        #[cfg(own_browser)]
        let given = dropped.held().clone();
        #[cfg(webkit)]
        let given = {
            let _ = &dropped.0;
            crate::webkit::dropped_files()
        };
        given
    };
    block_in_place(|| path_among(&given, &name, size, modified))
}

/// WebKit gives a folder a size of its own. Of two files that are alike it is the one that was `modified` then, in ms.
fn path_among(given: &[PathBuf], name: &str, size: u64, modified: f64) -> String {
    let is_it = |path: &&PathBuf| {
        path.file_name()
            .is_some_and(|own| own.to_string_lossy() == name)
            && fs::metadata(path).is_ok_and(|about| about.is_dir() || about.len() == size)
    };
    let was_then = |path: &&PathBuf| {
        let at = fs::metadata(path).and_then(|about| about.modified()).ok();
        let since = at.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        since.is_some_and(|since| (since.as_secs_f64() * 1000.0 - modified).abs() < 2.0)
    };
    let mut alike = given.iter().filter(is_it);
    let first = alike.clone().next();
    let found = alike.find(was_then).or(first);
    found.map_or_else(String::new, |path| path.to_string_lossy().into_owned())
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
        fs::create_dir_all(place("third")).unwrap();
        fs::write(place("third/notes.txt"), "five").unwrap();
        let then = UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_123);
        let third = fs::File::options()
            .write(true)
            .open(place("third/notes.txt"));
        third.unwrap().set_modified(then).unwrap();
        let given = ["notes.txt", "other/notes.txt", "other", "third/notes.txt"].map(place);
        let found_of = |name, size, modified| path_among(&given, name, size, modified);
        let found = |name, size| found_of(name, size, 0.0);
        assert_eq!(found("notes.txt", 4), place("notes.txt").to_string_lossy());
        assert_eq!(
            found("notes.txt", 6),
            place("other/notes.txt").to_string_lossy()
        );
        assert_eq!(found("other", 0), place("other").to_string_lossy());
        // Two are alike but for the time.
        let of_then = found_of("notes.txt", 4, 1_700_000_000_123.0);
        assert_eq!(of_then, place("third/notes.txt").to_string_lossy());
        assert_eq!(found("notes.txt", 5), "");
        assert_eq!(found("image.png", 4), "");
    }
}
