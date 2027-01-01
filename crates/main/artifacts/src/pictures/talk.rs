//! What is asked of the viewer's page on the way to a picture.

use std::sync::Arc;
use std::time::Duration;

use crate::pictures::picture::RgbaPicture;
use kangentic_app_traits::PartError;
use serde::Deserialize;
use serde_json::Value;
use tokio::time::{Instant, sleep, sleep_until};

use super::{DrawError, LabeledFrame, NotDrawn, Taken};
use crate::canvas::motion_steps::{
    MotionStep, MotionStepMiss, StepMissReason, click_script, quoted, wheel_script,
};
use crate::error::{Result, failed};
use crate::js::to_number;
use crate::page::live_page::{LivePage, PageFrame, StillPage, frame_at, frame_below, within};
use crate::pictures::picture_size::{
    PAGE_HEIGHT, PAGE_WIDTH, PictureCrop, PictureSize, StillPurpose, crop_on_page, picture_size,
};

const RESIZE_TIMEOUT: Duration = Duration::from_secs(1);
const RESIZE_POLL: Duration = Duration::from_millis(30);
/// How long a board that does not say it is drawn is given.
const BOARD_DRAWN_MAX: Duration = Duration::from_millis(700);
const VIDEOS_LOADED_MAX: Duration = Duration::from_secs(3);
/// The wait before each further try at a picture the browser failed.
pub const CAPTURE_RETRY_WAITS: [Duration; 4] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(800),
];
/// After the first retry, no further try starts later than this after the first ask. The next picture waits behind this one.
pub const CAPTURE_RETRY_BOUND: Duration = Duration::from_secs(2);

// The pages of agents run these, so they stay JavaScript.
/// Puts every animation that ends at its end.
pub const END_ENTRANCES_SCRIPT: &str = include_str!("scripts/end-entrances.js").trim_ascii_end();
/// Stops every animation that does not end, at its start.
pub const HOLD_LOOPS_SCRIPT: &str = include_str!("scripts/hold-loops.js").trim_ascii_end();
/// `true` once the board is drawn, or `false` when it could still change.
pub const BOARD_DRAWN_SCRIPT: &str = include_str!("scripts/board-drawn.js").trim_ascii_end();
/// Takes the controls off each video, and waits for its first frame.
pub const VIDEOS_LOADED_SCRIPT: &str = include_str!("scripts/videos-loaded.js").trim_ascii_end();
/// Where the frames of the viewer's page are, and how much of each shows.
const FRAMES_ON_PAGE_SCRIPT: &str = include_str!("scripts/frames-on-page.js").trim_ascii_end();
/// Where the element is that a selector finds on the board.
const SELECTOR_BOX_SCRIPT: &str = include_str!("scripts/selector-box.js").trim_ascii_end();
const BOARD_ADDRESS_SCRIPT: &str =
    "document.querySelector('[data-still-board] iframe')?.src ?? null";
const PAGE_SIZE_SCRIPT: &str = "[window.innerWidth, window.innerHeight]";

/// Waits until the page drew twice, or for `longest_ms`.
#[must_use]
pub fn settled_script(longest_ms: u32) -> String {
    include_str!("scripts/frame-settled.js")
        .trim_ascii_end()
        .replacen("LONGEST", &longest_ms.to_string(), 1)
}

/// The part of a page a picture is of.
#[derive(Debug, Clone, PartialEq)]
pub enum PictureTarget {
    Crop(PictureCrop),
    /// What a CSS selector finds on the board.
    Selector(String),
}

/// `PictureSelectorMiss`
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SelectorMiss {
    #[error("That is not a CSS selector.")]
    Invalid,
    #[error("Nothing on the board matches that selector.")]
    Missing,
}

/// What of the page is taken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Whole,
    Crop(PictureCrop),
    OffBoard,
}

async fn board_frame(page: &dyn LivePage) -> Result<Option<Arc<dyn PageFrame>>> {
    let address = page.main_frame().evaluate(BOARD_ADDRESS_SCRIPT).await?;
    frame_at(page, &address).await
}

/// `boardDrawn(guest, playing)`: ends the board's entrances, holds its loops unless they are to play, and waits
/// until it is drawn.
pub async fn board_drawn(page: &dyn LivePage, playing: bool) {
    let frame = within(BOARD_DRAWN_MAX, board_frame(page)).await.flatten();
    if let Some(frame) = &frame {
        within(VIDEOS_LOADED_MAX, frame.evaluate(VIDEOS_LOADED_SCRIPT)).await;
        within(BOARD_DRAWN_MAX, frame.evaluate(END_ENTRANCES_SCRIPT)).await;
        if !playing {
            within(BOARD_DRAWN_MAX, frame.evaluate(HOLD_LOOPS_SCRIPT)).await;
        }
    }
    let longest = Instant::now() + BOARD_DRAWN_MAX;
    if let Some(frame) = &frame
        && within(BOARD_DRAWN_MAX, frame.evaluate(BOARD_DRAWN_SCRIPT)).await
            == Some(Value::Bool(true))
    {
        return;
    }
    sleep_until(longest).await;
}

