//! The browser of a checkout on Windows, which draws the app and its Browser panes. `scripts/port-chromium.mjs ready` builds
//! it, lays it beside Chromium's files in the port's folder for tools, and names that folder in a file beside the app.
//!
//! For a checkout on Linux somebody builds it by hand once, and on macOS `WebKit` draws the app of a checkout.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use super::plain;
use crate::shipped::{BROWSER_COMMAND, BROWSER_POINTER, CHROMIUM_STARTED, folder_in_pointer};
use crate::tooling::preview::named_in;

/// Where Cargo lists what the browser is made from, beside the app.
const LIST: &str = "kangentic_chromium_pane.d";
/// Says which Chromium it is.
const VERSION: [&str; 5] = ["crates", "main", "browser", "chromium", "chromium.json"];

/// The code of the browser beside `app`. Nothing where this checkout has built none.
pub fn code(app: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    named_in(&app.with_file_name(LIST))
}

/// All that it was made from.
pub fn sources(checkout: &Path, app: &Path) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = code(app).collect();
    if !sources.is_empty() {
        sources.push(checkout.join(VERSION.iter().collect::<PathBuf>()));
    }
    sources
}

/// Whether the app at `app` finds a browser. It says nothing of its age.
pub fn is_there(app: &Path) -> bool {
    // The program, because a folder that was only half taken away has none.
    let starter = format!("{CHROMIUM_STARTED}.exe");
    !cfg!(windows) || folder_named_beside(app).is_some_and(|folder| folder.join(starter).is_file())
}

fn folder_named_beside(app: &Path) -> Option<PathBuf> {
    folder_in_pointer(app.parent()?)
}

/// Builds the browser of `app`, when there is none or something was saved since. One that another checkout has built is
/// built here too, because nothing says what that one is made from.
pub fn build(checkout: &Path, app: &Path) -> Option<Command> {
    let is_due = cfg!(windows) && !(is_there(app) && is_newest(checkout, app));
    is_due.then(|| build_now(checkout))
}

/// Builds it, whether it is there or not.
pub fn build_now(checkout: &Path) -> Command {
    let mut build = plain(Path::new("node"), checkout);
    build
        .args(BROWSER_COMMAND.split(' ').skip(1))
        .stdin(Stdio::null());
    build
}

fn is_newest(checkout: &Path, app: &Path) -> bool {
    let saved = |file: &Path| -> Option<SystemTime> { file.metadata().ok()?.modified().ok() };
    // The script writes it each time that it has built the browser, with the time at which the build began.
    let Some(built) = saved(&app.with_file_name(BROWSER_POINTER)) else {
        return false;
    };
    let sources = sources(checkout, app);
    let is_older = |source: &PathBuf| saved(source).is_some_and(|saved| saved <= built);
    !sources.is_empty() && sources.iter().all(is_older)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_browser_is_the_newest_until_one_of_its_sources_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let checkout = folder.path();
        let version = checkout.join(VERSION.iter().collect::<PathBuf>());
        fs::create_dir_all(version.parent().unwrap()).unwrap();
        fs::write(&version, "{}").unwrap();
        let app = checkout.join("app");
        assert!(!is_newest(checkout, &app), "there is none");
        let pointer = app.with_file_name(BROWSER_POINTER);
        fs::write(&pointer, "").unwrap();
        assert!(!is_newest(checkout, &app), "another checkout has built it");

        let source = checkout.join("one.rs");
        fs::write(&source, "").unwrap();
        // As Cargo writes it, with a backslash before a space.
        let named = |file: &Path| file.display().to_string().replace(' ', "\\ ");
        let list = format!("{}: {}\n", named(&app), named(&source));
        fs::write(app.with_file_name(LIST), list).unwrap();
        assert_eq!(sources(checkout, &app).len(), 2);
        let saved = |file: &Path, seconds: u64| {
            let file = fs::File::options().write(true).open(file).unwrap();
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds);
            file.set_modified(at).unwrap();
        };
        saved(&source, 1);
        saved(&version, 1);
        saved(&pointer, 2);
        assert!(is_newest(checkout, &app));
        for file in [&source, &version] {
            saved(file, 3);
            assert!(!is_newest(checkout, &app));
            saved(file, 1);
        }
    }

    #[test]
    fn a_browser_whose_folder_was_swept_is_not_there() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("app");
        assert_eq!(folder_named_beside(&app), None);
        let browser = folder.path().join("browser");
        fs::write(
            app.with_file_name(BROWSER_POINTER),
            browser.to_str().unwrap(),
        )
        .unwrap();
        assert_eq!(folder_named_beside(&app).as_deref(), Some(&*browser));
        assert_eq!(is_there(&app), !cfg!(windows));
        fs::create_dir(&browser).unwrap();
        assert_eq!(is_there(&app), !cfg!(windows), "half of it is left");
        fs::write(browser.join("kangentic_chromium_pane.exe"), "").unwrap();
        assert!(is_there(&app));
    }

    // runs-here: it only reads the words of the command, and starts nothing.
    #[test]
    fn it_is_built_by_the_script_of_the_checkout() {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/port-chromium.mjs");
        assert!(script.is_file());
        let build = build_now(Path::new("."));
        let words: Vec<_> = build.get_args().collect();
        assert_eq!(words, ["scripts/port-chromium.mjs", "ready"]);
        let folder = tempfile::tempdir().unwrap();
        let due = super::build(folder.path(), &folder.path().join("app"));
        assert_eq!(due.is_some(), cfg!(windows));
    }
}
