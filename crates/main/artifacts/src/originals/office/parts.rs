//! What is read out of an Office file's zip: the XML parts and pictures its page needs, within limits.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::LazyLock;

use flate2::read::DeflateDecoder;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use zip::{CompressionMethod, ZipArchive};

use super::xml::{XmlEvent, xml_events};
use super::{OfficeFileError, OfficeFormat, OfficePicture, PICTURES_FOLDER};

const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 192 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_IMAGES_TOTAL_BYTES: usize = 24 * 1024 * 1024;
const MAX_PICTURES: usize = 200;
/// No deflated data grows by more than this. An entry that says so is a broken one.
const MAX_GROWTH: u64 = 1032;
/// The flag of an entry whose name is UTF-8. Any other name is read a byte to a character.
const NAME_IS_UTF8: u16 = 0x0800;

/// The names in a zip are POSIX paths on every system.
const ZIP_PATHS: Platform = Platform::Linux;

pub(super) type Parts = HashMap<String, Vec<u8>>;

fn is_picture(name: &str) -> bool {
    matches!(
        ZIP_PATHS.extname(name).to_lowercase().as_str(),
        ".png" | ".jpg" | ".jpeg" | ".gif" | ".bmp" | ".webp" | ".svg"
    )
}

/// How large a part may be, or `None` for one no page needs.
fn part_limit(format: OfficeFormat, name: &str) -> Option<u64> {
    static WORD: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^word\/(document\.xml|styles\.xml|numbering\.xml|_rels\/document\.xml\.rels)$",
            "",
        )
    });
    static EXCEL: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^xl\/(workbook\.xml|sharedStrings\.xml|_rels\/workbook\.xml\.rels|worksheets\/[^/]+\.xml)$",
            "",
        )
    });
    static POWER_POINT: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^ppt\/(presentation\.xml|_rels\/presentation\.xml\.rels|(slides|notesSlides)\/([^/]+\.xml|_rels\/[^/]+\.rels))$",
            "",
        )
    });
    let (folder, parts) = match format {
        OfficeFormat::Docx => ("word/", &WORD),
        OfficeFormat::Xlsx => ("xl/", &EXCEL),
        OfficeFormat::Pptx => ("ppt/", &POWER_POINT),
    };
    if name.strip_prefix(folder)?.starts_with("media/") {
        return is_picture(name).then_some(MAX_IMAGE_BYTES);
    }
    parts.is_match(name).then_some(MAX_PART_BYTES)
}

/// The parts of the file that its page needs and `named` takes. One over a limit is left out.
///
/// A part's checksum is not looked at, as the original's reader does not.
pub(super) fn unzip_parts(
    format: OfficeFormat,
    bytes: &[u8],
    named: impl Fn(&str) -> bool,
) -> Result<Parts, OfficeFileError> {
    let not_a_zip = |_| OfficeFileError::NotAZip;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(not_a_zip)?;
    // This library finds a zip behind other bytes too. The original's does not.
    if archive.offset() != 0 {
        return Err(OfficeFileError::NotAZip);
    }
    let mut parts = Parts::new();
    let mut total = 0;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(not_a_zip)?;
        let (size, packed_size) = (entry.size(), entry.compressed_size());
        let is_deflated = match entry.compression() {
            CompressionMethod::Stored => Some(false),
            CompressionMethod::Deflated => Some(true),
            _ => None,
        };
        let end = entry
            .data_start()
            .and_then(|start| start.checked_add(packed_size));
        let is_inside = end.is_some_and(|end| end <= bytes.len() as u64);
        if !is_inside
            || (is_deflated == Some(true) && size > packed_size.saturating_mul(MAX_GROWTH))
        {
            return Err(OfficeFileError::NotAZip);
        }
        let name = if entry.flags().as_u16() & NAME_IS_UTF8 != 0 {
            String::from_utf8_lossy(entry.name_raw()).into_owned()
        } else {
            entry.name_raw().iter().copied().map(char::from).collect()
        };
        let Some(limit) = part_limit(format, &name) else {
            continue;
        };
        if !named(&name) || size > limit || total + size > MAX_TOTAL_BYTES {
            continue;
        }
        total += size;
        let mut content = Vec::new();
        // Data that ends before the size it was given is kept as it is, and data past it is not read.
        let read = match is_deflated {
            Some(true) => DeflateDecoder::new(entry)
                .take(size)
                .read_to_end(&mut content),
            Some(false) => entry.take(packed_size).read_to_end(&mut content),
            None => return Err(OfficeFileError::NotAZip),
        };
        read.map_err(|_| OfficeFileError::NotAZip)?;
        parts.insert(name, content);
    }
    Ok(parts)
}

