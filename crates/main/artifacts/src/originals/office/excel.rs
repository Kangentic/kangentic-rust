//! An Excel workbook: its shown sheets, with the values Excel last worked out.

use std::collections::HashSet;

use kangentic_shared_types::Number;

use super::parts::{Parts, Relationships, part_text, required_part, unzip_parts};
use super::xml::{XmlEvent, walk, xml_events};
use super::{OfficeBlock, OfficeFileError, OfficeFormat, Run, Unit};
use crate::js::to_number;
use crate::originals::MAX_TABLE_ROWS;

const MAX_SHEETS: usize = 50;
const MAX_SHEET_COLUMNS: usize = 200;
const WORKBOOK: &str = "xl/workbook.xml";
/// Excel shows no more digits of a number than this.
const SHOWN_DIGITS: usize = 15;

/// The column a cell's name says, from 0: `AA10` is 26. `None` for a name with no letters.
#[must_use]
pub fn column_index(reference: &str) -> Option<usize> {
    let letters = reference.bytes().take_while(u8::is_ascii_alphabetic);
    letters
        .fold(0_usize, |index, letter| {
            let place = usize::from(letter.to_ascii_uppercase() - b'A') + 1;
            index.saturating_mul(26).saturating_add(place)
        })
        .checked_sub(1)
}

fn shared_strings(parts: &Parts) -> Vec<String> {
    let mut strings = Vec::new();
    let Some(text) = part_text(parts, "xl/sharedStrings.xml") else {
        return strings;
    };
    let mut current: Option<String> = None;
    let mut in_text = false;
    for event in walk(&text, &["rPh"]) {
        match event {
            XmlEvent::Open { name: "si", .. } => current = Some(String::new()),
            XmlEvent::Close { name: "si" } => strings.push(current.take().unwrap_or_default()),
            XmlEvent::Open { name: "t", .. } => in_text = true,
            XmlEvent::Close { name: "t" } => in_text = false,
            XmlEvent::Text(text) if in_text => {
                if let Some(current) = &mut current {
                    current.push_str(&text);
                }
            }
            _ => {}
        }
    }
    strings
}

/// `Number(value.toPrecision(15))`: a half goes away from zero, where Rust takes the even digit.
fn to_shown_digits(value: f64) -> f64 {
    // Far more digits than the ones that decide, so what is cut off here is no half.
    let exact = format!("{:.60e}", value.abs());
    let Some((digits, exponent)) = exact.split_once('e') else {
        return value;
    };
    let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
    let (kept, rest) = digits.split_at(SHOWN_DIGITS);
    let rounds_up = rest.starts_with(|digit| digit >= '5');
    let (Ok(kept), Ok(exponent)) = (kept.parse::<u64>(), exponent.parse::<i32>()) else {
        return value;
    };
    let kept = kept + u64::from(rounds_up);
    let last_place = exponent - 14;
    format!("{kept}e{last_place}")
        .parse::<f64>()
        .map_or(value, |rounded| rounded.copysign(value))
}

fn excel_number(raw: &str) -> String {
    if raw.bytes().filter(u8::is_ascii_digit).count() <= SHOWN_DIGITS {
        return raw.to_owned();
    }
    match to_number(raw) {
        Some(number) if number.is_finite() => Number::new(to_shown_digits(number)).to_string(),
        _ => raw.to_owned(),
    }
}

/// The shared string a cell names.
fn shared_string<'strings>(strings: &'strings [String], raw: &str) -> &'strings str {
    let index = Number::new(to_number(raw).unwrap_or(f64::NAN)).as_i64();
    let index = index.and_then(|index| usize::try_from(index).ok());
    index
        .and_then(|index| strings.get(index))
        .map_or("", String::as_str)
}

struct SheetTable {
    rows: Vec<Vec<String>>,
    cut: bool,
}

