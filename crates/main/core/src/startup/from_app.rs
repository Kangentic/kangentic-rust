//! What only the program of the app knows. It hands this in as it starts the core.

use std::sync::OnceLock;

use kangentic_run_guard::RunGuard;

/// Asks a preview, by the file through which its app wants a restart, why its page is not the one of the last save yet.
pub type AsksThePreview = fn(Option<&str>) -> Box<dyn Fn() -> Option<String> + Send + Sync>;

pub type BrowserArguments = fn(&RunGuard) -> String;

#[derive(Debug, Clone, Copy, Default)]
pub struct FromApp {
    /// The number of the page inside the program, which ties it to its file with names. A report of the page has it.
    pub page_number: Option<&'static str>,
    /// In a build with the tools for developers.
    pub page_behind: Option<AsksThePreview>,
    /// What the browser of a window would be started with now. Only Windows keeps one that waits.
    pub browser_arguments: Option<BrowserArguments>,
}

static HANDED_IN: OnceLock<FromApp> = OnceLock::new();

/// Once in a program, before its core starts.
pub fn hand_in(from_app: FromApp) {
    // A second one would be the same.
    let _ = HANDED_IN.set(from_app);
}

/// Nothing is known in a test of the core, which no app has started.
pub fn from_app() -> FromApp {
    HANDED_IN.get().copied().unwrap_or_default()
}
