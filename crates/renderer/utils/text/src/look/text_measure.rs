//! Fonts as the page resolves them, and how wide a text is in one.

use kangentic_shared_domain::js;

/// The app's font for code, from the value of `--font-mono` on the page's root. For whoever draws text without
/// the page's styles.
#[must_use]
pub fn mono_font_family(font_mono: &str) -> &str {
    match js::trim(font_mono) {
        "" => "monospace",
        family => family,
    }
}

/// Measures text the way the page draws it.
pub trait TextMeasurer {
    /// The font family of the page's body, which every label has.
    fn body_font_family(&self) -> Option<String>;
    /// The width of `text` in pixels at a CSS `font`, such as `600 11px Segoe UI`. `None` where nothing can be
    /// drawn.
    fn text_width(&self, text: &str, font: &str) -> Option<f64>;
}

#[must_use]
pub fn body_font_family(measurer: &dyn TextMeasurer) -> String {
    let family = measurer
        .body_font_family()
        .filter(|family| !family.is_empty());
    family.unwrap_or_else(|| "sans-serif".to_owned())
}

/// The width of `text` with `letter_spacing_px` after each character, or 0 where nothing can be drawn.
#[must_use]
pub fn measure_text_width(
    measurer: &dyn TextMeasurer,
    text: &str,
    font: &str,
    letter_spacing_px: f64,
) -> f64 {
    // The original counts UTF-16 units, so a character outside the first 65,536 gets the space twice.
    #[expect(clippy::cast_precision_loss, reason = "a label's length")]
    let characters = js::length(text) as f64;
    let width = measurer.text_width(text, font);
    width.map_or(0.0, |width| width + letter_spacing_px * characters)
}
