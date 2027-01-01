//! The page of one of the app's own windows, for the tools for developers.
//!
//! It is no guest: no agent browses in it, no cookie jar is behind it, and it is there before this and after it. So
//! nothing here asks what it may do, and closing it only lets go of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_browser_cdp::WindowState;
use kangentic_browser_pane::{Pane, PaneClient, PaneError, Reply};
use tokio::runtime::Handle;

use super::{PageParts, PaneApp, PanePage};
use crate::pane::downloads::{DownloadDisk, DownloadWindow};
use crate::pane::guest_policy::GuestPolicy;
use crate::registry::guests::GuestKind;

/// How the window around the page stands. `None` once it is gone.
pub type OwnWindow = Box<dyn Fn() -> Option<WindowState> + Send + Sync>;

struct AroundOwnPage(OwnWindow);

impl PaneApp for AroundOwnPage {
    fn window(&self) -> Option<WindowState> {
        (self.0)()
    }

    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>> {
        None
    }
}

/// The app's own page saves nothing through here.
struct NoDisk;

impl DownloadDisk for NoDisk {
    fn downloads_folder(&self) -> Option<PathBuf> {
        None
    }

    fn exists(&self, _: &Path) -> bool {
        false
    }
}

/// Takes the page over as `take` gives it: a pane that stays when it is closed.
///
/// # Errors
/// When `take` has no page to give.
pub async fn own_page(
    take: impl FnOnce(Arc<dyn PaneClient>) -> Reply<Arc<dyn Pane>>,
    window: OwnWindow,
    runtime: Handle,
) -> Result<PanePage, PaneError> {
    let policy = GuestPolicy {
        is_permission_allowed: Box::new(|_| false),
        disk: Arc::new(NoDisk),
    };
    let app = Arc::new(AroundOwnPage(window));
    let parts = PageParts::new(GuestKind::OwnWindow, app, Arc::new(policy), runtime);
    let pane = take(parts.client()).await?;
    Ok(parts.with_pane(pane))
}