fn sheet_table(xml: &str, strings: &[String]) -> SheetTable {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Option<Vec<String>> = None;
    let mut column = None;
    let mut cell_type = String::new();
    let mut value = String::new();
    let mut in_value = false;
    let mut next_column = 0;
    let mut cut = false;
    for event in walk(xml, &["rPh", "f", "extLst"]) {
        match event {
            XmlEvent::Text(text) if in_value => value.push_str(&text),
            XmlEvent::Open { name: "row", .. } => {
                row = Some(Vec::new());
                next_column = 0;
            }
            XmlEvent::Close { name: "row" } => {
                if let Some(row) = row.take()
                    && row.iter().any(|cell| !cell.is_empty())
                {
                    if rows.len() >= MAX_TABLE_ROWS {
                        cut = true;
                        break;
                    }
                    rows.push(row);
                }
            }
            XmlEvent::Open {
                name: "c",
                attributes,
            } => {
                let reference = attributes
                    .any("r")
                    .filter(|reference| !reference.is_empty());
                column = reference.map_or(Some(next_column), column_index);
                cell_type = attributes.any("t").unwrap_or_default().to_owned();
                value.clear();
            }
            XmlEvent::Close { name: "c" } => {
                if let Some(row) = &mut row
                    && let Some(column) = column.filter(|column| *column < MAX_SHEET_COLUMNS)
                {
                    let shown = match (cell_type.as_str(), value.as_str()) {
                        ("s", raw) => shared_string(strings, raw).to_owned(),
                        ("b", "1") => "TRUE".to_owned(),
                        ("b", "0") => "FALSE".to_owned(),
                        ("" | "n", raw) => excel_number(raw),
                        (_, raw) => raw.to_owned(),
                    };
                    if row.len() <= column {
                        row.resize(column + 1, String::new());
                    }
                    row[column] = shown;
                    next_column = column + 1;
                }
            }
            XmlEvent::Open {
                name: "v" | "t", ..
            } => in_value = true,
            XmlEvent::Close { name: "v" | "t" } => in_value = false,
            _ => {}
        }
    }
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    SheetTable { rows, cut }
}

struct Sheet {
    name: String,
    part: String,
}

struct ShownSheets {
    sheets: Vec<Sheet>,
    total: usize,
}

/// The sheets that are not hidden, in the workbook's order.
fn shown_sheets(parts: &Parts) -> Result<ShownSheets, OfficeFileError> {
    let workbook = required_part(parts, WORKBOOK)?;
    let links = Relationships::of(parts, WORKBOOK);
    let mut sheets = Vec::new();
    for event in xml_events(&workbook) {
        let XmlEvent::Open {
            name: "sheet",
            attributes,
        } = event
        else {
            continue;
        };
        if matches!(attributes.any("state"), Some("hidden" | "veryHidden")) {
            continue;
        }
        if let Some(part) = links.part(attributes.prefixed("id")) {
            sheets.push(Sheet {
                name: attributes.any("name").unwrap_or_default().to_owned(),
                part: part.to_owned(),
            });
        }
    }
    let total = sheets.len();
    if total == 0 {
        return Err(OfficeFileError::NoSheets);
    }
    sheets.truncate(MAX_SHEETS);
    Ok(ShownSheets { sheets, total })
}

pub(super) fn excel_blocks(parts: &Parts) -> Result<Vec<OfficeBlock>, OfficeFileError> {
    let ShownSheets { sheets, total } = shown_sheets(parts)?;
    let strings = shared_strings(parts);
    let mut blocks = Vec::new();
    let shown = sheets.len();
    for sheet in sheets {
        let Some(xml) = part_text(parts, &sheet.part) else {
            continue;
        };
        let SheetTable { rows, cut } = sheet_table(&xml, &strings);
        blocks.push(OfficeBlock::Heading {
            level: 2,
            runs: vec![Run::plain(sheet.name)],
        });
        if !rows.is_empty() {
            blocks.push(OfficeBlock::Table {
                rows,
                header_row: false,
                cut_at: cut.then_some(MAX_TABLE_ROWS),
            });
        }
    }
    if total > shown {
        blocks.push(OfficeBlock::More {
            unit: Unit::Sheets,
            shown,
            total,
        });
    }
    Ok(blocks)
}

/// The workbook first, so that a sheet no page shows is never unpacked.
pub(super) fn excel_parts(bytes: &[u8]) -> Result<Parts, OfficeFileError> {
    let workbook = unzip_parts(OfficeFormat::Xlsx, bytes, |name| {
        matches!(name, WORKBOOK | "xl/_rels/workbook.xml.rels")
    })?;
    let ShownSheets { sheets, .. } = shown_sheets(&workbook)?;
    let shown: HashSet<String> = sheets.into_iter().map(|sheet| sheet.part).collect();
    unzip_parts(OfficeFormat::Xlsx, bytes, |name| {
        !name.starts_with("xl/worksheets/") || shown.contains(name)
    })
}
