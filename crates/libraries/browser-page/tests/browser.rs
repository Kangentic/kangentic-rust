//! The Chromium that these tests use.
use std::path::PathBuf;

use kangentic_browser_page::{Browser, Launch};

/// The one that `BROWSER_PAGE_CHROMIUM` names, or the newest that `npx playwright install` left on this computer.
fn chromium() -> Option<PathBuf> {
    if let Some(program) = std::env::var_os("BROWSER_PAGE_CHROMIUM") {
        return Some(program.into());
    }
    let folder = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("ms-playwright")
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches/ms-playwright")
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".cache/ms-playwright")
    };
    let mut kept: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.starts_with("chromium_headless_shell-"))
        })
        .collect();
    kept.sort();
    let inside = std::fs::read_dir(kept.pop()?).ok()?;
    inside
        .filter_map(|entry| Some(entry.ok()?.path()))
        .map(|folder| {
            folder.join(format!(
                "chrome-headless-shell{}",
                std::env::consts::EXE_SUFFIX
            ))
        })
        .find(|program| program.is_file())
}

/// Runs a test with a browser of its own. A computer without Chromium says so and passes: the program of the screen tests asks
/// the same questions, and never starts without one.
pub fn with_browser(test: impl FnOnce(&Browser)) {
    let Some(program) = chromium() else {
        println!("no Chromium here, so nothing was asked");
        return;
    };
    let how = Launch {
        program: Some(program),
        ..Launch::default()
    };
    let browser = Browser::launch(&how).expect("Chromium starts");
    test(&browser);
    browser.close().expect("Chromium ends");
}