async fn read_number(page: &dyn LivePage, field: &str) -> Result<Option<f64>> {
    let script = format!("Number(document.documentElement.dataset.{field})");
    let reported = page.main_frame().evaluate(&script).await?;
    Ok(reported.as_f64().filter(|number| *number > 0.0))
}

/// `showWholeBoard(guest, resize, purpose)`: makes the page as large as its board.
///
/// # Errors
/// When the page does not answer.
pub async fn show_whole_board(page: &dyn StillPage, purpose: StillPurpose) -> Result<()> {
    let height = read_number(page, "stillHeight").await?;
    let width = read_number(page, "stillWidth").await?;
    let size = picture_size(purpose, height, width);
    if size.width == PAGE_WIDTH && size.height == PAGE_HEIGHT {
        return Ok(());
    }
    page.resize(size);
    let main = page.main_frame();
    let deadline = Instant::now() + RESIZE_TIMEOUT;
    while Instant::now() < deadline {
        let shown = main.evaluate(PAGE_SIZE_SCRIPT).await?;
        let sides = shown.as_array().map(Vec::as_slice);
        if let Some([width, height]) = sides
            && width.as_f64() == Some(size.width)
            && height.as_f64() == Some(size.height)
        {
            break;
        }
        sleep(RESIZE_POLL).await;
    }
    main.evaluate(&settled_script(500)).await?;
    Ok(())
}

#[derive(Deserialize)]
struct FrameOnPage {
    src: String,
    x: f64,
    y: f64,
    zoom: f64,
    /// How many square pixels of it are on the page.
    shown: f64,
}

async fn selector_box(page: &dyn LivePage, selector: &str) -> Result<PictureCrop, DrawError> {
    let main = page.main_frame();
    let mut frames: Vec<FrameOnPage> = match main.evaluate(FRAMES_ON_PAGE_SCRIPT).await? {
        Value::String(frames) => {
            serde_json::from_str(&frames).map_err(|error| failed(&error.to_string()))?
        }
        _ => Vec::new(),
    };
    frames.retain(|frame| frame.shown > 0.0);
    frames.sort_by(|first, second| second.shown.total_cmp(&first.shown));
    let board = frames.first().ok_or(SelectorMiss::Missing)?;
    let frame = frame_below(&*main, |url| url == board.src).await?;
    let frame = frame.ok_or(SelectorMiss::Missing)?;
    let script = SELECTOR_BOX_SCRIPT.replacen("SELECTOR", &quoted(selector), 1);
    let found = frame.evaluate(&script).await?;
    if found == "invalid" {
        return Err(SelectorMiss::Invalid.into());
    }
    let parts: Option<Vec<f64>> = found
        .as_array()
        .and_then(|parts| parts.iter().map(Value::as_f64).collect());
    match parts.as_deref() {
        Some(&[left, top, width, height]) if width > 0.0 && height > 0.0 => Ok(PictureCrop {
            x: board.x + left * board.zoom,
            y: board.y + top * board.zoom,
            width: width * board.zoom,
            height: height * board.zoom,
        }),
        _ => Err(SelectorMiss::Missing.into()),
    }
}

async fn page_size_of(page: &dyn LivePage) -> Result<PictureSize> {
    let size = page.main_frame().evaluate(PAGE_SIZE_SCRIPT).await?;
    // A side that is no number leaves nothing of a crop, as `NaN` does in the original.
    let side = |index: usize| match size.get(index) {
        Some(Value::String(text)) => to_number(text),
        Some(side) => side.as_f64(),
        None => None,
    };
    Ok(PictureSize {
        width: side(0).unwrap_or(0.0),
        height: side(1).unwrap_or(0.0),
    })
}

/// `pictureRect(guest, target, pageSize)`
///
/// # Errors
/// [`DrawError::Selector`] when the selector finds nothing, and the page's own errors.
pub async fn picture_part(
    page: &dyn LivePage,
    target: Option<&PictureTarget>,
    page_size: Option<PictureSize>,
) -> Result<Part, DrawError> {
    let crop = match target {
        None => return Ok(Part::Whole),
        Some(PictureTarget::Crop(crop)) => *crop,
        Some(PictureTarget::Selector(selector)) => selector_box(page, selector).await?,
    };
    let page_size = match page_size {
        Some(size) => size,
        None => page_size_of(page).await?,
    };
    Ok(crop_on_page(crop, page_size).map_or(Part::OffBoard, Part::Crop))
}

