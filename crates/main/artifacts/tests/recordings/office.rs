//! Office files: the page and the readable copy.

use std::io::{Cursor, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_artifacts::originals::office::xml::{XmlEvent, decode_xml_entities, xml_events};
use kangentic_artifacts::originals::office::{
    ListItem, OfficeBlock, OfficeDocument, OfficeFileError, OfficeFormat, Run, Unit, column_index,
    office_blocks, office_html, office_markdown,
};
use serde_json::{Value, json};
use zip::write::{SimpleFileOptions, ZipWriter};

use super::support::load;

const MEGABYTE: usize = 1024 * 1024;

fn format_of(name: &str) -> OfficeFormat {
    OfficeFormat::of_extension(&format!(".{name}")).unwrap()
}

fn answer(format: OfficeFormat, bytes: &[u8]) -> Result<Value, OfficeFileError> {
    let OfficeDocument { blocks, pictures } = office_blocks(format, bytes)?;
    let pictures: Vec<Value> = pictures
        .iter()
        .map(|picture| json!([picture.path, picture.bytes.len()]))
        .collect();
    Ok(json!({
        "blocks": blocks,
        "pictures": pictures,
        "html": office_html(&blocks, format),
        "markdown": office_markdown(&blocks, "a-->b--!>.docx"),
    }))
}

#[test]
fn an_office_file_reads_as_in_the_original() {
    for case in load("office-files") {
        let format = format_of(&case.argument::<String>(0));
        let archive = STANDARD.decode(case.argument::<String>(1)).unwrap();
        case.assert_result(&answer(format, &archive));
    }
}

#[test]
fn a_file_from_a_real_office_app_reads_as_in_the_original() {
    let samples = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/artifact-samples"
    );
    for case in load("office-samples") {
        let format = format_of(&case.argument::<String>(0));
        let bytes = std::fs::read(format!("{samples}/{}", case.argument::<String>(1))).unwrap();
        case.assert_result(&answer(format, &bytes));
    }
}

fn run_of(value: &Value) -> Run {
    Run {
        text: value["text"].as_str().unwrap().to_owned(),
        ..Run::default()
    }
}

