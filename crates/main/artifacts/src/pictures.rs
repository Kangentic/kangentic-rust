//! Pictures of an artifact, taken of the viewer's page in a window nobody sees.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::pictures::picture::RgbaPicture;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_shared_content::artifacts::local_artifacts::{
    latest_version, shown_pdf, version_revision,
};
use kangentic_shared_domain::js::decode_uri_component;
use kangentic_shared_types::{
    LocalArtifact, LocalArtifactOriginalKind, Number, OrUnknown, ViewerVersionRef,
    ViewerVersionRefOriginal,
};
use tokio::time::{Instant, sleep};
use url::Url;

use crate::canvas::motion_steps::{MotionStep, MotionStepMiss};
use crate::error::{Result, failed};
use crate::page::live_page::{StillPage, StillPages, on_still_page};
use crate::pictures::picture_size::{PAGE_HEIGHT, PAGE_WIDTH, PictureSize, StillPurpose};
use crate::{blocking, lock};
use kangentic_app_traits::PartError;

mod images;
mod order;
pub mod picture;
pub mod picture_size;
mod report;
pub mod talk;

pub use images::{
    PicturePngs, PicturePurpose, ShownPicture, ShownPictureType, motion_strip, shown_picture,
};
pub use order::{CAPTURE_QUEUE_RELEASE, CaptureOrder};
use report::PictureReports;
pub use report::{NotDrawn, PictureFailureReason, PictureFor, capture_cause};
use talk::{
    Part, PictureTarget, SelectorMiss, board_drawn, captured_page, is_empty, picture_part,
    run_steps, show_whole_board,
};

/// Wide enough for a card on a screen that draws two pixels for each.
const CARD_STILL_WIDTH: u32 = 524;
const CARD_STILL_JPEG_QUALITY: u8 = 82;
const BOARD_STILL_JPEG_QUALITY: u8 = 92;
const READY_TIMEOUT: Duration = Duration::from_secs(12);
const READY_POLL: Duration = Duration::from_millis(30);
const MAX_KEPT_STILLS: usize = 120;
const MAX_KEPT_STILL_CHARACTERS: usize = 48 * 1024 * 1024;
/// The version the files of a draft are served as.
const DRAFT_PICTURE_VERSION: &str = "1";

