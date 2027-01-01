//! How wide the characters of the font are. A port of `charWidthReader.js`.

use super::node::Node;
use crate::page::{Error, document};
use crate::view::pane::{Font, ROW_HEIGHT};
use crate::view::text::font::{Look, Platform, font_of, measured, with_fallback};

/// How often a character is repeated to be measured.
const REPEATED: usize = 256;

/// The font of the text, as the page names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::page) struct FontStyle {
    pub family: String,
    pub size: u32,
}

impl FontStyle {
    pub(in crate::page) fn new(family: &str, size: u32, platform: Platform) -> Self {
        Self {
            family: with_fallback(family, platform),
            size,
        }
    }

    /// `applyFontInfo`
    pub(in crate::page) fn apply(&self, node: &mut Node) {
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

    pub(in crate::page) fn measure(&self, platform: Platform) -> Result<Font, Error> {
        let mut container = Node::new("div", "")?;
        container.styles(&[
            ("position", "absolute"),
            ("top", "-50000px"),
            ("width", "50000px"),
        ]);
        let look = |name: &'static str, value: &str| -> Result<Node, Error> {
            let mut node = Node::new("div", "")?;
            self.apply(&mut node);
            node.style(name, value);
            container.add(&node)?;
            Ok(node)
        };
        let regular = look("font-weight", "normal")?;
        let bold = look("font-weight", "bold")?;
        let italic = look("font-style", "italic")?;
        let mut samples = Vec::new();
        for (character, look) in measured() {
            let node = match look {
                Look::Regular => &regular,
                Look::Italic => &italic,
                Look::Bold => &bold,
            };
            node.add(&Node::new("br", "")?)?;
            let span = Node::new("span", "")?;
            let shown = if character == ' ' {
                '\u{a0}'
            } else {
                character
            };
            let text: String = std::iter::repeat_n(shown, REPEATED).collect();
            span.element.set_text_content(Some(&text));
            node.add(&span)?;
            samples.push(span);
        }
        let body = document()?.body().ok_or(Error::Missing("body"))?;
        body.append_child(&container.element)?;
        let widths: Vec<f64> = samples
            .iter()
            .map(|span| f64::from(span.element.offset_width()) / 256.0)
            .collect();
        container.element.remove();
        Ok(font_of(&widths, platform))
    }
}
