//! The Chromium that these tests use.
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;

use kangentic_browser_page::{Browser, ContextOptions, Launch};
use serde_json::Value;

/// The one that `BROWSER_PAGE_CHROMIUM` names, or the newest that `npx playwright install` left on this computer.
pub fn chromium() -> Option<PathBuf> {
    if let Some(program) = std::env::var_os("BROWSER_PAGE_CHROMIUM") {
        return Some(program.into());
    }
    let folder = if let Some(folder) = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH") {
        folder.into()
    } else if cfg!(windows) {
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

/// How many tests use the browser at once. Each opens up to six pages in it. With one test for each of 32 processors a page took more
/// than the five seconds it has to open.
const AT_ONCE: usize = 4;

/// The turn of a test at the browser.
struct Turn;

static FREE: Mutex<usize> = Mutex::new(AT_ONCE);
static FREED: Condvar = Condvar::new();

impl Turn {
    fn wait() -> Self {
        let free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut free = FREED
            .wait_while(free, |free| *free == 0)
            .unwrap_or_else(PoisonError::into_inner);
        *free -= 1;
        Self
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *FREE.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        FREED.notify_one();
    }
}

/// Runs a test with the browser that all tests at that moment share. The last one of them ends it. A computer without Chromium says so
/// and passes: the program of the screen tests has the same tests, and never starts without one.
pub fn with_browser(test: impl FnOnce(&Browser)) {
    static SHARED: Mutex<Weak<Browser>> = Mutex::new(Weak::new());
    let Some(program) = chromium() else {
        // `println!` and `eprintln!` of a test that passes are shown to nobody.
        std::io::stderr()
            .write_all(b"no Chromium here, so nothing was asked\n")
            .expect("a line");
        return;
    };
    let _turn = Turn::wait();
    let browser = {
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let running = shared.upgrade();
        let browser = running.unwrap_or_else(|| Arc::new(launch(program)));
        *shared = Arc::downgrade(&browser);
        browser
    };
    let browser = Borrowed(Some(browser));
    test(browser.0.as_ref().expect("the browser"));
}

/// The browser for one test. A test that fails gives it back too, else a Chromium would outlive the program and keep its output open.
struct Borrowed(Option<Arc<Browser>>);

impl Drop for Borrowed {
    fn drop(&mut self) {
        if let Some(browser) = self.0.take().and_then(Arc::into_inner) {
            let ended = browser.close();
            if !std::thread::panicking() {
                ended.expect("Chromium ends");
            }
        }
    }
}

/// A browser that has drawn its first frame. On a busy computer that takes seconds, and no test is about it.
fn launch(program: PathBuf) -> Browser {
    let how = Launch {
        program: Some(program),
        ..Launch::default()
    };
    let browser = Browser::launch(&how).expect("Chromium starts");
    let context = browser
        .new_context(ContextOptions::default())
        .expect("a context");
    let page = context.new_page().expect("a page");
    let frame = "() => new Promise((resolve) => requestAnimationFrame(() => resolve()))";
    page.evaluate(frame, &Value::Null, Duration::from_secs(60))
        .expect("the first frame");
    context.close().expect("a context that closes");
    browser
}
