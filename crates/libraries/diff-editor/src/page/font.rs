//! How wide the characters of the font are. A port of `fontMeasurements.js` and `charWidthReader.js`.

use super::node::Node;
use super::{Error, document, window};
use crate::view::line::SpaceSigns;
use crate::view::pane::{Font, ROW_HEIGHT};

/// How often a character is repeated to be measured.
const REPEATED: usize = 256;
const MONOSPACE_SAMPLES: &str = "|/-_ilm%";

/// The font of the text, as the page names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FontStyle {
    pub family: String,
    pub size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Platform {
    Windows,
    Mac,
    Linux,
}

impl Platform {
    pub(super) fn here() -> Self {
        let agent = window().and_then(|window| Ok(window.navigator().user_agent()?));
        match agent {
            Ok(agent) if agent.contains("Macintosh") => Self::Mac,
            Ok(agent) if agent.contains("Linux") => Self::Linux,
            _ => Self::Windows,
        }
    }

    fn default_font(self) -> &'static str {
        match self {
            Self::Windows => "Consolas, 'Courier New', monospace",
            Self::Mac => "Menlo, Monaco, 'Courier New', monospace",
            Self::Linux => "'Droid Sans Mono', 'monospace', monospace",
        }
    }
}

impl FontStyle {
    /// `fallback` stands behind the wanted fonts: `getMassagedFontFamily`.
    pub(super) fn new(family: &str, size: u32, platform: Platform) -> Self {
        Self {
            family: format!("{family}, {}", platform.default_font()),
            size,
        }
    }

    /// `applyFontInfo`
    pub(super) fn apply(&self, node: &mut Node) {
        node.styles(&[
            ("font-family", &self.family),
            ("font-weight", "normal"),
            ("font-size", &format!("{}px", self.size)),
            ("font-feature-settings", "\"liga\" 0, \"calt\" 0"),
            ("font-variation-settings", "normal"),
            ("line-height", &format!("{ROW_HEIGHT}px")),
            ("letter-spacing", "0px"),
        ]);
    }

    pub(super) fn measure(&self, platform: Platform) -> Result<Font, Error> {
        let mut container = Node::new("div", "")?;
        container.styles(&[
            ("position", "absolute"),
            ("top", "-50000px"),
            ("width", "50000px"),
        ]);
        let mut looks = Vec::new();
        for look in [
            ("font-weight", "normal"),
            ("font-style", "italic"),
            ("font-weight", "bold"),
        ] {
            let mut node = Node::new("div", "")?;
            self.apply(&mut node);
            node.style(look.0, look.1);
            container.add(&node)?;
            looks.push(node);
        }
        let mut samples = Vec::new();
        let mut sample = |look: &Node, character: char| -> Result<(), Error> {
            look.add(&Node::new("br", "")?)?;
            let span = Node::new("span", "")?;
            let shown = if character == ' ' {
                '\u{a0}'
            } else {
                character
            };
            let text: String = std::iter::repeat_n(shown, REPEATED).collect();
            span.element.set_text_content(Some(&text));
            look.add(&span)?;
            samples.push(span);
            Ok(())
        };
        let regular = "n\u{ff4d} 0123456789\u{2192}\u{ffeb}\u{b7}\u{2e31}";
        for character in regular.chars() {
            sample(&looks[0], character)?;
        }
        for character in MONOSPACE_SAMPLES.chars() {
            for look in &looks {
                sample(look, character)?;
            }
        }
        let body = document()?.body().ok_or(Error::Missing("body"))?;
        body.append_child(&container.element)?;
        let widths: Vec<f64> = samples
            .iter()
            .map(|span| f64::from(span.element.offset_width()) / 256.0)
            .collect();
        container.element.remove();
        Ok(font(&widths, platform))
    }
}

/// The widths are in the order they were asked for in above.
fn font(widths: &[f64], platform: Platform) -> Font {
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
    let is_read = [half, full, space, digit].iter().all(|width| *width > 2.0);
    let read = |width: f64| if is_read { width } else { width.max(5.0) };
    let is_separator_closer = (separator_dot - space).abs() < (dot - space).abs();
    Font {
        half: read(half),
        full: read(full),
        space: read(space),
        digit: read(digit),
        is_monospace,
        space_signs: SpaceSigns {
            dot: if is_separator_closer { 0x2E31 } else { 0xB7 },
            half_arrow: !breaks_monospace && half_arrow <= arrow,
            each_by_itself: !is_monospace,
        },
        is_linux: platform == Platform::Linux,
    }
}
