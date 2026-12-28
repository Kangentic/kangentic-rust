//! A Word document.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::Number;

use super::parts::{Parts, PictureBudget, Relationships, part_text, required_part};
use super::xml::{Attributes, XmlEvent, walk, xml_events};
use super::{
    ListItem, OfficeBlock, OfficeFileError, Run, list_level, merged_runs, runs_text, safe_href,
};

const DOCUMENT: &str = "word/document.xml";
const STYLES: &str = "word/styles.xml";

/// Deleted text, field codes, the older copy of a drawing, and how a style was before a change.
const SKIPPED: &[&str] = &[
    "del",
    "delText",
    "moveFrom",
    "instrText",
    "Fallback",
    "rPrChange",
    "pPrChange",
];

/// `<w:b/>` is on, and so is one with any value but these.
fn toggle_on(attributes: &Attributes<'_>) -> bool {
    attributes.any("val").is_none_or(|value| {
        !matches!(
            value.to_lowercase().as_str(),
            "0" | "false" | "off" | "none"
        )
    })
}

fn heading_level(style_name: &str) -> Option<usize> {
    static HEADING: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^heading\s*([1-9])$", ""));
    let name = trim(style_name).to_lowercase();
    if let Some(level) = HEADING.group(&name, 1) {
        return level.parse().ok();
    }
    match name.as_str() {
        "title" => Some(1),
        "subtitle" => Some(2),
        _ => None,
    }
}

/// The heading level each style stands for, by the style's id. Only its name says so in a localized document.
fn heading_levels(parts: &Parts) -> HashMap<String, usize> {
    let mut levels = HashMap::new();
    let Some(text) = part_text(parts, STYLES) else {
        return levels;
    };
    let mut style_id: Option<String> = None;
    for event in xml_events(&text) {
        match event {
            XmlEvent::Open {
                name: "style",
                attributes,
            } => style_id = attributes.any("styleId").map(str::to_owned),
            XmlEvent::Close { name: "style" } => style_id = None,
            XmlEvent::Open {
                name: "name",
                attributes,
            } => {
                if let Some(style_id) = &style_id
                    && let Some(level) = heading_level(attributes.any("val").unwrap_or_default())
                {
                    levels.insert(style_id.clone(), level);
                }
            }
            _ => {}
        }
    }
    levels
}

#[derive(Debug, Clone)]
struct StyleList {
    num_id: String,
    level: Number,
}

#[derive(Debug, Default)]
struct Style {
    based_on: Option<String>,
    num_id: Option<String>,
    level: Option<Number>,
}

/// The list each style puts a paragraph in, its own or that of the style it is based on.
fn style_lists(parts: &Parts) -> HashMap<String, StyleList> {
    let Some(text) = part_text(parts, STYLES) else {
        return HashMap::new();
    };
    let mut styles: HashMap<String, Style> = HashMap::new();
    // The style being read. One with no id is read too, and goes nowhere.
    let mut current: Option<(Option<String>, Style)> = None;
    for event in walk(&text, SKIPPED) {
        let (name, attributes) = match event {
            XmlEvent::Close { name: "style" } => {
                keep_style(&mut styles, current.take());
                continue;
            }
            XmlEvent::Open { name, attributes } => (name, attributes),
            _ => continue,
        };
        let value = attributes.any("val");
        if name == "style" {
            let style_id = attributes.any("styleId").map(str::to_owned);
            keep_style(&mut styles, current.replace((style_id, Style::default())));
        } else if let Some((_, style)) = &mut current {
            match name {
                "basedOn" => style.based_on = value.map(str::to_owned),
                "numId" => style.num_id = value.map(str::to_owned),
                "ilvl" => style.level = Some(list_level(value)),
                _ => {}
            }
        }
    }
    keep_style(&mut styles, current);

    let mut lists = HashMap::new();
    for style_id in styles.keys() {
        let mut seen = HashSet::new();
        let mut current = Some(style_id);
        while let Some(id) = current
            && seen.insert(id)
        {
            let ancestor = styles.get(id);
            if let Some(Style {
                num_id: Some(num_id),
                level,
                ..
            }) = ancestor
            {
                let list = StyleList {
                    num_id: num_id.clone(),
                    level: level.unwrap_or(Number::ZERO),
                };
                lists.insert(style_id.clone(), list);
                break;
            }
            current = ancestor.and_then(|ancestor| ancestor.based_on.as_ref());
        }
    }
    lists
}

fn keep_style(styles: &mut HashMap<String, Style>, read: Option<(Option<String>, Style)>) {
    if let Some((Some(style_id), style)) = read {
        styles.insert(style_id, style);
    }
}

/// Which lists have numbers, from the document's own list styles.
#[derive(Debug, Default)]
struct Numbering {
    /// The format of each level.
    formats: HashMap<String, Vec<(f64, String)>>,
    abstract_of: HashMap<String, String>,
}

