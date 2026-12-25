//! The styles and the font of signs, once for each page.

use std::sync::LazyLock;

use js_sys::Uint8Array;
use serde::Deserialize;
use web_sys::{Document, FontFace};

use super::{Error, document};
use crate::tokens::Theme;
use crate::view::overlays::RulerColor;

const SHARED: &str = "kangentic-diff-editor-styles";
const THEMED: &str = "kangentic-diff-editor-theme";
const SWATCHES: &str = "kangentic-diff-editor-swatches";
const SIGNS: &[u8] = include_bytes!("codicon.ttf");

#[derive(Deserialize)]
struct Recorded<Output> {
    cases: Vec<Case<Output>>,
}

#[derive(Deserialize)]
struct Case<Output> {
    output: Output,
}

/// The answers of a recording. The first is for the light theme where there are two.
fn recorded<Output: for<'json> Deserialize<'json>>(text: &str) -> Vec<Output> {
    serde_json::from_str::<Recorded<Output>>(text)
        .map(|recorded| recorded.cases.into_iter().map(|case| case.output).collect())
        .unwrap_or_default()
}

/// The colors that go on a canvas or into an image.
#[derive(Clone, Debug, Default, Deserialize)]
pub(super) struct Colors {
    #[serde(rename = "editorWhitespace.foreground")]
    pub space: String,
    #[serde(rename = "editorOverviewRuler.border")]
    pub ruler_border: String,
    #[serde(rename = "editorCursor.foreground")]
    pub cursor: String,
    #[serde(rename = "editorOverviewRuler.bracketMatchForeground")]
    pub bracket: String,
    #[serde(rename = "editorOverviewRuler.findMatchForeground")]
    pub found: String,
    #[serde(rename = "editorOverviewRuler.selectionHighlightForeground")]
    pub same: String,
    #[serde(rename = "editorOverviewRuler.wordHighlightTextForeground")]
    pub word: String,
    #[serde(rename = "editorUnicodeHighlight.border")]
    pub unusual: String,
    #[serde(rename = "diffEditor.insertedTextBackground")]
    pub inserted: String,
    #[serde(rename = "diffEditor.removedTextBackground")]
    pub removed: String,
}

impl Colors {
    pub(super) fn ruler(&self, color: RulerColor) -> &str {
        match color {
            RulerColor::Bracket => &self.bracket,
            RulerColor::Found => &self.found,
            RulerColor::Same => &self.same,
            RulerColor::Word => &self.word,
            RulerColor::Unusual => &self.unusual,
        }
    }
}

static COLORS: LazyLock<Vec<Colors>> =
    LazyLock::new(|| recorded(include_str!("../../fixtures/theme-colors.json")));

fn index(theme: Theme) -> usize {
    match theme {
        Theme::Light => 0,
        Theme::Dark => 1,
    }
}

pub(super) fn colors(theme: Theme) -> Colors {
    COLORS.get(index(theme)).cloned().unwrap_or_default()
}

fn set(document: &Document, id: &str, text: &str) -> Result<(), Error> {
    let style = match document.get_element_by_id(id) {
        Some(style) => style,
        None => {
            let style = document.create_element("style")?;
            style.set_id(id);
            document
                .head()
                .ok_or(Error::Missing("head"))?
                .append_child(&style)?;
            style
        }
    };
    if style.text_content().as_deref() != Some(text) {
        style.set_text_content(Some(text));
    }
    Ok(())
}

/// The class that has a color behind it. Each color that was ever shown keeps its rule.
pub(super) fn swatch(color: &str) -> Result<String, Error> {
    let digits = color.trim_start_matches("rgba(").trim_end_matches(')');
    let class = format!("swatch-{}", digits.replace(", ", "-").replace('.', "_"));
    let document = document()?;
    let old = document.get_element_by_id(SWATCHES);
    let old = old.and_then(|style| style.text_content()).unwrap_or_default();
    let rule = format!(".monaco-editor .{class} {{ background-color: {color}; }}\n");
    if !old.contains(&rule) {
        set(&document, SWATCHES, &(old + &rule))?;
    }
    Ok(class)
}

/// Puts the styles in the page, where they stay. Monaco has one theme at a time for the whole page.
pub(super) fn install(document: &Document, theme: Theme) -> Result<(), Error> {
    if document.get_element_by_id(SHARED).is_none() {
        let rules: Vec<Vec<String>> = recorded(include_str!("../../fixtures/styles.json"));
        set(document, SHARED, &rules.concat().join("\n"))?;
        let font = FontFace::new_with_array_buffer("codicon", &Uint8Array::from(SIGNS).buffer())?;
        document.fonts().add(&font)?;
        // Signs drawn before it is ready are drawn again by the browser.
        let _ = font.load()?;
    }
    let rules: Vec<Vec<String>> = recorded(include_str!("../../fixtures/theme-styles.json"));
    let rules = rules.get(index(theme)).map(|rules| rules.join("\n"));
    let rules = format!("{}\n{}", rules.unwrap_or_default(), theme.style_sheet());
    set(document, THEMED, &rules)
}
