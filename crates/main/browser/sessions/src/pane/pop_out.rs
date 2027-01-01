//! Browser panes in a window of their own, and a link the user clicked that goes to one.

use std::sync::Arc;

use kangentic_browser_cdp::{CommandError, Subscription};
use kangentic_shared_domain::browser::{EMBEDDED_BROWSER_SCHEMES, is_allowed_external_url};

use crate::host::app_windows::AppWindow;

/// Whose window: a project, and the owner of the pane in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PopOutOwner {
    pub project_id: String,
    pub owner_key: String,
}

pub trait PopOutWindow: AppWindow {
    fn maximize(&self);
    fn is_loading(&self) -> bool;
    /// Calls `listener` once, when the window's own page has loaded.
    fn when_loaded(&self, listener: Box<dyn FnOnce() + Send>);
    /// Asks the pane in it to open `url` (`BROWSER_NAVIGATE_REQUEST`).
    fn request_navigate(&self, owner_key: &str, url: &str);
}

/// The app's Browser pop-out windows.
pub trait PopOutWindows: Send + Sync {
    /// A window that is still there.
    fn window_for(&self, owner: &PopOutOwner) -> Option<Arc<dyn PopOutWindow>>;
    /// Raises it, from the taskbar too.
    fn focus(&self, owner: &PopOutOwner);
    /// Opens it for an agent: it takes no focus. `None` when no more may be open.
    ///
    /// # Errors
    /// When the window cannot be made.
    fn open(&self, owner: &PopOutOwner) -> Result<Option<Arc<dyn PopOutWindow>>, CommandError>;
    fn close(&self, owner: &PopOutOwner);
    /// Until it is dropped, and a moment longer, a new size of the window is not saved as the user's.
    fn suppress_bounds_save(&self, owner: &PopOutOwner) -> Subscription;
    /// Whether the project's Command Terminal panel is in a window of its own.
    fn has_command_terminal(&self, project_id: &str) -> bool;
}

/// Sends a link the user clicked to its owner's pop-out window, and raises that window. False when there is no
/// such window, or the link is not a web page: the caller then opens the user's own browser.
pub fn relay_link_to_pop_out(
    windows: &dyn PopOutWindows,
    project_id: &str,
    owner_key: &str,
    url: &str,
) -> bool {
    if project_id.is_empty()
        || owner_key.is_empty()
        || !is_allowed_external_url(url, &EMBEDDED_BROWSER_SCHEMES)
    {
        return false;
    }
    let owner = PopOutOwner {
        project_id: project_id.to_owned(),
        owner_key: owner_key.to_owned(),
    };
    let Some(window) = windows
        .window_for(&owner)
        .filter(|window| !window.is_destroyed())
    else {
        return false;
    };
    if window.is_loading() {
        // Nothing listens in it yet.
        let (later, owner_key, url) = (Arc::clone(&window), owner_key.to_owned(), url.to_owned());
        window.when_loaded(Box::new(move || {
            if !later.is_destroyed() {
                later.request_navigate(&owner_key, &url);
            }
        }));
    } else {
        window.request_navigate(owner_key, url);
    }
    windows.focus(&owner);
    true
}
