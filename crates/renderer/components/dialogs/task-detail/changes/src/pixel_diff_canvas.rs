//! How large two pictures are compared: `pixel-diff-canvas.ts`.

/// A picture of lines has no pixels of its own, and is shown larger than it says. So it is compared near the size it
/// shows at.
const VECTOR_LONG_EDGE: f64 = 1024.0;
const VECTOR_MAX_SCALE: f64 = 16.0;

/// A comparison holds several copies of its canvas. Past this many pixels it is refused.
pub const PIXEL_DIFF_MAX_PIXELS: f64 = 4096.0 * 4096.0;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PixelDiffCanvas {
    /// How much larger than its own size each picture is drawn.
    pub scale: f64,
    pub width: f64,
    pub height: f64,
}

/// One canvas that holds both pictures, each from the top left. None when it would be too large.
#[must_use]
pub fn pixel_diff_canvas(
    before: (f64, f64),
    after: (f64, f64),
    scalable: bool,
) -> Option<PixelDiffCanvas> {
    let (width, height) = (before.0.max(after.0), before.1.max(after.1));
    let scale = if scalable {
        let fits = (VECTOR_LONG_EDGE / width.max(height)).floor();
        fits.clamp(1.0, VECTOR_MAX_SCALE)
    } else {
        1.0
    };
    let (width, height) = (width * scale, height * scale);
    (width * height <= PIXEL_DIFF_MAX_PIXELS).then_some(PixelDiffCanvas {
        scale,
        width,
        height,
    })
}