/// `capturedPage(guest, rect)`: asks again while the browser fails it, as it can on a busy computer. Each try
/// waits longer, because two asks in a row can land in the same short stall. The first retry always happens,
/// however slowly the first ask failed. The bound stops the tries after it, and cuts none off.
///
/// The time is how long after the first ask the answered one was made, and nothing when the first answered.
pub(super) async fn captured_page(
    page: &dyn LivePage,
    part: Option<PictureCrop>,
) -> Result<(RgbaPicture, Duration), DrawError> {
    let began = Instant::now();
    let mut waits = CAPTURE_RETRY_WAITS.into_iter();
    let mut late = Duration::ZERO;
    loop {
        let error = match page.capture(part).await {
            Ok(picture) => return Ok((picture, late)),
            Err(error) => error,
        };
        if page.is_destroyed() {
            // Only the end of the app closes this page, so there is nothing to ask again or to report.
            let closing = "Kangentic is closing its windows. Try again.";
            return Err(PartError::Refused(closing.to_owned()).into());
        }
        let is_first = waits.len() == CAPTURE_RETRY_WAITS.len();
        let wait = waits
            .next()
            .filter(|wait| is_first || began.elapsed() + *wait <= CAPTURE_RETRY_BOUND);
        let Some(wait) = wait else {
            return Err(DrawError::Capture(error));
        };
        sleep(wait).await;
        late = began.elapsed();
    }
}

pub(super) fn is_empty(picture: &RgbaPicture) -> bool {
    picture.width == 0 || picture.height == 0
}

async fn pictured(
    page: &dyn LivePage,
    label: &str,
    target: Option<&PictureTarget>,
    page_size: Option<PictureSize>,
) -> Result<Taken<LabeledFrame>, DrawError> {
    page.main_frame().evaluate(&settled_script(100)).await?;
    let part = match picture_part(page, target, page_size).await? {
        Part::OffBoard => return Ok(Taken::Not(NotDrawn::OffBoard)),
        Part::Whole => None,
        Part::Crop(crop) => Some(crop),
    };
    let (image, late) = captured_page(page, part).await?;
    if is_empty(&image) {
        return Ok(Taken::Not(NotDrawn::Empty));
    }
    Ok(Taken::Drawn(LabeledFrame {
        label: label.to_owned(),
        image: Arc::new(image),
        late_ms: u64::try_from(late.as_millis()).unwrap_or(u64::MAX),
    }))
}

/// `runSteps(guest, steps, target)`: does the steps on the board, and gives the pictures they took.
///
/// # Errors
/// [`DrawError::Step`] for a step that finds nothing, and the page's own errors.
pub async fn run_steps(
    page: &dyn LivePage,
    steps: &[MotionStep],
    target: Option<&PictureTarget>,
) -> Result<Taken<Vec<LabeledFrame>>, DrawError> {
    let mut frames = Vec::new();
    let page_size = match target {
        Some(_) => Some(page_size_of(page).await?),
        None => None,
    };
    for (step_index, step) in steps.iter().enumerate() {
        let missed = |reason| DrawError::Step(MotionStepMiss { step_index, reason });
        let script = match step {
            MotionStep::Wait(milliseconds) => {
                sleep(Duration::from_millis(u64::from(*milliseconds))).await;
                continue;
            }
            MotionStep::Picture(label) => {
                match pictured(page, label, target, page_size).await {
                    Ok(Taken::Drawn(frame)) => frames.push(frame),
                    Ok(Taken::Not(reason)) => return Ok(Taken::Not(reason)),
                    Err(DrawError::Selector(SelectorMiss::Invalid)) => {
                        return Err(missed(StepMissReason::Invalid));
                    }
                    Err(DrawError::Selector(SelectorMiss::Missing)) => {
                        return Err(missed(StepMissReason::Missing));
                    }
                    Err(error) => return Err(error),
                }
                continue;
            }
            MotionStep::Click(selector) => click_script(selector),
            MotionStep::Wheel(wheel) => wheel_script(wheel),
        };
        let frame = board_frame(page).await?;
        let frame = frame.ok_or_else(|| missed(StepMissReason::LeftBoard))?;
        let answer = frame.evaluate(&script).await?;
        if answer == "invalid" {
            return Err(missed(StepMissReason::Invalid));
        }
        if answer == "missing" {
            return Err(missed(StepMissReason::Missing));
        }
    }
    Ok(Taken::Drawn(frames))
}