impl Numbering {
    fn read(parts: &Parts) -> Self {
        let mut numbering = Self::default();
        let Some(text) = part_text(parts, "word/numbering.xml") else {
            return numbering;
        };
        let mut abstract_id: Option<String> = None;
        let mut level = -1.0;
        let mut num_id: Option<String> = None;
        for event in xml_events(&text) {
            match event {
                XmlEvent::Open { name, attributes } => match name {
                    "abstractNum" => {
                        abstract_id = attributes.any("abstractNumId").map(str::to_owned);
                        if let Some(id) = &abstract_id {
                            numbering.formats.insert(id.clone(), Vec::new());
                        }
                    }
                    "lvl" if abstract_id.is_some() => {
                        level = attributes
                            .any("ilvl")
                            .map_or(Some(-1.0), crate::js::to_number)
                            .unwrap_or(f64::NAN);
                    }
                    "numFmt" if level >= 0.0 => {
                        let formats = abstract_id
                            .as_ref()
                            .and_then(|id| numbering.formats.get_mut(id));
                        if let Some(formats) = formats {
                            let format = attributes.any("val").unwrap_or("bullet").to_owned();
                            formats.push((level, format));
                        }
                    }
                    "num" => num_id = attributes.any("numId").map(str::to_owned),
                    "abstractNumId" => {
                        if let Some(num_id) = &num_id
                            && let Some(id) = attributes.any("val")
                        {
                            numbering.abstract_of.insert(num_id.clone(), id.to_owned());
                        }
                    }
                    _ => {}
                },
                XmlEvent::Close { name } => match name {
                    "abstractNum" => abstract_id = None,
                    "lvl" => level = -1.0,
                    "num" => num_id = None,
                    _ => {}
                },
                XmlEvent::Text(_) => {}
            }
        }
        numbering
    }

    fn is_numbered(&self, list: &StyleList) -> bool {
        let formats = self
            .abstract_of
            .get(&list.num_id)
            .and_then(|id| self.formats.get(id));
        let format = formats.and_then(|formats| {
            // The last one written for a level counts.
            formats.iter().rev().find(|(level, _)| list.level == *level)
        });
        format.is_some_and(|(_, format)| format != "bullet" && format != "none")
    }
}

#[derive(Debug, Default)]
struct Paragraph {
    runs: Vec<Run>,
    style_id: Option<String>,
    num_id: Option<String>,
    level: Option<Number>,
    pictures: Vec<String>,
}

#[derive(Debug, Default)]
struct Table {
    rows: Vec<Vec<String>>,
    row: Option<Vec<String>>,
    cell: Option<Vec<String>>,
    header_row: bool,
}

struct Reader<'document, 'parts> {
    links: Relationships,
    heading_levels: HashMap<String, usize>,
    style_lists: HashMap<String, StyleList>,
    numbering: Numbering,
    pictures: &'document mut PictureBudget<'parts>,
    blocks: Vec<OfficeBlock>,
    /// A paragraph can hold a text box with paragraphs of its own, and a table's cell can hold a table.
    paragraphs: Vec<Paragraph>,
    tables: Vec<Table>,
    hrefs: Vec<Option<String>>,
    bold: bool,
    italic: bool,
    in_run_properties: bool,
    in_paragraph_properties: bool,
    in_text: bool,
}

impl Reader<'_, '_> {
    fn add_text(&mut self, text: impl Into<String>) {
        if let Some(paragraph) = self.paragraphs.last_mut() {
            paragraph.runs.push(Run {
                text: text.into(),
                bold: self.bold,
                italic: self.italic,
                href: self.hrefs.last().cloned().flatten(),
            });
        }
    }

    fn list_of(&self, paragraph: &Paragraph) -> Option<ListItem> {
        let list = match &paragraph.num_id {
            Some(num_id) => StyleList {
                num_id: num_id.clone(),
                level: paragraph.level.unwrap_or(Number::ZERO),
            },
            None => self
                .style_lists
                .get(paragraph.style_id.as_deref().unwrap_or_default())?
                .clone(),
        };
        // An id of 0 is how Word takes one paragraph out of its style's list.
        (list.num_id != "0").then(|| ListItem {
            ordered: self.numbering.is_numbered(&list),
            level: list.level,
        })
    }

    fn end_paragraph(&mut self) {
        let Some(mut paragraph) = self.paragraphs.pop() else {
            return;
        };
        let runs = merged_runs(std::mem::take(&mut paragraph.runs));
        let text = runs_text(&runs);
        let is_blank = trim(&text).is_empty();
        if let Some(cell) = self.tables.last_mut().and_then(|table| table.cell.as_mut()) {
            if !is_blank {
                cell.push(text);
            }
            return;
        }
        if !is_blank {
            let level = paragraph
                .style_id
                .as_ref()
                .and_then(|id| self.heading_levels.get(id));
            self.blocks.push(match level {
                Some(level) => OfficeBlock::Heading {
                    level: *level,
                    runs,
                },
                None => OfficeBlock::Paragraph {
                    runs,
                    list: self.list_of(&paragraph),
                },
            });
        }
        let pictures = paragraph.pictures.into_iter();
        self.blocks
            .extend(pictures.map(|source| OfficeBlock::Picture { source }));
    }

