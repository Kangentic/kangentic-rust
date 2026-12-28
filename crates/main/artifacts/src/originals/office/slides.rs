//! A PowerPoint deck: each slide's title, text, tables, pictures and notes.

use kangentic_shared_domain::js::trim;
use kangentic_shared_types::Number;

use super::parts::{Parts, PictureBudget, Relationships, part_text, required_part};
use super::xml::{Attributes, XmlEvent, walk, xml_events};
use super::{
    ListItem, OfficeBlock, OfficeFileError, Run, Unit, list_level, merged_runs, runs_text,
};

const MAX_SLIDES: usize = 500;
const PRESENTATION: &str = "ppt/presentation.xml";

#[derive(Debug, Default)]
struct Paragraph {
    runs: Vec<Run>,
    level: Option<Number>,
}

#[derive(Debug, Default)]
struct Table {
    rows: Vec<Vec<String>>,
    row: Option<Vec<String>>,
    cell: Option<Vec<String>>,
}

#[derive(Default)]
struct Reader<'slide, 'parts> {
    links: Option<&'slide Relationships>,
    pictures: Option<&'slide mut PictureBudget<'parts>>,
    blocks: Vec<OfficeBlock>,
    title: String,
    /// What the shape is for, or `None` for one the author drew.
    placeholder: Option<String>,
    in_shape: bool,
    shape_paragraphs: Vec<Paragraph>,
    paragraph: Option<Paragraph>,
    bold: bool,
    italic: bool,
    in_text: bool,
    table: Option<Table>,
}

impl Reader<'_, '_> {
    fn end_shape(&mut self) {
        self.in_shape = false;
        let texts = self.shape_paragraphs.iter().map(|paragraph| Paragraph {
            runs: merged_runs(paragraph.runs.clone()),
            level: paragraph.level,
        });
        let texts: Vec<Paragraph> = texts
            .filter(|paragraph| !trim(&runs_text(&paragraph.runs)).is_empty())
            .collect();
        match self.placeholder.as_deref() {
            Some("title" | "ctrTitle") => {
                let lines: Vec<String> = texts.iter().map(|text| runs_text(&text.runs)).collect();
                trim(&lines.join(" ")).clone_into(&mut self.title);
            }
            // The slide's number, date, footer and header.
            Some("sldNum" | "dt" | "ftr" | "hdr") => {}
            placeholder => {
                let as_list = placeholder.is_some_and(|placeholder| placeholder != "subTitle");
                self.blocks
                    .extend(texts.into_iter().map(|text| OfficeBlock::Paragraph {
                        runs: text.runs,
                        list: as_list.then(|| ListItem {
                            ordered: false,
                            level: text.level.unwrap_or(Number::ZERO),
                        }),
                    }));
            }
        }
    }

    fn end_paragraph(&mut self) {
        let Some(paragraph) = self.paragraph.take() else {
            return;
        };
        if let Some(cell) = self.table.as_mut().and_then(|table| table.cell.as_mut()) {
            let text = runs_text(&paragraph.runs);
            let text = trim(&text);
            if !text.is_empty() {
                cell.push(text.to_owned());
            }
        } else if self.in_shape {
            self.shape_paragraphs.push(paragraph);
        }
    }

