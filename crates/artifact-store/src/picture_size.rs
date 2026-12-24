//! How large a picture of a page is, and which part of the page a crop shows.

use kangentic_shared_domain::js;

/// The width a page is drawn at, in CSS pixels.
pub const PAGE_WIDTH: f64 = 1280.0;
pub const PAGE_HEIGHT: f64 = 700.0;
const MAX_PAGE_HEIGHT: f64 = 4000.0;
const MAX_COPY_WIDTH: f64 = 3840.0;
const MAX_COPY_HEIGHT: f64 = 12_000.0;
/// Room around a crop, so a mark on its edge still shows.
const CROP_MARGIN: f64 = 16.0;

/// What a picture is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StillPurpose {
    Card,
    Board,
    /// The picture the owner copies, at the board's own width.
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PictureSize {
    pub width: f64,
    pub height: f64,
}

/// A rectangle on a page, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PictureCrop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A height such as 899.995 is 900 rows, not 899.
fn whole_rows(height: f64) -> f64 {
    (height + 0.01).floor()
}

/// The size of a picture of a page that is `drawn_height` high, of a board that is `board_width` wide.
#[must_use]
#[expect(
    clippy::manual_clamp,
    reason = "`Math.max` first, so a page with no height gets the smallest picture"
)]
pub fn picture_size(
    purpose: StillPurpose,
    drawn_height: Option<f64>,
    board_width: Option<f64>,
) -> PictureSize {
    let height = drawn_height.unwrap_or(PAGE_HEIGHT);
    if purpose != StillPurpose::Copy {
        return PictureSize {
            width: PAGE_WIDTH,
            height: whole_rows(height).max(PAGE_HEIGHT).min(MAX_PAGE_HEIGHT),
        };
    }
    let width = board_width.map_or(PAGE_WIDTH, |width| js::round(width).min(MAX_COPY_WIDTH));
    PictureSize {
        width,
        height: whole_rows(height * width / PAGE_WIDTH)
            .max(1.0)
            .min(MAX_COPY_HEIGHT),
    }
}

/// The crop with its margin, in whole pixels of the page. `None` when it lies outside the page.
#[must_use]
pub fn crop_on_page(crop: PictureCrop, page: PictureSize) -> Option<PictureCrop> {
    let left = (crop.x - CROP_MARGIN).floor().max(0.0);
    let top = (crop.y - CROP_MARGIN).floor().max(0.0);
    let right = (crop.x + crop.width + CROP_MARGIN).ceil().min(page.width);
    let bottom = (crop.y + crop.height + CROP_MARGIN).ceil().min(page.height);
    (right > left && bottom > top).then_some(PictureCrop {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}