pub(super) fn part_text<'parts>(parts: &'parts Parts, name: &str) -> Option<Cow<'parts, str>> {
    let bytes = parts.get(name)?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    Some(String::from_utf8_lossy(bytes))
}

pub(super) fn required_part<'parts>(
    parts: &'parts Parts,
    name: &'static str,
) -> Result<Cow<'parts, str>, OfficeFileError> {
    part_text(parts, name).ok_or(OfficeFileError::Missing(name))
}

/// What an id in a part points at: another part, or an address outside the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Relationship {
    pub target: String,
    pub external: bool,
    pub kind: String,
}

#[derive(Debug, Default)]
pub(super) struct Relationships(IndexMap<String, Relationship>);

impl Relationships {
    /// The ones beside a part.
    pub fn of(parts: &Parts, part: &str) -> Self {
        let folder = ZIP_PATHS.dirname(part);
        let Some(text) = part_text(
            parts,
            &format!("{folder}/_rels/{}.rels", ZIP_PATHS.basename(part)),
        ) else {
            return Self::default();
        };
        let mut found = IndexMap::new();
        for event in xml_events(&text) {
            let XmlEvent::Open {
                name: "Relationship",
                attributes,
            } = event
            else {
                continue;
            };
            let written = |name| attributes.exact(name).filter(|value| !value.is_empty());
            let (Some(id), Some(target)) = (written("Id"), written("Target")) else {
                continue;
            };
            let external = attributes.exact("TargetMode") == Some("External");
            let target = match target.strip_prefix('/') {
                _ if external => target.to_owned(),
                Some(from_root) => from_root.to_owned(),
                None => ZIP_PATHS.join(&[&folder, target]),
            };
            let kind = attributes.exact("Type").unwrap_or_default().to_owned();
            found.insert(
                id.to_owned(),
                Relationship {
                    target,
                    external,
                    kind,
                },
            );
        }
        Self(found)
    }

    pub fn get(&self, id: Option<&str>) -> Option<&Relationship> {
        self.0.get(id.unwrap_or_default())
    }

    /// The part inside the file an id points at.
    pub fn part(&self, id: Option<&str>) -> Option<&str> {
        let relation = self.get(id).filter(|relation| !relation.external)?;
        Some(&relation.target)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Relationship> {
        self.0.values()
    }
}

/// The pictures a page keeps, each once, until they are too many or too large together.
pub(super) struct PictureBudget<'parts> {
    parts: &'parts Parts,
    spent: usize,
    kept: IndexMap<String, OfficePicture>,
}

impl<'parts> PictureBudget<'parts> {
    pub fn new(parts: &'parts Parts) -> Self {
        Self {
            parts,
            spent: 0,
            kept: IndexMap::new(),
        }
    }

    /// The path the page shows the picture at, or `None` when it is left out.
    pub fn keep(&mut self, zip_name: &str) -> Option<String> {
        if let Some(already) = self.kept.get(zip_name) {
            return Some(already.path.clone());
        }
        let bytes = self.parts.get(zip_name).filter(|_| is_picture(zip_name))?;
        if self.kept.len() >= MAX_PICTURES || self.spent + bytes.len() > MAX_IMAGES_TOTAL_BYTES {
            return None;
        }
        let plain = crate::js::replace_units(ZIP_PATHS.basename(zip_name), |character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        });
        let base = match plain.trim_start_matches('.') {
            "" => "picture",
            base => base,
        };
        let path = format!("{PICTURES_FOLDER}/{}-{base}", self.kept.len() + 1);
        self.spent += bytes.len();
        self.kept.insert(
            zip_name.to_owned(),
            OfficePicture {
                path: path.clone(),
                bytes: bytes.clone(),
            },
        );
        Some(path)
    }

    pub fn into_pictures(self) -> Vec<OfficePicture> {
        self.kept.into_values().collect()
    }
}
