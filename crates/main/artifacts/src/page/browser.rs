//! The app's real browser behind the traits of [`crate::page::live_page`] and [`crate::originals::pane`]. Nothing here
//! decides anything about an artifact.

use std::sync::Arc;

use crate::pictures::picture::RgbaPicture;
use async_trait::async_trait;
use kangentic_browser_cdp::NO_NETWORK_CONDITIONS;
use kangentic_browser_sessions::lanes::{self, ArtifactStill, LaneManager, OneShotError};
use kangentic_browser_sessions::registry::guest_stores::ViewportSize;
use kangentic_browser_sessions::registry::guests::{Guest, GuestPage};

use crate::error::{Result, failed};
use crate::page::live_page::{
    LivePage, PageFiles, PageFrame, SnapshotPage, SnapshotPages, SnapshotRequest, SnapshotWork,
    StillPage, StillPages, StillWork,
};
use crate::pictures::picture_size::{PictureCrop, PictureSize};
use kangentic_app_access::PartError;

pub use caller::AgentBrowser;
pub use files::DriverFiles;
pub use frames::PageFrames;

mod caller;
mod files;
mod frames;

/// The hidden pages of the app's browser.
pub struct HiddenPages {
    lanes: Arc<LaneManager>,
}

impl HiddenPages {
    #[must_use]
    pub const fn new(lanes: Arc<LaneManager>) -> Self {
        Self { lanes }
    }
}

/// Why a page was not used. The work on it hands its own answer to its caller.
struct NotOpened(PartError);

impl From<OneShotError> for NotOpened {
    fn from(error: OneShotError) -> Self {
        Self(match error {
            OneShotError::Refused(refusal) => PartError::Refused(refusal.to_string()),
            OneShotError::Failed(error) => failed(&error.message),
        })
    }
}

const DEVELOPER_TOOLS_REFUSED: &str = "The page refused its developer tools";

#[async_trait]
impl StillPages for HiddenPages {
    async fn with_still_page(
        &self,
        url: &str,
        size: PictureSize,
        work: StillWork<'_>,
    ) -> Result<()> {
        let input = ArtifactStill {
            url: url.to_owned(),
            size: viewport(size),
        };
        let used = self
            .lanes
            .with_artifact_still_page(input, |still| async move {
                let page = OpenedPage::new(Arc::clone(&still.guest), still).map_err(NotOpened)?;
                work(Arc::new(page)).await;
                Ok(())
            });
        used.await.map_err(|NotOpened(error)| error)
    }
}

#[async_trait]
impl SnapshotPages for HiddenPages {
    async fn with_snapshot_page(
        &self,
        request: SnapshotRequest,
        work: SnapshotWork<'_>,
    ) -> Result<()> {
        let input = lanes::SnapshotPage {
            project_id: request.project_id,
            owner_key: request.owner_key,
            url: request.url,
        };
        let used = self.lanes.with_snapshot_page(input, |guest| async move {
            let page = OpenedPage::new(Arc::clone(&guest), Signed).map_err(NotOpened)?;
            // The driver lets go of every frame it did not ask for, unless the page is slowed down. This counts
            // as slowed and has no limit in it.
            let keeps_frames = guest
                .driver
                .set_network_conditions(Some(NO_NETWORK_CONDITIONS));
            if !keeps_frames.await {
                return Err(NotOpened(failed(DEVELOPER_TOOLS_REFUSED)));
            }
            work(Arc::new(page)).await;
            Ok(())
        });
        used.await.map_err(|NotOpened(error)| error)
    }
}

const fn viewport(size: PictureSize) -> ViewportSize {
    ViewportSize {
        width: size.width,
        height: size.height,
    }
}

/// A page with the sign-ins of a task.
struct Signed;

struct OpenedPage<Kind> {
    guest: Arc<Guest>,
    frames: Arc<PageFrames>,
    kind: Kind,
}

impl<Kind> OpenedPage<Kind> {
    fn new(guest: Arc<Guest>, kind: Kind) -> Result<Self> {
        if !guest.driver.attach() {
            return Err(failed(DEVELOPER_TOOLS_REFUSED));
        }
        Ok(Self {
            frames: PageFrames::new(Arc::<dyn GuestPage>::clone(&guest.page)),
            guest,
            kind,
        })
    }
}

#[async_trait]
impl<Kind: Send + Sync> LivePage for OpenedPage<Kind> {
    fn is_destroyed(&self) -> bool {
        self.guest.is_destroyed()
    }

    fn url(&self) -> String {
        self.guest.page.url().unwrap_or_default()
    }

    async fn title(&self) -> String {
        self.frames.title().await
    }

    fn main_frame(&self) -> Arc<dyn PageFrame> {
        self.frames.main(self.url())
    }

    async fn capture(&self, part: Option<PictureCrop>) -> Result<RgbaPicture> {
        self.frames.capture(part).await
    }
}

impl StillPage for OpenedPage<lanes::StillPage> {
    fn resize(&self, size: PictureSize) {
        self.kind.resize(viewport(size));
    }

    fn failed_frames(&self) -> Vec<String> {
        self.kind.failed_frames()
    }
}

impl SnapshotPage for OpenedPage<Signed> {
    fn files(&self) -> Arc<dyn PageFiles> {
        Arc::new(DriverFiles::new(Arc::<dyn GuestPage>::clone(
            &self.guest.page,
        )))
    }
}
