//! Says that a download in a Browser pane is over. The file goes to the Downloads folder without a word, and an
//! agent can have started it.

use kangentic_artifact_viewer::bridge::messages::browser::OnDownloadDone;
use kangentic_artifact_viewer::bridge::messages::shell::ShowItemInFolder;
use kangentic_i18n::t;
use kangentic_shared_types::{BrowserDownloadDone, BrowserDownloadDoneState};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores::toasts::{Callback, NewToast};
use kangentic_ui_stores_board::window::ToastVariant;

use crate::app::WindowsApp;

/// A click on the toast of a finished one shows the file in its folder.
pub fn show_download_toast(app: &WindowsApp, download: BrowserDownloadDone) {
    let BrowserDownloadDone {
        file_name,
        file_path,
        state,
    } = download;
    if state != BrowserDownloadDoneState::Completed {
        let title = t!("Download didn't finish");
        app.host
            .add_toast(NewToast::timed(ToastVariant::Warning, title, file_name));
        return;
    }
    let opener = app.clone();
    let open = move || {
        drop(opener.ask(ShowItemInFolder {
            full_path: file_path.clone(),
        }));
    };
    app.host.add_toast(NewToast {
        on_open: Some(Callback::new(open)),
        ..NewToast::timed(ToastVariant::Success, t!("Downloaded"), file_name)
    });
}

pub fn use_browser_download_toast(app: &WindowsApp) {
    let app = app.clone();
    use_effect_with((), move |()| {
        let shows = app.clone();
        Some(app.hear(move |done: OnDownloadDone| show_download_toast(&shows, done.download)))
    });
}
