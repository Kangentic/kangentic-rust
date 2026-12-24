//! An open page as one file that needs nothing else: its markup as it stands, its styles, and its pictures and
//! fonts.

use kangentic_shared_types::Number;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::error::{Result, failed};
use crate::live_page::{PageFiles, PageFrame};

mod files;
mod written;

pub use files::{import_conditions, without_unused_font_slices};
pub use written::{inline_files, kit_from_page, one_rule_per_line};

/// How many parts of a page one capture keeps as files.
pub const MAX_KIT_FRAGMENTS: usize = 20;

/// The page runs it, so it stays JavaScript. The marks in it are where [`filled_script`] puts more.
const SERIALIZE_PAGE: &str = include_str!("scripts/serialize-page.js").trim_ascii_end();

#[derive(Default)]
struct ScriptParts<'script> {
    clean_copy: &'script str,
    mark: &'script str,
    strip: &'script str,
    collect: &'script str,
    result: &'script str,
}

/// `serializePageScript(cleanCopy, kit)`. The mark comes last, because it holds text from outside.
fn filled_script(parts: &ScriptParts<'_>) -> String {
    SERIALIZE_PAGE
        .replacen("/*clean-copy*/", parts.clean_copy, 1)
        .replacen("/*strip*/", parts.strip, 1)
        .replacen("/*collect*/", parts.collect, 1)
        .replacen("/*result*/", parts.result, 1)
        .replacen("/*mark*/", parts.mark, 1)
}

/// The script that hands over a page. `clean_copy` runs on the copy: `clone` is its root, and `inCopy` finds in
/// it.
#[must_use]
pub fn serialize_page_script(clean_copy: &str) -> String {
    filled_script(&ScriptParts {
        clean_copy,
        ..ScriptParts::default()
    })
}

/// The script that hands over a page with the first element each selector finds, for a design kit.
#[must_use]
pub fn serialize_kit_script(selectors: &[String]) -> String {
    let picks = &selectors[..selectors.len().min(MAX_KIT_FRAGMENTS)];
    let picks = Value::from(picks).to_string();
    let mark = include_str!("scripts/kit-mark.js")
        .trim_ascii_end()
        .replacen("/*selectors*/", &picks, 1);
    filled_script(&ScriptParts {
        clean_copy: "",
        mark: &mark,
        strip: include_str!("scripts/kit-strip.js").trim_ascii_end(),
        collect: include_str!("scripts/kit-collect.js").trim_ascii_end(),
        result: ", fragments",
    })
}

/// A stylesheet of a page, or one it imports.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SerializedStyle {
    /// `None` for a sheet of another site, whose rules the page may not read.
    #[serde(deserialize_with = "present")]
    pub css: Option<String>,
    /// Where its addresses count from, which for a sheet of another site is where it is.
    pub base: String,
    /// The blocks its rules are in, outermost first.
    pub conditions: Vec<String>,
    /// 0 for the page, and more for each shadow root in it.
    pub root: f64,
}

/// What [`serialize_page_script`] answers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerializedPage {
    /// The markup, with a token in the place of each picture and style.
    pub html: String,
    pub images: Vec<String>,
    pub styles: Vec<SerializedStyle>,
    pub attribute_styles: Vec<String>,
    pub base: String,
    /// What the page loaded, or `None` when it cannot tell.
    #[serde(deserialize_with = "present")]
    pub loaded: Option<Vec<String>>,
    /// The `unicode-range` of each font face that was loaded.
    pub font_ranges: Vec<String>,
    pub title: String,
    pub width: Number,
    #[serde(default, deserialize_with = "not_null")]
    pub fragments: Option<Vec<Option<String>>>,
}

/// A field that may be `null`, and may not be missing.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(from)
}

/// A field that may be missing, and may not be `null`.
fn not_null<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

impl SerializedPage {
    /// `isSerializedPage(value)`: the page, when it is one.
    #[must_use]
    pub fn read(value: Value) -> Option<Self> {
        // An object of Rust also reads from a list.
        value.is_object().then(|| serde_json::from_value(value).ok())?
    }
}

/// A page as one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPage {
    pub title: String,
    pub html: String,
}

/// `savedFrame(session, frame, cleanCopy)`
///
/// # Errors
/// When the frame does not answer, or not with a page.
pub async fn saved_frame(
    files: &dyn PageFiles,
    frame: &dyn PageFrame,
    clean_copy: &str,
) -> Result<SavedPage> {
    let answer = frame.evaluate(&serialize_page_script(clean_copy)).await?;
    let page = SerializedPage::read(answer);
    let page = page.ok_or_else(|| failed("The page serializer returned no page"))?;
    let html = inline_files(files, &page).await;
    Ok(SavedPage {
        title: page.title,
        html,
    })
}
