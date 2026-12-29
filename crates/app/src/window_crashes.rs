//! Tells the core when a process of the browser is gone. In Electron they are `render-process-gone` and
//! `child-process-gone`. The words for the reason are Chromium's, which the crash files and the notice have.

use std::sync::Arc;
#[cfg(windows)]
use std::time::Duration;

use tauri::WebviewWindow;

use crate::pages::Pages;
use crate::window_messages::{BrowserProcess, ProcessGone};

/// How long a window that shows nothing any more waits for the core.
#[cfg(windows)]
const CORE_HEARS: Duration = Duration::from_secs(2);

/// The page of this window, and the graphics process that all of them share, which only the main window tells of.
#[cfg(windows)]
pub fn watch(window: &WebviewWindow, page: Option<u32>, pages: &Arc<Pages>) -> tauri::Result<()> {
    use tauri::Manager as _;

    let (pages, app) = (Arc::clone(pages), window.app_handle().clone());
    window.with_webview(move |webview| {
        let hear = move |failed: on_windows::Failed| {
            let what = match failed.process {
                on_windows::Process::Page => BrowserProcess::Page,
                on_windows::Process::Graphics if page.is_none() => BrowserProcess::Graphics,
                on_windows::Process::Browser if page.is_none() => BrowserProcess::Browser,
                on_windows::Process::Graphics | on_windows::Process::Browser => return,
            };
            let gone = ProcessGone {
                page,
                what,
                reason: failed.reason.to_owned(),
                exit_code: Some(failed.exit_code),
                url: failed.url,
            };
            if what != BrowserProcess::Browser {
                return pages.say(&gone);
            }
            // Without it no window shows anything any more. In Electron it is the app itself that ends then, and here the core
            // and the agents go on. The core decides whether the next window draws without the graphics card, so it hears first.
            eprintln!(
                "kangentic-app: the browser of the window has ended: {}",
                gone.reason
            );
            crate::failures::browser_ended(failed.exit_code);
            let app = app.clone();
            pages.say_and_then(&gone, CORE_HEARS, move || app.exit(1));
        };
        if let Err(error) = on_windows::hear_failures(&webview.controller(), hear) {
            eprintln!("kangentic-app: nobody hears when the page crashes: {error}");
        }
    })
}

/// Ends the program with its page, for as long as the window waits. Nobody sees it then, and the next start opens another.
#[cfg(windows)]
pub fn end_with_the_page(
    window: &WebviewWindow,
    is_open: tokio::sync::watch::Receiver<bool>,
) -> tauri::Result<()> {
    window.with_webview(move |webview| {
        let hear = move |failed: on_windows::Failed| {
            if !*is_open.borrow() && matches!(failed.process, on_windows::Process::Page) {
                std::process::exit(1);
            }
        };
        if let Err(error) = on_windows::hear_failures(&webview.controller(), hear) {
            eprintln!("kangentic-app: nobody hears when the page crashes: {error}");
        }
    })
}

/// WebKit tells of a page alone, and has no graphics process of its own there.
#[cfg(target_os = "linux")]
pub fn watch(window: &WebviewWindow, page: Option<u32>, pages: &Arc<Pages>) -> tauri::Result<()> {
    use webkit2gtk::{WebProcessTerminationReason, WebViewExt as _};

    let pages = Arc::clone(pages);
    window.with_webview(move |webview| {
        webview
            .inner()
            .connect_web_process_terminated(move |view, reason| {
                let reason = match reason {
                    WebProcessTerminationReason::Crashed => "crashed",
                    WebProcessTerminationReason::ExceededMemoryLimit => "oom",
                    _ => "killed",
                };
                let url = view.uri().map(String::from).unwrap_or_default();
                pages.say(&ProcessGone {
                    page,
                    what: BrowserProcess::Page,
                    reason: reason.to_owned(),
                    exit_code: None,
                    url,
                });
            });
    })
}

/// `on_web_content_process_terminate` of the whole app tells it there.
#[cfg(target_os = "macos")]
pub fn watch(
    _window: &WebviewWindow,
    _page: Option<u32>,
    _pages: &Arc<Pages>,
) -> tauri::Result<()> {
    Ok(())
}

/// macOS says that the page's process is gone, and never why.
#[cfg(target_os = "macos")]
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

#[cfg(windows)]
mod on_windows {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{ProcessFailedEventHandler, take_pwstr};
    use windows::core::{Interface as _, PWSTR, Result};

    pub enum Process {
        Page,
        Graphics,
        Browser,
    }

    pub struct Failed {
        pub process: Process,
        pub reason: &'static str,
        pub exit_code: i32,
        /// What the page showed.
        pub url: String,
    }

    /// Call it on the thread of the web view. `hear` runs there too.
    pub fn hear_failures(
        controller: &ICoreWebView2Controller,
        hear: impl Fn(Failed) + 'static,
    ) -> Result<()> {
        let failed = ProcessFailedEventHandler::create(Box::new(move |view, failed| {
            if let Some(failed) = failed
                && let Some(failed) = read(view.as_ref(), &failed)?
            {
                hear(failed);
            }
            Ok(())
        }));
        // SAFETY: this is the web view's thread, and WebView2 keeps its own reference to the handler.
        unsafe {
            controller
                .CoreWebView2()?
                .add_ProcessFailed(&failed, &mut 0)
        }
    }

    /// None for a process that no window needs, and for a page that only does not answer.
    fn read(
        view: Option<&ICoreWebView2>,
        failed: &ICoreWebView2ProcessFailedEventArgs,
    ) -> Result<Option<Failed>> {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
        let mut exit_code = 0;
        let mut url = PWSTR::null();
        // SAFETY: the arguments and the view are alive until this returns, and every out argument is a local.
        unsafe {
            failed.ProcessFailedKind(&mut kind)?;
            let details = failed.cast::<ICoreWebView2ProcessFailedEventArgs2>()?;
            details.Reason(&mut reason)?;
            details.ExitCode(&mut exit_code)?;
            if let Some(view) = view {
                // It fails once the browser is gone, and then nobody knows the address.
                let _ = view.Source(&mut url);
            }
        }
        let process = match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => Process::Page,
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => Process::Graphics,
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => Process::Browser,
            _ => return Ok(None),
        };
        Ok(Some(Failed {
            process,
            reason: word(reason),
            exit_code,
            url: take_pwstr(url),
        }))
    }

    fn word(reason: COREWEBVIEW2_PROCESS_FAILED_REASON) -> &'static str {
        match reason {
            COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => "crashed",
            COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => "oom",
            COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => "killed",
            COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => "launch-failed",
            _ => "abnormal-exit",
        }
    }
}
