//! Which characters are measured, and what their widths say of a font. A port of `fontMeasurements.js` and `fontInfo.js`.

use crate::view::draw::line::SpaceSigns;
use crate::view::pane::Font;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
    Linux,
}

impl Platform {
    /// The system that a browser says it runs on.
    #[must_use]
    pub fn of(user_agent: &str) -> Self {
        if user_agent.contains("Macintosh") {
            Self::Mac
        } else if user_agent.contains("Linux") {
            Self::Linux
        } else {
            Self::Windows
        }
    }

    fn default_font(self) -> &'static str {
        match self {
            Self::Windows => "Consolas, 'Courier New', monospace",
            Self::Mac => "Menlo, Monaco, 'Courier New', monospace",
            Self::Linux => "'Droid Sans Mono', monospace",
        }
    }
}

/// The wanted font with the ones of the system behind it: `getMassagedFontFamily`.
#[must_use]
pub fn with_fallback(family: &str, platform: Platform) -> String {
    let fallback = platform.default_font();
    if family == fallback {
        return family.to_owned();
    }
    let is_list = family.contains([',', '"', '\'']);
    if !is_list && family.contains(['+', ' ']) {
        format!("\"{family}\", {fallback}")
    } else {
        format!("{family}, {fallback}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Regular,
    Italic,
    Bold,
}

/// The characters whose widths `font_of` asks for, in its order.
pub fn measured() -> impl Iterator<Item = (char, Look)> {
    let regular = "n\u{ff4d} 0123456789\u{2192}\u{ffeb}\u{b7}\u{2e31}".chars();
    let regular = regular.map(|character| (character, Look::Regular));
    let samples = "|/-_ilm%".chars();
    regular.chain(samples.flat_map(|character| {
        [Look::Regular, Look::Italic, Look::Bold].map(|look| (character, look))
    }))
}

/// What the widths of the `measured` characters say.
#[must_use]
pub fn font_of(widths: &[f64], platform: Platform) -> Font {
    let width = |index: usize| widths.get(index).copied().unwrap_or(0.0);
    let (half, full, space) = (width(0), width(1), width(2));
    let digit = (3..13).map(width).fold(0.0, f64::max);
    let (arrow, half_arrow, dot, separator_dot) = (width(13), width(14), width(15), width(16));
    let others = [space, arrow, dot].into_iter();
    let others = others.chain((3..13).map(width));
    let is_monospace = others
        .chain(widths.iter().skip(17).copied())
        .all(|width| (half - width).abs() <= 0.005);
    #[expect(clippy::float_cmp, reason = "the same count of pixels, or another one")]
    let breaks_monospace = is_monospace && half_arrow != half;
    // A width the browser could not tell is taken for five pixels.
    let is_read = [half, full, space, digit].iter().all(|width| *width > 2.0);
    let read = |width: f64| if is_read { width } else { width.max(5.0) };
    let (space, dot, separator_dot) = (read(space), read(dot), read(separator_dot));
    let is_separator_closer = (separator_dot - space).abs() < (dot - space).abs();
    let drawn_dot = if is_separator_closer {
        separator_dot
    } else {
        dot
    };
    #[expect(clippy::float_cmp, reason = "the same count of pixels, or another one")]
    let each_by_itself = drawn_dot != space;
    Font {
        half: read(half),
        full: read(full),
        space,
        digit: read(digit),
        is_monospace,
        space_signs: SpaceSigns {
            dot: if is_separator_closer { 0x2E31 } else { 0xB7 },
            half_arrow: !breaks_monospace && half_arrow <= arrow,
            each_by_itself,
            space_width: (!is_monospace).then_some(space),
        },
        is_linux: platform == Platform::Linux,
    }
}
