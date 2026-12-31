//! Tells the core when a process of the browser is gone. In Electron they are `render-process-gone` and
//! `child-process-gone`. The words for the reason are Chromium's, which the crash files and the notice have.

use std::sync::Arc;
#[cfg(not(webkit))]
use std::time::Duration;

use crate::window::pages::Pages;
use crate::window::shell::WebviewWindow;
use crate::window_messages::{BrowserProcess, ProcessGone};

/// How long a window that shows nothing any more waits for the core.
#[cfg(not(webkit))]
const CORE_HEARS: Duration = Duration::from_secs(2);

/// The page of this window, and the browser that all of them share, which only the main window tells of. Chromium starts its
/// process for the graphics again by itself, and only on Windows does anybody hear that one ended.
#[cfg(own_browser)]
pub fn watch(window: &WebviewWindow, page: Option<u32>, pages: &Arc<Pages>) -> tauri::Result<()> {
    use crate::window::shell::Manager as _;

    let Some(own) = kangentic_app_window::page(window.label()) else {
        return Ok(());
    };
    let (pages, window) = (Arc::clone(pages), window.clone());
    own.on_failure(move |failure| {
        let Some((process, reason)) = in_chromium::read(&failure) else {
            return;
        };
        let what = match process {
            in_chromium::Process::Page => BrowserProcess::Page,
            in_chromium::Process::Browser if page.is_none() => BrowserProcess::Browser,
            in_chromium::Process::Graphics if page.is_none() => BrowserProcess::Graphics,
            in_chromium::Process::Browser | in_chromium::Process::Graphics => return,
        };
        let gone = ProcessGone {
            page,
            what,
            reason: reason.to_owned(),
            exit_code: failure.exit_code,
            url: window.url().map(String::from).unwrap_or_default(),
        };
        if what != BrowserProcess::Browser {
            return pages.say(&gone);
        }
        // Without it no window shows anything any more. The core and the agents go on, and it hears first.
        eprintln!("kangentic-app: the browser of the window has ended: {reason}");
        // One that could not even start has none.
        crate::failures::browser_ended(failure.exit_code.unwrap_or(-1));
        let app = window.app_handle().clone();
        pages.say_and_then(&gone, CORE_HEARS, move || app.exit(1));
    });
    Ok(())
}

/// Ends the program with its page or its browser, for as long as the window waits. Nobody sees it then, and the next start
/// opens another.
#[cfg(windows)]
pub fn end_with_the_page(window: &WebviewWindow, is_open: tokio::sync::watch::Receiver<bool>) {
    if let Some(own) = kangentic_app_window::page(window.label()) {
        own.on_failure(move |failure| {
            if !*is_open.borrow() && in_chromium::ends_the_page(&failure) {
                std::process::exit(1);
            }
        });
    }
}

#[cfg(any(own_browser, test))]
#[cfg_attr(not(own_browser), allow(dead_code, reason = "only tested there"))]
mod in_chromium {
    use kangentic_browser_pane::{ProcessFailure, ProcessFailureReason, ProcessKind};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Process {
        Page,
        Browser,
        Graphics,
    }

    /// Whether a window shows nothing after it.
    #[cfg(any(windows, test))]
    pub fn ends_the_page(failure: &ProcessFailure) -> bool {
        read(failure).is_some_and(|(process, _)| process != Process::Graphics)
    }

    /// What ended, and Chromium's word for the reason. None for a process that no window needs, and for a page that only does
    /// not answer.
    pub fn read(failure: &ProcessFailure) -> Option<(Process, &'static str)> {
        let process = match failure.kind {
            ProcessKind::Page => Process::Page,
            ProcessKind::Browser => Process::Browser,
            ProcessKind::Gpu => Process::Graphics,
            _ => return None,
        };
        let reason = match failure.reason {
            ProcessFailureReason::Unresponsive => return None,
            ProcessFailureReason::Crashed => "crashed",
            ProcessFailureReason::OutOfMemory => "oom",
            ProcessFailureReason::Terminated => "killed",
            ProcessFailureReason::LaunchFailed => "launch-failed",
            _ => "abnormal-exit",
        };
        Some((process, reason))
    }
}

/// `on_web_content_process_terminate` of the whole app tells it there.
#[cfg(webkit)]
pub fn watch(
    _window: &WebviewWindow,
    _page: Option<u32>,
    _pages: &Arc<Pages>,
) -> tauri::Result<()> {
    Ok(())
}

/// macOS says that the page's process is gone, and never why.
#[cfg(webkit)]
pub fn page_ended(webview: &tauri::Webview, pages: &Pages) {
    let Some(page) = Pages::page_of_label(webview.label()) else {
        return;
    };
    pages.say(&ProcessGone {
        page,
        what: BrowserProcess::Page,
        reason: "crashed".to_owned(),
        exit_code: None,
        url: webview.url().map(String::from).unwrap_or_default(),
    });
}

#[cfg(test)]
mod tests {
    use kangentic_browser_pane::{ProcessFailure, ProcessFailureReason, ProcessKind};

    use super::in_chromium::{Process, ends_the_page, read};

    #[test]
    fn a_page_that_ended_is_told_with_the_word_of_chromium() {
        let failure = |kind, reason| ProcessFailure {
            kind,
            reason,
            exit_code: None,
        };
        let read = |kind, reason| read(&failure(kind, reason));
        use ProcessFailureReason::{Crashed, LaunchFailed, OutOfMemory, Terminated, Unresponsive};
        assert_eq!(
            read(ProcessKind::Page, Crashed),
            Some((Process::Page, "crashed"))
        );
        assert_eq!(
            read(ProcessKind::Page, OutOfMemory),
            Some((Process::Page, "oom"))
        );
        assert_eq!(
            read(ProcessKind::Page, Terminated),
            Some((Process::Page, "killed"))
        );
        assert_eq!(
            read(ProcessKind::Browser, LaunchFailed),
            Some((Process::Browser, "launch-failed"))
        );
        assert_eq!(
            read(ProcessKind::Browser, ProcessFailureReason::Unexpected),
            Some((Process::Browser, "abnormal-exit"))
        );
        assert_eq!(read(ProcessKind::Page, Unresponsive), None);
        assert_eq!(
            read(ProcessKind::Gpu, Crashed),
            Some((Process::Graphics, "crashed"))
        );
        assert_eq!(read(ProcessKind::Utility, Crashed), None);
    }

    #[test]
    fn a_window_that_waits_outlives_the_process_for_the_graphics() {
        let ends = [
            ProcessKind::Page,
            ProcessKind::Browser,
            ProcessKind::Gpu,
            ProcessKind::Utility,
        ]
        .map(|kind| {
            ends_the_page(&ProcessFailure {
                kind,
                reason: ProcessFailureReason::Crashed,
                exit_code: Some(1),
            })
        });
        assert_eq!(ends, [true, true, false, false]);
    }
}