fn block_of(value: &Value) -> OfficeBlock {
    let runs = || {
        value["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(run_of)
            .collect()
    };
    let text = |name: &str| value[name].as_str().unwrap().to_owned();
    let count = |name: &str| usize::try_from(value[name].as_u64().unwrap()).unwrap();
    match value["kind"].as_str().unwrap() {
        "heading" => OfficeBlock::Heading {
            level: count("level"),
            runs: runs(),
        },
        "paragraph" => OfficeBlock::Paragraph {
            runs: runs(),
            list: value["list"].as_object().map(|list| ListItem {
                ordered: list["ordered"].as_bool().unwrap(),
                level: list["level"].as_f64().unwrap().into(),
            }),
        },
        "table" => OfficeBlock::Table {
            rows: serde_json::from_value(value["rows"].clone()).unwrap(),
            header_row: value["headerRow"].as_bool().unwrap(),
            cut_at: Some(count("cutAt")),
        },
        "picture" => OfficeBlock::Picture {
            source: text("source"),
        },
        "notes" => OfficeBlock::Notes { text: text("text") },
        "more" => OfficeBlock::More {
            unit: Unit::Slides,
            shown: count("shown"),
            total: count("total"),
        },
        _ => OfficeBlock::Rule,
    }
}

#[test]
fn blocks_are_written_as_in_the_original() {
    for case in load("office-markdown") {
        let blocks = case.raw_argument(0).unwrap().as_array().unwrap();
        let blocks: Vec<OfficeBlock> = blocks.iter().map(block_of).collect();
        case.assert_returns(&[
            office_markdown(&blocks, &case.argument::<String>(1)),
            office_html(&blocks, OfficeFormat::Docx),
        ]);
    }
}

#[test]
fn xml_reads_as_in_the_original() {
    for case in load("xml-events") {
        let xml: String = case.argument(0);
        let events = xml_events(&xml).map(|event| match event {
            XmlEvent::Open { name, attributes } => {
                json!({ "type": "open", "name": name, "attributes": attributes.iter().collect::<Vec<_>>() })
            }
            XmlEvent::Close { name } => json!({ "type": "close", "name": name }),
            XmlEvent::Text(text) => json!({ "type": "text", "text": text }),
        });
        case.assert_returns(&events.collect::<Vec<_>>());
    }
    for case in load("xml-entities") {
        case.assert_returns(&decode_xml_entities(&case.argument::<String>(0)));
    }
}

#[test]
fn a_cell_name_says_its_column() {
    for case in load("column-index") {
        // The original answers -1 for a name with no letters.
        let column = column_index(&case.argument::<String>(0))
            .map_or(-1, |column| i64::try_from(column).unwrap());
        case.assert_returns(&column);
    }
}

fn zip_of(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A Word file with one paragraph for each picture named, and those pictures.
fn with_pictures(pictures: &[(String, Vec<u8>)]) -> Vec<u8> {
    let body: String = pictures
        .iter()
        .map(|(name, _)| format!("<w:p><w:r><a:blip r:embed=\"{name}\"/></w:r></w:p>"))
        .collect();
    let links: String = pictures
        .iter()
        .map(|(name, _)| format!("<Relationship Id=\"{name}\" Target=\"media/{name}\"/>"))
        .collect();
    let paths: Vec<String> = pictures
        .iter()
        .map(|(name, _)| format!("word/media/{name}"))
        .collect();
    let mut parts = vec![
        ("word/document.xml", body.into_bytes()),
        ("word/_rels/document.xml.rels", links.into_bytes()),
    ];
    parts.extend(
        paths
            .iter()
            .zip(pictures)
            .map(|(path, (_, bytes))| (path.as_str(), bytes.clone())),
    );
    zip_of(&parts)
}

fn kept_pictures(pictures: &[(String, Vec<u8>)]) -> Vec<String> {
    let document = office_blocks(OfficeFormat::Docx, &with_pictures(pictures)).unwrap();
    document
        .pictures
        .into_iter()
        .map(|picture| picture.path)
        .collect()
}

/// The next four are the original's own cases, which are too large to record.
#[test]
fn a_part_over_64_mb_is_not_read() {
    let mut document = b"<w:p><w:r><w:t>Fits</w:t></w:r></w:p>".to_vec();
    document.resize(65 * MEGABYTE, b' ');
    let huge = zip_of(&[("word/document.xml", document.clone())]);
    assert_eq!(
        office_blocks(OfficeFormat::Docx, &huge),
        Err(OfficeFileError::Missing("word/document.xml"))
    );
    document.truncate(MEGABYTE);
    let small = zip_of(&[("word/document.xml", document)]);
    assert_eq!(
        office_blocks(OfficeFormat::Docx, &small)
            .unwrap()
            .blocks
            .len(),
        1
    );
}

#[test]
fn a_picture_over_8_mb_is_left_out() {
    let pictures = [
        ("big.png".to_owned(), vec![0; 9 * MEGABYTE]),
        ("small.png".to_owned(), vec![1]),
    ];
    assert_eq!(kept_pictures(&pictures), ["pictures/1-small.png"]);
}

#[test]
fn pictures_stop_at_24_mb_together() {
    let pictures = [1, 2, 3, 4].map(|number| (format!("p{number}.png"), vec![0; 7 * MEGABYTE]));
    assert_eq!(
        kept_pictures(&pictures),
        [
            "pictures/1-p1.png",
            "pictures/2-p2.png",
            "pictures/3-p3.png"
        ]
    );
}

#[test]
fn at_most_200_pictures_are_kept() {
    let pictures: Vec<(String, Vec<u8>)> = (1..=201)
        .map(|number| (format!("i{number}.png"), vec![1]))
        .collect();
    let kept = kept_pictures(&pictures);
    assert_eq!(kept.len(), 200);
    assert_eq!(kept.last().unwrap(), "pictures/200-i200.png");
}