    fn open(&mut self, name: &str, attributes: &Attributes<'_>) {
        let is_on = |name| matches!(attributes.exact(name), Some("1" | "true"));
        match name {
            "sp" => {
                self.in_shape = true;
                self.placeholder = None;
                self.shape_paragraphs.clear();
            }
            "ph" if self.in_shape => {
                self.placeholder = Some(attributes.exact("type").unwrap_or("body").to_owned());
            }
            "p" => self.paragraph = Some(Paragraph::default()),
            "pPr" => {
                if let Some(paragraph) = &mut self.paragraph {
                    paragraph.level = Some(list_level(attributes.exact("lvl")));
                }
            }
            "rPr" => {
                self.bold = is_on("b");
                self.italic = is_on("i");
            }
            "r" => {
                self.bold = false;
                self.italic = false;
            }
            "t" => self.in_text = true,
            "br" => {
                if let Some(paragraph) = &mut self.paragraph {
                    paragraph.runs.push(Run::plain("\n"));
                }
            }
            "blip" => {
                let part = self
                    .links
                    .and_then(|links| links.part(attributes.prefixed("embed")));
                if let Some(part) = part
                    && let Some(pictures) = &mut self.pictures
                    && let Some(source) = pictures.keep(part)
                {
                    self.blocks.push(OfficeBlock::Picture { source });
                }
            }
            "tbl" => self.table = Some(Table::default()),
            "tr" => {
                if let Some(table) = &mut self.table {
                    table.row = Some(Vec::new());
                }
            }
            "tc" => {
                if let Some(table) = &mut self.table {
                    table.cell = Some(Vec::new());
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "sp" => self.end_shape(),
            "p" => self.end_paragraph(),
            "t" => self.in_text = false,
            "tbl" => {
                if let Some(table) = self.table.take().filter(|table| !table.rows.is_empty()) {
                    self.blocks.push(OfficeBlock::Table {
                        rows: table.rows,
                        header_row: true,
                        cut_at: None,
                    });
                }
            }
            "tr" => {
                if let Some(table) = &mut self.table
                    && let Some(row) = table.row.take()
                {
                    table.rows.push(row);
                }
            }
            "tc" => {
                if let Some(table) = &mut self.table
                    && let Some(cell) = table.cell.take()
                    && let Some(row) = &mut table.row
                {
                    row.push(cell.join("\n"));
                }
            }
            _ => {}
        }
    }

    fn read(mut self, xml: &str) -> Self {
        for event in walk(xml, &["Fallback"]) {
            match event {
                XmlEvent::Text(text) => {
                    if self.in_text
                        && let Some(paragraph) = &mut self.paragraph
                    {
                        paragraph.runs.push(Run {
                            text: text.into_owned(),
                            bold: self.bold,
                            italic: self.italic,
                            href: None,
                        });
                    }
                }
                XmlEvent::Open { name, attributes } => self.open(name, &attributes),
                XmlEvent::Close { name } => self.close(name),
            }
        }
        self
    }
}

/// The speaker's notes of a slide.
fn notes_of(parts: &Parts, links: &Relationships) -> Option<String> {
    let relation = links
        .iter()
        .find(|relation| relation.kind.ends_with("/notesSlide"))?;
    let xml = part_text(parts, &relation.target)?;
    let blocks = Reader::default().read(&xml).blocks;
    let lines = blocks.iter().filter_map(|block| match block {
        OfficeBlock::Paragraph {
            runs,
            list: Some(_),
        } => Some(runs_text(runs)),
        _ => None,
    });
    let notes = lines.collect::<Vec<_>>().join("\n");
    let notes = trim(&notes);
    (!notes.is_empty()).then(|| notes.to_owned())
}

pub(super) fn power_point_blocks(
    parts: &Parts,
    pictures: &mut PictureBudget<'_>,
) -> Result<Vec<OfficeBlock>, OfficeFileError> {
    let presentation = required_part(parts, PRESENTATION)?;
    let links = Relationships::of(parts, PRESENTATION);
    let mut slide_parts = Vec::new();
    for event in xml_events(&presentation) {
        if let XmlEvent::Open {
            name: "sldId",
            attributes,
        } = event
        {
            slide_parts.extend(links.part(attributes.prefixed("id")));
        }
    }
    if slide_parts.is_empty() {
        return Err(OfficeFileError::NoSlides);
    }
    let mut blocks = Vec::new();
    for (index, part) in slide_parts.iter().take(MAX_SLIDES).enumerate() {
        let Some(xml) = part_text(parts, part) else {
            continue;
        };
        let slide_links = Relationships::of(parts, part);
        let reader = Reader {
            links: Some(&slide_links),
            pictures: Some(&mut *pictures),
            ..Reader::default()
        };
        let Reader {
            title,
            blocks: slide_blocks,
            ..
        } = reader.read(&xml);
        if index > 0 {
            blocks.push(OfficeBlock::Rule);
        }
        let number = index + 1;
        let heading = if title.is_empty() {
            number.to_string()
        } else {
            format!("{number}. {title}")
        };
        blocks.push(OfficeBlock::Heading {
            level: 2,
            runs: vec![Run::plain(heading)],
        });
        blocks.extend(slide_blocks);
        blocks.extend(notes_of(parts, &slide_links).map(|text| OfficeBlock::Notes { text }));
    }
    if slide_parts.len() > MAX_SLIDES {
        blocks.push(OfficeBlock::More {
            unit: Unit::Slides,
            shown: MAX_SLIDES,
            total: slide_parts.len(),
        });
    }
    Ok(blocks)
}