/// Why a picture could not be taken.
#[derive(Debug, Clone, thiserror::Error)]
pub enum DrawError {
    #[error(transparent)]
    Step(#[from] MotionStepMiss),
    #[error(transparent)]
    Selector(#[from] SelectorMiss),
    /// `PictureCaptureFailed`, with the browser's own error for the report.
    #[error("The picture could not be drawn.")]
    Capture(#[source] PartError),
    #[error(transparent)]
    Other(#[from] PartError),
}

/// What came of taking a picture.
#[derive(Debug, Clone, PartialEq)]
pub enum Taken<T> {
    Drawn(T),
    Not(NotDrawn),
}

/// One picture of a motion check.
#[derive(Debug, Clone, PartialEq)]
pub struct LabeledFrame {
    pub label: String,
    pub image: Arc<RgbaPicture>,
    /// How long after its step it was taken, when the browser failed the first tries at it. 0 when none failed.
    pub late_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawnPicture {
    /// The first one of a motion check.
    pub image: Arc<RgbaPicture>,
    /// The frames that did not load: a file of the artifact by its path, another by its address.
    pub failed_frames: Vec<String>,
    /// The pictures of a motion check, in the order of its steps.
    pub frames: Option<Vec<LabeledFrame>>,
}

/// Makes the viewer's address for a query.
pub type ViewerUrl = Arc<dyn Fn(&[(&str, &str)]) -> String + Send + Sync>;

/// `keptStillCache(maxCount, maxCharacters)`: the newest pictures of the cards, up to a count and a size.
pub struct KeptStills {
    max_count: usize,
    max_characters: usize,
    characters: usize,
    stills: IndexMap<String, Arc<str>>,
}

impl KeptStills {
    #[must_use]
    pub fn new(max_count: usize, max_characters: usize) -> Self {
        Self {
            max_count,
            max_characters,
            characters: 0,
            stills: IndexMap::new(),
        }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<Arc<str>> {
        self.stills.get(key).cloned()
    }

    /// Keeps a picture as the newest one. It stays even when it alone is too large.
    pub fn keep(&mut self, key: &str, still: Arc<str>) {
        // A picture is a data address, so each byte is a character.
        self.characters += still.len();
        if let Some(earlier) = self.stills.shift_remove(key) {
            self.characters -= earlier.len();
        }
        self.stills.insert(key.to_owned(), still);
        while self.stills.len() > 1
            && (self.stills.len() > self.max_count || self.characters > self.max_characters)
        {
            if let Some((_, oldest)) = self.stills.shift_remove_index(0) {
                self.characters -= oldest.len();
            }
        }
    }
}

/// Which files a picture is of, as the viewer's address says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnVersion {
    /// The number of the version, or `original`.
    pub version: String,
    pub revision: Option<String>,
    pub saved_at: String,
}

impl DrawnVersion {
    fn url(&self, viewer_url: &ViewerUrl, board: u32) -> String {
        let board = board.to_string();
        let revision = self.revision.as_deref().map(|revision| ("r", revision));
        let query = [("v", &*self.version)]
            .into_iter()
            .chain(revision)
            .chain([("still", "1"), ("b", &*board)]);
        viewer_url(&query.collect::<Vec<_>>())
    }
}

/// `drawnVersion(artifact, asked)`: what to draw, the newest version when none is asked for. `None` for a
/// version that is gone, and for a file the viewer draws no picture of.
#[must_use]
pub fn drawn_version(
    artifact: &LocalArtifact,
    asked: Option<&ViewerVersionRef>,
) -> Option<DrawnVersion> {
    let number: Option<Number> = match asked {
        None => latest_version(artifact),
        Some(ViewerVersionRef::Number(number)) => Some(*number),
        Some(ViewerVersionRef::Original(_)) => None,
    };
    let shown = number.map_or(
        ViewerVersionRef::Original(ViewerVersionRefOriginal::Original),
        ViewerVersionRef::Number,
    );
    if shown_pdf(artifact, Some(&shown)).is_some() {
        return None;
    }
    if let Some(number) = number {
        let version = artifact
            .versions
            .iter()
            .find(|version| version.number == number)?;
        return Some(DrawnVersion {
            version: number.to_string(),
            revision: version_revision(&version.saved_at),
            saved_at: version.saved_at.clone(),
        });
    }
    let original = artifact.original.as_ref()?;
    let has_no_picture = matches!(
        original.kind,
        OrUnknown::Known(
            LocalArtifactOriginalKind::Pdf
                | LocalArtifactOriginalKind::Audio
                | LocalArtifactOriginalKind::File
        )
    );
    (!has_no_picture).then(|| DrawnVersion {
        version: "original".to_owned(),
        revision: None,
        saved_at: original.saved_at.clone(),
    })
}

/// `frameName(url)`: a file of the artifact by its path in it, and anything else by its address.
#[must_use]
pub fn frame_name(address: &str) -> String {
    let own_file = || {
        let url = Url::parse(address).ok()?;
        let mut parts = url.path().strip_prefix("/a/")?.splitn(3, '/');
        let (token, version, file) = (parts.next()?, parts.next()?, parts.next()?);
        let is_own = url.host_str() == Some("127.0.0.1")
            && ![token, version, file].iter().any(|part| part.is_empty());
        if is_own {
            decode_uri_component(file)
        } else {
            None
        }
    };
    own_file().unwrap_or_else(|| address.to_owned())
}

type StillInFlight = Shared<BoxFuture<'static, Result<Option<Arc<str>>, DrawError>>>;

/// Takes the pictures, one at a time, and keeps those of the cards.
pub struct ArtifactPictures {
    pages: Arc<dyn StillPages>,
    order: Arc<CaptureOrder>,
    reports: PictureReports,
    kept: Mutex<KeptStills>,
    in_flight: Mutex<HashMap<String, StillInFlight>>,
}

impl ArtifactPictures {
    /// `order` is the line every hidden page waits in, also one that is no picture.
    #[must_use]
    pub fn new(
        pages: Arc<dyn StillPages>,
        order: Arc<CaptureOrder>,
        reports: Arc<dyn ErrorReports>,
    ) -> Self {
        Self {
            pages,
            order,
            reports: PictureReports::new(reports),
            kept: Mutex::new(KeptStills::new(MAX_KEPT_STILLS, MAX_KEPT_STILL_CHARACTERS)),
            in_flight: Mutex::default(),
        }
    }

    /// `artifactPicture(artifact, viewerUrl, version, board, pictureFor, target, steps)`: a board at its own
    /// size, for the clipboard or an agent. `None` when there is none, which is then reported if it is a defect.
    /// `viewer_url` is only run when there is something to draw.
    ///
    /// # Errors
    /// When a step or the selector finds nothing, or the browser fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is one choice of the caller, as in the original"
    )]
    pub async fn picture(
        &self,
        artifact: &LocalArtifact,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send,
        version: &ViewerVersionRef,
        board: u32,
        picture_for: PictureFor,
        target: Option<&PictureTarget>,
        steps: Option<&[MotionStep]>,
    ) -> Result<Option<DrawnPicture>, DrawError> {
        let Some(drawn) = drawn_version(artifact, Some(version)) else {
            return Ok(None);
        };
        let url = drawn.url(&viewer_url.await?, board);
        self.capture(&url, picture_for, target, steps).await
    }

    /// `draftPicture(urlFor, board, target, steps)`: a board of files no version holds.
    ///
    /// # Errors
    /// As [`Self::picture`].
    pub async fn draft_picture(
        &self,
        viewer_url: &ViewerUrl,
        board: u32,
        target: Option<&PictureTarget>,
        steps: Option<&[MotionStep]>,
    ) -> Result<Option<DrawnPicture>, DrawError> {
        let board = board.to_string();
        let url = viewer_url(&[("v", DRAFT_PICTURE_VERSION), ("still", "1"), ("b", &board)]);
        self.capture(&url, PictureFor::Agent, target, steps).await
    }

    /// `artifactStill(artifactKey, artifact, viewerUrl, version)`: the picture of the first board as a data
    /// address. It is a card's small one when no version is named, and otherwise as large as the board. Callers
    /// that ask at once share one, which goes on when they go away.
    ///
    /// # Errors
    /// When the browser fails.
    pub async fn still(
        self: &Arc<Self>,
        artifact_key: &str,
        artifact: &LocalArtifact,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send + 'static,
        version: Option<&ViewerVersionRef>,
    ) -> Result<Option<Arc<str>>, DrawError> {
        let Some(drawn) = drawn_version(artifact, version) else {
            return Ok(None);
        };
        let picture_for = if version.is_some() {
            PictureFor::Board
        } else {
            PictureFor::Card
        };
        let size = if version.is_some() { "board" } else { "card" };
        let key = format!("{artifact_key}:{}:{}:{size}", drawn.version, drawn.saved_at);
        let running = {
            // Held for both looks, so that a picture that is done in between is not taken again.
            let mut in_flight = lock(&self.in_flight);
            if let Some(kept) = lock(&self.kept).get(&key) {
                return Ok(Some(kept));
            }
            let begin = || self.begin_still(key.clone(), drawn, viewer_url, picture_for);
            in_flight.entry(key.clone()).or_insert_with(begin).clone()
        };
        running.await
    }

    fn begin_still(
        self: &Arc<Self>,
        key: String,
        drawn: DrawnVersion,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send + 'static,
        picture_for: PictureFor,
    ) -> StillInFlight {
        let pictures = Arc::clone(self);
        let work = tokio::spawn(async move {
            let still = pictures.draw_still(&drawn, viewer_url, picture_for).await;
            if let Ok(Some(still)) = &still {
                lock(&pictures.kept).keep(&key, Arc::clone(still));
            }
            lock(&pictures.in_flight).remove(&key);
            still
        });
        async move {
            work.await
                .unwrap_or_else(|error| Err(failed(&error.to_string()).into()))
        }
        .boxed()
        .shared()
    }

    async fn draw_still(
        &self,
        drawn: &DrawnVersion,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send,
        picture_for: PictureFor,
    ) -> Result<Option<Arc<str>>, DrawError> {
        let url = drawn.url(&viewer_url.await?, 0);
        let Some(DrawnPicture { image, .. }) = self.capture(&url, picture_for, None, None).await?
        else {
            return Ok(None);
        };
        let still = blocking(move || {
            if picture_for == PictureFor::Board {
                return images::jpeg(&image, BOARD_STILL_JPEG_QUALITY);
            }
            images::jpeg(
                &images::resized_to_width(&image, CARD_STILL_WIDTH)?,
                CARD_STILL_JPEG_QUALITY,
            )
        })
        .await?;
        Ok(Some(
            format!("data:image/jpeg;base64,{}", BASE64_STANDARD.encode(still)).into(),
        ))
    }

    async fn capture(
        &self,
        url: &str,
        picture_for: PictureFor,
        target: Option<&PictureTarget>,
        steps: Option<&[MotionStep]>,
    ) -> Result<Option<DrawnPicture>, DrawError> {
        let work = self.capture_now(url, picture_for.purpose(), target, steps);
        match self.order.run(work).await? {
            Taken::Drawn(picture) => Ok(Some(picture)),
            Taken::Not(reason) => {
                self.reports.not_drawn(picture_for, reason);
                Ok(None)
            }
        }
    }

    async fn capture_now(
        &self,
        url: &str,
        purpose: StillPurpose,
        target: Option<&PictureTarget>,
        steps: Option<&[MotionStep]>,
    ) -> Result<Taken<DrawnPicture>, DrawError> {
        let size = PictureSize {
            width: PAGE_WIDTH,
            height: PAGE_HEIGHT,
        };
        on_still_page(&*self.pages, url, size, |page| async move {
            capture_page(&*page, purpose, target, steps).await
        })
        .await?
    }
}

/// `None` once the viewer says it drew its board.
async fn until_ready(page: &dyn StillPage) -> Result<Option<NotDrawn>> {
    let deadline = Instant::now() + READY_TIMEOUT;
    let main = page.main_frame();
    loop {
        let state = main
            .evaluate("document.documentElement.dataset.still ?? \"\"")
            .await?;
        if state == "ready" {
            return Ok(None);
        }
        if state == "failed" {
            let script = "document.documentElement.dataset.stillReason ?? \"\"";
            let reason = main.evaluate(script).await?;
            return Ok(Some(NotDrawn::Failed(PictureFailureReason::read(
                reason.as_str(),
            ))));
        }
        if Instant::now() > deadline {
            return Ok(Some(NotDrawn::TimedOut));
        }
        sleep(READY_POLL).await;
    }
}

async fn capture_page(
    page: &dyn StillPage,
    purpose: StillPurpose,
    target: Option<&PictureTarget>,
    steps: Option<&[MotionStep]>,
) -> Result<Taken<DrawnPicture>, DrawError> {
    if let Some(reason) = until_ready(page).await? {
        return Ok(Taken::Not(reason));
    }
    board_drawn(page, steps.is_some()).await;
    show_whole_board(page, purpose).await?;
    let failed_frames = || {
        page.failed_frames()
            .iter()
            .map(|url| frame_name(url))
            .collect()
    };
    if let Some(steps) = steps {
        let frames = match run_steps(page, steps, target).await? {
            Taken::Drawn(frames) => frames,
            Taken::Not(reason) => return Ok(Taken::Not(reason)),
        };
        let first = frames
            .first()
            .ok_or_else(|| failed("The steps took no picture"))?;
        return Ok(Taken::Drawn(DrawnPicture {
            image: Arc::clone(&first.image),
            failed_frames: failed_frames(),
            frames: Some(frames),
        }));
    }
    let part = match picture_part(page, target, None).await? {
        Part::OffBoard => return Ok(Taken::Not(NotDrawn::OffBoard)),
        Part::Whole => None,
        Part::Crop(crop) => Some(crop),
    };
    let (image, _) = captured_page(page, part).await?;
    if is_empty(&image) {
        return Ok(Taken::Not(NotDrawn::Empty));
    }
    Ok(Taken::Drawn(DrawnPicture {
        image: Arc::new(image),
        failed_frames: failed_frames(),
        frames: None,
    }))
}
