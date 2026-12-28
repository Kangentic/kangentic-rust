//! Compares how a screen looks with how the original looks.
//!
//! ```text
//! cargo run -p kangentic-ui-kit --example look -- <original>.json <port>.json
//! cargo run -p kangentic-ui-kit --example look -- <original>.png <port>.png [<differences>.png]
//! ```
//!
//! A JSON file is what `scripts/port-trials/board-layout.js` answers in a page. A PNG is a screenshot, and both
//! have to be the same size. It ends with 1 when something differs.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs::File;
use std::io::BufReader;
use std::process::ExitCode;

use serde::Deserialize;

/// Boxes are written in hundredths of a pixel, so one step apart is rounding.
const SAME_PLACE: f64 = 0.015;
/// What smoothing the edge of a letter may change in one color, of 255.
const SAME_COLOR: u8 = 2;
/// The page body's own size, and what follows from it. `board-layout.js` leaves them out of the elements.
const SIZES: [&str; 6] = [
    "width",
    "height",
    "inline-size",
    "block-size",
    "perspective-origin",
    "transform-origin",
];

#[derive(Deserialize)]
struct Page {
    size: [f64; 3],
    body: BTreeMap<String, String>,
    elements: Vec<Shown>,
}

#[derive(Deserialize)]
struct Shown {
    tag: String,
    class: String,
    #[serde(rename = "box")]
    place: [f64; 4],
    lines: Vec<[f64; 4]>,
    style: BTreeMap<String, String>,
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let [original, port, rest @ ..] = files.as_slice() else {
        return Err("give two files: the original's, then the port's".into());
    };
    let differences = if !original.ends_with(".png") {
        compare_pages(&read(original)?, &read(port)?)
    } else {
        compare_pictures(original, port, rest.first())?
    };
    Ok(if differences == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn read(file: &str) -> Result<Page, Box<dyn Error>> {
    Ok(serde_json::from_reader(BufReader::new(File::open(file)?))?)
}

fn compare_pages(original: &Page, port: &Page) -> usize {
    let (count, other) = (original.elements.len(), port.elements.len());
    println!(
        "elements: {count} and {other}. Window: {:?} and {:?}",
        original.size, port.size
    );
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if count != other {
        found
            .entry("number of elements".into())
            .or_default()
            .push(format!("{count} and {other}"));
    }
    if original.size != port.size {
        found
            .entry("window".into())
            .or_default()
            .push(format!("{:?} and {:?}", original.size, port.size));
    }
    // An element says only what is not as in the body, so the bodies have to be the same first.
    let names = original.body.keys().chain(
        port.body
            .keys()
            .filter(|name| !original.body.contains_key(*name)),
    );
    for name in names.filter(|name| !name.starts_with("--") && !SIZES.contains(&name.as_str())) {
        let of = |page: &Page| page.body.get(name).cloned().unwrap_or_default();
        if of(original) != of(port) {
            let detail = format!("{} and {}", of(original), of(port));
            found
                .entry(format!("body style {name}"))
                .or_default()
                .push(detail);
        }
    }
    let near = |left: &[f64; 4], right: &[f64; 4]| {
        left.iter()
            .zip(right)
            .all(|(a, b)| (a - b).abs() <= SAME_PLACE)
    };
    for (index, (left, right)) in original.elements.iter().zip(&port.elements).enumerate() {
        let name = format!("{index} <{} class=\"{}\">", left.tag, left.class);
        let mut add = |kind: String, detail: String| {
            found
                .entry(kind)
                .or_default()
                .push(format!("{name}: {detail}"))
        };
        if left.tag != right.tag {
            add(
                "tag".into(),
                format!("<{} class=\"{}\">", right.tag, right.class),
            );
            break;
        }
        if !near(&left.place, &right.place) {
            add(
                "box".into(),
                format!("{:?} and {:?}", left.place, right.place),
            );
        }
        if left.lines.len() != right.lines.len()
            || !left.lines.iter().zip(&right.lines).all(|(a, b)| near(a, b))
        {
            add(
                "lines of text".into(),
                format!("{:?} and {:?}", left.lines, right.lines),
            );
        }
        let names = left.style.keys().chain(
            right
                .style
                .keys()
                .filter(|name| !left.style.contains_key(*name)),
        );
        // A custom property shows only through a style that uses it.
        for name in names.filter(|name| !name.starts_with("--")) {
            let of = |page: &Page, shown: &Shown| {
                shown
                    .style
                    .get(name)
                    .or(page.body.get(name))
                    .cloned()
                    .unwrap_or_default()
            };
            let (left, right) = (of(original, left), of(port, right));
            if left != right {
                add(format!("style {name}"), format!("{left} and {right}"));
            }
        }
    }
    for (kind, list) in &found {
        println!(
            "{kind}: {} differ. The first: {}",
            list.len(),
            list.first().map_or("", String::as_str)
        );
    }
    if found.is_empty() {
        println!("the same boxes, lines and styles");
    }
    found.len()
}

/// Width, height and the pixels as red, green, blue and alpha.
type Picture = (u32, u32, Vec<[u8; 4]>);

fn picture(file: &str) -> Result<Picture, Box<dyn Error>> {
    let mut decoder = png::Decoder::new(BufReader::new(File::open(file)?));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info()?;
    let mut bytes = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or("the picture is too large")?
    ];
    let info = reader.next_frame(&mut bytes)?;
    if info.color_type != png::ColorType::Rgba {
        return Err("only color pictures".into());
    }
    let pixels = bytes
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
        .collect();
    Ok((info.width, info.height, pixels))
}

fn compare_pictures(
    original: &str,
    port: &str,
    marked: Option<&String>,
) -> Result<usize, Box<dyn Error>> {
    let (width, height, left) = picture(original)?;
    let (other_width, other_height, right) = picture(port)?;
    if (width, height) != (other_width, other_height) {
        return Err(format!("{width} by {height} and {other_width} by {other_height}").into());
    }
    let apart: Vec<u8> = left
        .iter()
        .zip(&right)
        .map(|(a, b)| {
            a.iter()
                .zip(b)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let differ = apart.iter().filter(|apart| **apart > SAME_COLOR).count();
    let any = apart.iter().filter(|apart| **apart > 0).count();
    println!(
        "{differ} of {} pixels differ by more than {SAME_COLOR}, {any} at all, the most by {}",
        apart.len(),
        apart.iter().max().unwrap_or(&0)
    );
    if let Some(marked) = marked {
        let mut encoder = png::Encoder::new(File::create(marked)?, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        let shown: Vec<u8> = apart
            .iter()
            .map(|apart| if *apart > SAME_COLOR { 255 } else { 0 })
            .collect();
        encoder.write_header()?.write_image_data(&shown)?;
    }
    Ok(differ)
}