    fn end_table(&mut self) {
        let Some(table) = self.tables.pop() else {
            return;
        };
        if let Some(outer) = self.tables.last_mut().and_then(|outer| outer.cell.as_mut()) {
            for row in table.rows {
                let cells: Vec<String> = row.into_iter().filter(|cell| !cell.is_empty()).collect();
                outer.push(cells.join(" | "));
            }
        } else if !table.rows.is_empty() {
            self.blocks.push(OfficeBlock::Table {
                rows: table.rows,
                header_row: table.header_row,
                cut_at: None,
            });
        }
    }

    fn open(&mut self, name: &str, attributes: &Attributes<'_>) {
        let value = || attributes.any("val").map(str::to_owned);
        match name {
            "p" => self.paragraphs.push(Paragraph::default()),
            "pStyle" => {
                if let Some(paragraph) = self.paragraphs.last_mut() {
                    paragraph.style_id = value();
                }
            }
            "numId" => {
                if let Some(paragraph) = self.paragraphs.last_mut() {
                    paragraph.num_id = value();
                }
            }
            "ilvl" => {
                if let Some(paragraph) = self.paragraphs.last_mut() {
                    paragraph.level = Some(list_level(attributes.any("val")));
                }
            }
            "r" => {
                self.bold = false;
                self.italic = false;
            }
            "rPr" => self.in_run_properties = true,
            "pPr" => self.in_paragraph_properties = true,
            "b" if self.in_run_properties => self.bold = toggle_on(attributes),
            "i" if self.in_run_properties => self.italic = toggle_on(attributes),
            "t" => self.in_text = true,
            "tab" if !self.in_paragraph_properties => self.add_text("\t"),
            "br" | "cr" => self.add_text("\n"),
            "noBreakHyphen" => self.add_text("-"),
            "hyperlink" => {
                let relation = self.links.get(attributes.prefixed("id"));
                let target = relation
                    .filter(|relation| relation.external)
                    .and_then(|relation| safe_href(&relation.target));
                self.hrefs.push(target.map(str::to_owned));
            }
            "blip" | "imagedata" => {
                let id = attributes.prefixed(if name == "blip" { "embed" } else { "id" });
                let source = self
                    .links
                    .part(id)
                    .and_then(|part| self.pictures.keep(part));
                let in_cell = self.tables.last().is_some_and(|table| table.cell.is_some());
                if let Some(source) = source
                    && !in_cell
                    && let Some(paragraph) = self.paragraphs.last_mut()
                {
                    paragraph.pictures.push(source);
                }
            }
            "tbl" => self.tables.push(Table::default()),
            "tblHeader" => {
                if let Some(table) = self.tables.last_mut()
                    && table.rows.is_empty()
                    && toggle_on(attributes)
                {
                    table.header_row = true;
                }
            }
            "tr" => {
                if let Some(table) = self.tables.last_mut() {
                    table.row = Some(Vec::new());
                }
            }
            "tc" => {
                if let Some(table) = self.tables.last_mut() {
                    table.cell = Some(Vec::new());
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "p" => self.end_paragraph(),
            "rPr" => self.in_run_properties = false,
            "pPr" => self.in_paragraph_properties = false,
            "t" => self.in_text = false,
            "hyperlink" => {
                self.hrefs.pop();
            }
            "tbl" => self.end_table(),
            "tr" => {
                if let Some(table) = self.tables.last_mut()
                    && let Some(row) = table.row.take()
                {
                    table.rows.push(row);
                }
            }
            "tc" => {
                if let Some(table) = self.tables.last_mut()
                    && let Some(cell) = table.cell.take()
                    && let Some(row) = &mut table.row
                {
                    row.push(cell.join("\n"));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn word_blocks(
    parts: &Parts,
    pictures: &mut PictureBudget<'_>,
) -> Result<Vec<OfficeBlock>, OfficeFileError> {
    let document = required_part(parts, DOCUMENT)?;
    let mut reader = Reader {
        links: Relationships::of(parts, DOCUMENT),
        heading_levels: heading_levels(parts),
        style_lists: style_lists(parts),
        numbering: Numbering::read(parts),
        pictures,
        blocks: Vec::new(),
        paragraphs: Vec::new(),
        tables: Vec::new(),
        hrefs: Vec::new(),
        bold: false,
        italic: false,
        in_run_properties: false,
        in_paragraph_properties: false,
        in_text: false,
    };
    for event in walk(&document, SKIPPED) {
        match event {
            XmlEvent::Text(text) if reader.in_text => reader.add_text(text),
            XmlEvent::Text(_) => {}
            XmlEvent::Open { name, attributes } => reader.open(name, &attributes),
            XmlEvent::Close { name } => reader.close(name),
        }
    }
    Ok(reader.blocks)
}
