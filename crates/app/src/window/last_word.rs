//! Lets the page send its last messages before its window goes.
//!
//! A page saves where its windows are when it hears `beforeunload`. In Electron that message is sent and answered before
//! the page ends. Here the browser is gone before the message reaches this program. So the first try to close only tells
//! the page, and the window goes when the core has read what the page then sent.
//!
//! The browser pages in the window would go with it too. They are brought to the main window first, out of sight, where
//! the core gives one to its owner's next pane or closes it (`crates/main/browser/window-panes/src/shown.rs`).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_core_link::Request;

use crate::messages::AskBuild;
use crate::window::pages::Pages;
use crate::window::shell::{Manager as _, State, WebviewWindow, WindowEvent};

/// The page hears `beforeunload` once more when the window goes, and what it sends then is lost, and the same.
/// Messages leave the page after the listeners have run, so `window_left` waits for the next turn.
const TELL_PAGE: &str = "window.dispatchEvent(new Event('beforeunload')); \
    setTimeout(() => window.__TAURI__.core.invoke('window_left'), 0);";

/// A page that hangs, or that has not loaded, does not keep its window open.
const PATIENCE: Duration = Duration::from_secs(1);

/// Nor does a browser that hangs.
const PATIENCE_WITH_PANES: Duration = Duration::from_millis(500);

pub fn wait_for_last_word(window: &WebviewWindow) {
    let closing = AtomicBool::new(false);
    let page = window.clone();
    window.on_window_event(move |event| {
        let WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        if closing.swap(true, Ordering::Relaxed) {
            api.prevent_close();
            return;
        }
        // Without a page there is nothing to wait for, and the window closes as it is.
        if page.eval(TELL_PAGE).is_ok() {
            api.prevent_close();
            let page = page.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(PATIENCE).await;
                go(&page).await;
            });
        }
    });
}

/// For a window with a browser page and none of the app, which has nothing to send.
pub fn bring_page_home_first(window: &WebviewWindow) {
    let own = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let own = own.clone();
            tauri::async_runtime::spawn(async move { go(&own).await });
        }
    });
}

/// The page has sent all it had to.
#[tauri::command]
pub fn window_left(window: WebviewWindow, pages: State<'_, Arc<Pages>>) {
    // The core reads messages in their order, so an answer to this one says that it has all from before.
    let all_read = pages.behind(window.label()).map(|behind| {
        behind
            .core
            .request(AskBuild::NAME.to_owned(), "{}".to_owned())
    });
    tauri::async_runtime::spawn(async move {
        if let Some(all_read) = all_read {
            // Without a core nobody can keep anything.
            let _ = all_read.await;
        }
        go(&window).await;
    });
}

async fn go(window: &WebviewWindow) {
    let pages = Arc::clone(&window.state::<Arc<Pages>>());
    let label = window.label().to_owned();
    // A page that answers late is followed by the end of the patience. The panes are on their way by then, and a second
    // look finds none in the window and would close it under them.
    if !leaving(&pages).insert(label.clone()) {
        return;
    }
    if let Some(panes) = pages.panes.get() {
        let bringing = panes.bring_home(&label);
        // What did not come in time goes with the window, as in the original.
        let _ = tokio::time::timeout(PATIENCE_WITH_PANES, bringing).await;
    }
    // Fails only when it is gone already.
    let _ = window.destroy();
    leaving(&pages).remove(&label);
}

fn leaving(pages: &Pages) -> MutexGuard<'_, HashSet<String>> {
    // Nothing under this lock can be left half written.
    pages.leaving.lock().unwrap_or_else(PoisonError::into_inner)
}
