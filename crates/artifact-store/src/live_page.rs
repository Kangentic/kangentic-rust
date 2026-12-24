//! A page that is open in the app's browser, as the artifact code talks to it. The browser is behind these
//! traits, so that the logic runs against a page a test scripts.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use kangentic_diagnostics::picture::RgbaPicture;
use serde_json::Value;

use crate::error::{Result, failed};
use crate::picture_size::{PictureCrop, PictureSize};

/// One document in a page: the page's own, or that of a frame in it.
#[async_trait]
pub trait PageFrame: Send + Sync {
    /// The same for as long as the frame is in the page.
    fn id(&self) -> &str;

    /// Where the frame was when it was listed, with the part after the `#`.
    fn url(&self) -> &str;

    /// Runs a script and waits for its promise. `undefined` is `null`.
    async fn evaluate(&self, script: &str) -> Result<Value>;

    /// The frames directly in this one, in the page's order.
    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>>;
}

/// An open page.
#[async_trait]
pub trait LivePage: Send + Sync {
    fn is_destroyed(&self) -> bool;

    fn url(&self) -> String;

    /// The title a browser's tab shows.
    async fn title(&self) -> String;

    fn main_frame(&self) -> Arc<dyn PageFrame>;

    /// The pixels of the page, or of a part of it. A page is drawn on white, so every pixel is opaque.
    async fn capture(&self, part: Option<PictureCrop>) -> Result<RgbaPicture>;
}

/// What a site answered when a page asked it for a file.
pub struct FileAnswer {
    /// Whether the status is one of success.
    pub ok: bool,
    /// The headers as they came.
    pub content_length: Option<String>,
    pub content_type: Option<String>,
    /// Dropping it ends the download.
    pub body: Box<dyn FileBody>,
}

/// The bytes of a file, as they arrive.
#[async_trait]
pub trait FileBody: Send {
    /// The next bytes, or `None` at the end.
    async fn next(&mut self) -> Result<Option<Vec<u8>>>;
}

/// Asks for files as a page does, with its cookies: `session.fetch(address)`.
#[async_trait]
pub trait PageFiles: Send + Sync {
    async fn fetch(&self, address: &str) -> Result<FileAnswer>;
}

/// A page nobody sees, opened with the sign-ins of a task to copy it.
pub trait SnapshotPage: LivePage {
    fn files(&self) -> Arc<dyn PageFiles>;
}

/// The page to copy, and whose sign-ins it opens with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRequest {
    pub project_id: String,
    pub owner_key: String,
    pub url: String,
}

pub type SnapshotWork<'work> = Box<dyn FnOnce(Arc<dyn SnapshotPage>) -> PageWork<'work> + Send + 'work>;

/// Opens the pages a copy is taken of.
#[async_trait]
pub trait SnapshotPages: Send + Sync {
    /// Opens the page, runs `work` on it once it is loaded, and closes it. When this succeeds, the work ran.
    async fn with_snapshot_page(&self, request: SnapshotRequest, work: SnapshotWork<'_>) -> Result<()>;
}

/// The Artifacts viewer in a window nobody sees, opened for a picture.
pub trait StillPage: LivePage {
    fn resize(&self, size: PictureSize);

    /// The addresses of the frames that did not load so far.
    fn failed_frames(&self) -> Vec<String>;
}

pub type PageWork<'work> = Pin<Box<dyn Future<Output = ()> + Send + 'work>>;
pub type StillWork<'work> = Box<dyn FnOnce(Arc<dyn StillPage>) -> PageWork<'work> + Send + 'work>;

/// Opens the pages pictures are taken of.
#[async_trait]
pub trait StillPages: Send + Sync {
    /// Opens `url`, runs `work` on it once it is loaded, and closes the page. When this succeeds, the work ran.
    async fn with_still_page(&self, url: &str, size: PictureSize, work: StillWork<'_>) -> Result<()>;
}

/// `withArtifactStillPage(input, work)`
pub(crate) async fn on_still_page<Output, Work>(
    pages: &dyn StillPages,
    url: &str,
    size: PictureSize,
    work: impl FnOnce(Arc<dyn StillPage>) -> Work + Send,
) -> Result<Output>
where
    Output: Send,
    Work: Future<Output = Output> + Send,
{
    let mut answer = None;
    let slot = &mut answer;
    let work: StillWork<'_> = Box::new(move |page| {
        Box::pin(async move {
            *slot = Some(work(page).await);
        })
    });
    pages.with_still_page(url, size, work).await?;
    answer.ok_or_else(|| failed("The page closed before it was read"))
}

/// `withSnapshotPage(input, work)`
pub(crate) async fn on_snapshot_page<Output, Work>(
    pages: &dyn SnapshotPages,
    request: SnapshotRequest,
    work: impl FnOnce(Arc<dyn SnapshotPage>) -> Work + Send,
) -> Result<Output>
where
    Output: Send,
    Work: Future<Output = Result<Output>> + Send,
{
    let mut answer = None;
    let slot = &mut answer;
    let work: SnapshotWork<'_> = Box::new(move |page| {
        Box::pin(async move {
            *slot = Some(work(page).await);
        })
    });
    pages.with_snapshot_page(request, work).await?;
    answer.ok_or_else(|| failed("The page closed before it was read"))?
}

/// `main.framesInSubtree` without `main` itself, each frame before those inside it.
///
/// # Errors
/// When the page is gone. A frame that went away meanwhile only has no frames of its own.
pub(crate) async fn frames_below(main: &dyn PageFrame) -> Result<Vec<Arc<dyn PageFrame>>> {
    let mut found = Vec::new();
    let mut level = main.children().await?;
    while !level.is_empty() {
        let deeper = join_all(level.iter().map(|frame| frame.children())).await;
        found.append(&mut level);
        level = deeper.into_iter().flatten().flatten().collect();
    }
    Ok(found)
}

/// `frameAt(guest, address)`: the first frame at an address. An address that is no text is nowhere.
pub(crate) async fn frame_at(page: &dyn LivePage, address: &Value) -> Result<Option<Arc<dyn PageFrame>>> {
    let frames = frames_below(&*page.main_frame()).await?;
    Ok(frames
        .into_iter()
        .find(|frame| Some(frame.url()) == address.as_str()))
}

/// `within(longestMs, ask)`: the answer, or nothing when it fails or takes longer.
pub(crate) async fn within<T>(longest: Duration, ask: impl Future<Output = Result<T>>) -> Option<T> {
    tokio::time::timeout(longest, ask).await.ok()?.ok()
}
