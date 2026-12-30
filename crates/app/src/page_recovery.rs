//! Loads a page again after its own code panicked. Such a page is dead: nothing in it answers any more. One that panics twice
//! within a minute stays as it is, and the person is told, so that it does not go round for ever.
//!
//! A page whose process is gone is another matter, and the core sees to that (`window_crashes.rs`).
//!
//! It is this program that does it and not the core, because a page can fail while there is no core.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kangentic_artifact_viewer::bridge::messages::own::CrashReport;
use kangentic_core_link::Request;
use kangentic_i18n::set_language;
use kangentic_run_guard::RunGuard;
use kangentic_shared_domain::i18n::read_locale_argument;
use kangentic_startup::program::renderer_gone_message;
use kangentic_startup::windows::MessageKind;

use crate::core::is_test;
use crate::pages::Pages;
use crate::shell::{Manager as _, State, WebviewWindow};
use crate::window_arguments::locale_argument;
use crate::window_calls::show_message;
use crate::window_messages::ShownMessage;

const MINUTES: i64 = 1;
const ONCE_IN: Duration = Duration::from_secs(60);
/// The core has read the page's report by then, or there is no core.
const PATIENCE: Duration = Duration::from_secs(1);

/// When the page of each window was last loaded again, by the window's label.
#[derive(Default)]
pub struct PageRecovery(Mutex<HashMap<String, Instant>>);

impl PageRecovery {
    /// A yes counts.
    fn may_load_again(&self, label: &str, now: Instant) -> bool {
        // Nothing under this lock can be left half written.
        let mut loaded = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_too_soon = loaded
            .get(label)
            .is_some_and(|last| now.duration_since(*last) < ONCE_IN);
        if !is_too_soon {
            loaded.insert(label.to_owned(), now);
        }
        !is_too_soon
    }
}

/// The page's code has panicked, and says so with its last words. `report` is a [`CrashReport`] for the core.
#[tauri::command]
pub fn page_panicked(
    report: String,
    window: WebviewWindow,
    pages: State<'_, Arc<Pages>>,
    recovery: State<'_, PageRecovery>,
) {
    let may_load = recovery.may_load_again(window.label(), Instant::now());
    let guard = pages.main.guard.clone();
    let told = pages
        .behind(window.label())
        .map(|behind| behind.core.request(CrashReport::NAME.to_owned(), report));
    tauri::async_runtime::spawn(async move {
        if let Some(told) = told {
            // A load takes the page's questions away, and this is one. Without a core nobody can keep it.
            let _ = tokio::time::timeout(PATIENCE, told).await;
        }
        let done = if may_load {
            window.reload().map_err(Into::into)
        } else if is_test() {
            Ok(())
        } else {
            say_so(window, &guard).await
        };
        if let Err(error) = done {
            eprintln!("kangentic-app: a page that failed was not loaded again: {error}");
        }
    });
}

/// The dialog for a page which crashes again and again, with the numbers of this one.
async fn say_so(
    window: WebviewWindow,
    guard: &RunGuard,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // This program has no language of its own.
    set_language(read_locale_argument(&[locale_argument(guard)]));
    let said = renderer_gone_message("crashed", 1, MINUTES, None);
    let shown = ShownMessage {
        page: None,
        is_error: said.kind == MessageKind::Error,
        title: said.title,
        message: said.message,
        detail: said.detail,
        buttons: said.buttons,
        plain_buttons: false,
        default_button: said.default_button,
        cancel_button: said.cancel_button,
    };
    let app = window.app_handle().clone();
    show_message(&app, window, shown).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_loaded_again_once_in_a_minute() {
        let (recovery, start) = (PageRecovery::default(), Instant::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        assert!(recovery.may_load_again("main", start));
        assert!(!recovery.may_load_again("main", after(59)));
        // Each window has its own count.
        assert!(recovery.may_load_again("beside-1", after(59)));
        // The one that was refused did not count.
        assert!(recovery.may_load_again("main", after(60)));
        assert!(!recovery.may_load_again("main", after(61)));
    }
}
