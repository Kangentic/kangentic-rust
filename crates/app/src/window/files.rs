//! Tells a page where a file is on this computer that was dropped on it: `webUtils.getPathForFile` of the original. The
//! page itself never learns it, and only the browser around it knows.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(own_browser)]
use std::sync::{MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use tokio::task::block_in_place;

use crate::window::calls::KeptClipboard;
#[cfg(own_browser)]
use crate::window::shell::Manager as _;
use crate::window::shell::{State, WebviewWindow};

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

    fn all(&self) -> Vec<PathBuf> {
        self.held().clone()
    }

    /// The page asks once for each file. So of files that are `alike` in all it knows each call gets another one.
    fn next_of(&self, alike: &[PathBuf]) -> Option<PathBuf> {
        let mut held = self.held();
        let Some(at) = held.iter().position(|path| alike.contains(path)) else {
            // Something else was dragged over the window meanwhile.
            return alike.first().cloned();
        };
        let path = held.remove(at);
        held.push(path.clone());
        Some(path)
    }
}

#[cfg(webkit)]
impl DroppedFiles {
    fn all(&self) -> Vec<PathBuf> {
        let _ = &self.0;
        crate::window::webkit::dropped_files()
    }

    fn next_of(&self, alike: &[PathBuf]) -> Option<PathBuf> {
        let _ = &self.0;
        alike.first().cloned()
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
        dropped.all()
    };
    let alike = block_in_place(|| paths_among(&given, &name, size, modified));
    let path = if is_pasted {
        alike.into_iter().next()
    } else {
        dropped.next_of(&alike)
    };
    path.map_or_else(String::new, |path| path.to_string_lossy().into_owned())
}

/// WebKit gives a folder a size of its own. Of files that are alike it is those that were `modified` then, in ms.
fn paths_among(given: &[PathBuf], name: &str, size: u64, modified: f64) -> Vec<PathBuf> {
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
    let alike: Vec<&PathBuf> = given.iter().filter(is_it).collect();
    let mut found: Vec<&PathBuf> = alike.iter().copied().filter(was_then).collect();
    if found.is_empty() {
        found = alike;
    }
    found.into_iter().cloned().collect()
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
        let found_of = |name, size, modified| paths_among(&given, name, size, modified);
        let found = |name, size| found_of(name, size, 0.0);
        let alike = ["notes.txt", "third/notes.txt"].map(place);
        assert_eq!(found("notes.txt", 4), alike);
        assert_eq!(found("notes.txt", 6), [place("other/notes.txt")]);
        assert_eq!(found("other", 0), [place("other")]);
        // Two are alike but for the time.
        let of_then = found_of("notes.txt", 4, 1_700_000_000_123.0);
        assert_eq!(of_then, [place("third/notes.txt")]);
        assert!(found("notes.txt", 5).is_empty() && found("image.png", 4).is_empty());
    }

    #[cfg(own_browser)]
    #[test]
    fn files_that_are_alike_in_all_get_a_path_each() {
        let [one, two, other] = ["one/notes.txt", "two/notes.txt", "other"].map(PathBuf::from);
        let dropped = DroppedFiles(Mutex::new(vec![one.clone(), other.clone(), two.clone()]));
        let alike = [one.clone(), two.clone()];
        let asks = || dropped.next_of(&alike).unwrap();
        assert_eq!([asks(), asks(), asks()], [one.clone(), two, one.clone()]);
        assert_eq!(dropped.next_of(&[]), None);
        *dropped.held() = vec![other];
        assert_eq!(asks(), one);
    }
}
