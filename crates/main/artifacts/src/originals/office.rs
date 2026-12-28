//! Word, Excel and PowerPoint files, read into blocks: a page for the person and a Markdown copy for an agent.

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_types::Number;
use serde::Serialize;
use thiserror::Error;

mod excel;
mod parts;
mod slides;
mod word;
mod write;
pub mod xml;

use parts::{PictureBudget, unzip_parts};

pub use excel::column_index;
pub use write::{office_html, office_markdown};

/// Where a page's pictures go, beside it.
pub const PICTURES_FOLDER: &str = "pictures";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeFormat {
    Docx,
    Xlsx,
    Pptx,
}

impl OfficeFormat {
    /// `OFFICE_EXTENSIONS[extension]`, for an extension with its dot, in lower case.
    #[must_use]
    pub fn of_extension(extension: &str) -> Option<Self> {
        Some(match extension {
            ".docx" | ".docm" | ".dotx" => Self::Docx,
            ".xlsx" | ".xlsm" | ".xltx" => Self::Xlsx,
            ".pptx" | ".pptm" | ".potx" => Self::Pptx,
            _ => return None,
        })
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
        }
    }
}

/// The file is not what its extension says, or holds nothing to show.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OfficeFileError {
    #[error("not a zip")]
    NotAZip,
    #[error("missing {0}")]
    Missing(&'static str),
    #[error("no sheets")]
    NoSheets,
    #[error("no slides")]
    NoSlides,
}

/// Text in one style.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub href: Option<String>,
}

impl Run {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// How deep in a list a paragraph is, from 0. Word can write a level that is not whole, and it is kept.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ListItem {
    pub ordered: bool,
    pub level: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Sheets,
    Slides,
}

/// A piece of a document, in reading order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum OfficeBlock {
    Heading {
        level: usize,
        runs: Vec<Run>,
    },
    Paragraph {
        runs: Vec<Run>,
        list: Option<ListItem>,
    },
    Table {
        rows: Vec<Vec<String>>,
        header_row: bool,
        /// How many rows are shown of a table that is longer.
        cut_at: Option<usize>,
    },
    Picture {
        source: String,
    },
    Notes {
        text: String,
    },
    /// Sheets or slides that were left out.
    More {
        unit: Unit,
        shown: usize,
        total: usize,
    },
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficePicture {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// What a page is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct OfficeDocument {
    pub blocks: Vec<OfficeBlock>,
    pub pictures: Vec<OfficePicture>,
}

/// Reads the file.
///
/// # Errors
/// When it is no zip, or has no document in it.
pub fn office_blocks(
    format: OfficeFormat,
    bytes: &[u8],
) -> Result<OfficeDocument, OfficeFileError> {
    let parts = match format {
        OfficeFormat::Xlsx => excel::excel_parts(bytes)?,
        OfficeFormat::Docx | OfficeFormat::Pptx => unzip_parts(format, bytes, |_| true)?,
    };
    let mut pictures = PictureBudget::new(&parts);
    let blocks = match format {
        OfficeFormat::Docx => word::word_blocks(&parts, &mut pictures)?,
        OfficeFormat::Xlsx => excel::excel_blocks(&parts)?,
        OfficeFormat::Pptx => slides::power_point_blocks(&parts, &mut pictures)?,
    };
    Ok(OfficeDocument {
        blocks,
        pictures: pictures.into_pictures(),
    })
}

fn runs_text(runs: &[Run]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

/// Runs in the same style become one.
fn merged_runs(runs: Vec<Run>) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        match merged.last_mut() {
            Some(last)
                if last.bold == run.bold && last.italic == run.italic && last.href == run.href =>
            {
                last.text.push_str(&run.text);
            }
            _ => merged.push(run),
        }
    }
    merged
}

/// An address a page may link to.
fn safe_href(href: &str) -> Option<&str> {
    static SAFE: std::sync::LazyLock<JsRegex> =
        std::sync::LazyLock::new(|| JsRegex::new("^(https?:|mailto:)", "i"));
    SAFE.is_match(href).then_some(href)
}

/// A list level as written, held to the nine Word has.
fn list_level(written: Option<&str>) -> Number {
    let level = crate::js::to_number(written.unwrap_or("0")).unwrap_or(0.0);
    // `+ 0.0` makes a -0 a 0.
    Number::new(level.clamp(0.0, 8.0) + 0.0)
}
