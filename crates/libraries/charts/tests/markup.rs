//! A chart drawn with no page, as the lines that `tests/page/page.ts` makes of the elements in a page, and what the
//! page of Recharts answered.

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_charts::layout::Size;
use kangentic_charts::pointing::Pointing;
use kangentic_charts::stage::{ChartStart, TextSize};
use serde_json::Value;

use super::cases::Case;
use super::charts::AnyChart;

/// The answers of one file, by test and name.
pub type Answers = BTreeMap<String, BTreeMap<String, Value>>;

pub fn answers(spec: &str) -> Answers {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/page/recorded");
    let text = std::fs::read_to_string(folder.join(spec)).expect("the recording");
    serde_json::from_str(&text).expect("answers by test and name")
}

pub fn lines_of(answer: &Value) -> Vec<String> {
    serde_json::from_value(answer.clone()).expect("lines")
}

/// How large the page of Recharts draws each label of an x axis. All are as high as each other.
pub fn text_size() -> TextSize {
    let known = answers("pointed.json");
    let known = &known["how large labels are"];
    let pair = |value: &Value| {
        let (width, height) = value.as_str()?.split_once(' ')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    };
    let mut sizes = BTreeMap::new();
    for name in ["width and height", "width and height of a time"] {
        for (label, value) in known[name].as_object().expect("sizes") {
            sizes.insert(label.clone(), pair(value).expect("two numbers"));
        }
    }
    let usual = sizes["usual"];
    Rc::new(move |label: &str| {
        // Of a label of the y axis only the height counts.
        let other = if label.contains(':') {
            usual.0
        } else {
            f64::NAN
        };
        sizes.get(label).copied().unwrap_or((other, usual.1))
    })
}

/// The lines of a chart, with what a page would have measured.
pub fn draw(
    case: &Rc<Case>,
    state: usize,
    pointing: Pointing,
    tip: Option<(f64, f64)>,
    text_size: &TextSize,
) -> Vec<String> {
    #[derive(Clone, Props)]
    struct RootProps {
        case: Rc<Case>,
        state: usize,
        start: ChartStart,
    }
    impl PartialEq for RootProps {
        fn eq(&self, _: &Self) -> bool {
            false
        }
    }
    #[expect(non_snake_case, reason = "a component")]
    fn Root(RootProps { case, state, start }: RootProps) -> Element {
        use_context_provider(|| start);
        let rows = Rc::new(case.rows(state));
        rsx! {
            AnyChart { case, rows, moves: true, lit: false, on_open: |_| {} }
        }
    }
    let start = ChartStart {
        size: Size {
            // A page gives a chart whole pixels.
            width: case.width.round(),
            height: case.height.round(),
        },
        pointing,
        tip,
        text_size: Rc::clone(text_size),
    };
    let props = RootProps {
        case: Rc::clone(case),
        state,
        start,
    };
    let mut page = VirtualDom::new_with_props(Root, props);
    page.rebuild_in_place();
    lines(&dioxus_ssr::render(&page))
}

fn plain(text: &str) -> String {
    let marks = [
        ("&#34;", "\""),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&#60;", "<"),
        ("&lt;", "<"),
        ("&#62;", ">"),
        ("&gt;", ">"),
        ("&#38;", "&"),
        ("&amp;", "&"),
    ];
    marks.iter().fold(text.to_owned(), |text, (mark, letter)| {
        text.replace(mark, letter)
    })
}

/// Leaves out the numbers that make an id its own.
fn without_number(value: &str) -> String {
    for name in [
        "recharts-bar-",
        "recharts-area-",
        "recharts-pie-",
        "recharts",
    ] {
        let Some((before, after)) = value.split_once(name) else {
            continue;
        };
        let is_digit = |letter: char| letter.is_ascii_digit();
        let rest = after.trim_start_matches(is_digit);
        if rest.len() < after.len() {
            let part = rest
                .strip_prefix('-')
                .filter(|part| part.starts_with(is_digit));
            let rest = part.map_or(rest, |part| part.trim_start_matches(is_digit));
            return format!("{before}{name}{rest}");
        }
    }
    value.to_owned()
}

/// The parts a browser keeps of a style.
fn styles(text: &str) -> Vec<String> {
    let parts = text.split(';').filter_map(|part| part.split_once(':'));
    let parts = parts.map(|(name, value)| (name.trim(), value.trim()));
    parts
        .filter(|(_, value)| !value.is_empty())
        .flat_map(|(name, value)| match name {
            "overflow" => vec![format!("overflow-x:{value}"), format!("overflow-y:{value}")],
            "outline" => vec![
                "outline-color:initial".to_owned(),
                format!("outline-style:{value}"),
                "outline-width:initial".to_owned(),
            ],
            _ => vec![format!("{name}:{value}")],
        })
        .collect()
}

fn element(depth: usize, tag: &str) -> String {
    let (name, mut rest) = tag.split_once(' ').unwrap_or((tag, ""));
    let (mut attributes, mut style) = (Vec::new(), Vec::new());
    while let Some((name, after)) = rest.split_once("=\"") {
        let (value, after) = after.split_once('"').expect("a closed value");
        rest = after;
        let value = plain(value);
        if name.trim() == "style" {
            // Dioxus writes one for the text and one for each property that is an attribute of its own.
            style.extend(styles(&value));
        } else {
            attributes.push(format!("{}={}", name.trim(), without_number(&value)));
        }
    }
    attributes.sort_unstable();
    style.sort_unstable();
    let mut parts = vec![format!("{}{name}", " ".repeat(depth))];
    parts.extend(attributes);
    parts.extend(style);
    parts.join(" | ")
}

fn lines(html: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut depth = 0;
    let mut rest = html;
    // The page test leaves out what is in here too.
    let mut hidden = None;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").expect("a closed comment").1;
        } else if let Some(after) = rest.strip_prefix("</") {
            depth -= 1;
            hidden = hidden.filter(|hidden| *hidden < depth);
            rest = after.split_once('>').expect("a closed tag").1;
        } else if let Some(after) = rest.strip_prefix('<') {
            let (tag, after) = after.split_once('>').expect("a closed tag");
            if hidden.is_none() {
                found.push(element(depth, tag));
            }
            if tag.contains("recharts-area-dots") {
                hidden = Some(depth);
            }
            depth += 1;
            rest = after;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            found.push(format!("{}\"{}\"", " ".repeat(depth), plain(&rest[..end])));
            rest = &rest[end..];
        }
    }
    found
}

/// Takes the two numbers out of a `transform`.
fn place_in(line: &str) -> Option<(String, [f64; 2])> {
    let (before, after) = line.split_once("translate(")?;
    let (place, after) = after.split_once(')')?;
    let (x, y) = place.split_once(", ")?;
    let number = |value: &str| value.trim_end_matches("px").parse().ok();
    Some((format!("{before}{after}"), [number(x)?, number(y)?]))
}

/// A browser writes six digits of a place, and rounds the last one in its own way.
fn is_alike(ours: Option<&String>, theirs: Option<&String>) -> bool {
    if ours == theirs {
        return true;
    }
    let places = (ours.and_then(|line| place_in(line))).zip(theirs.and_then(|line| place_in(line)));
    places.is_some_and(|((ours, at), (theirs, there))| {
        let is_near = |(one, other): (f64, f64)| (one - other).abs() < 0.001;
        ours == theirs && at.into_iter().zip(there).all(is_near)
    })
}

/// The first lines that differ, short enough to read.
pub fn difference(ours: &[String], theirs: &[String]) -> Option<String> {
    let count = ours.len().max(theirs.len());
    let at = (0..count).find(|index| !is_alike(ours.get(*index), theirs.get(*index)))?;
    let show = |lines: &[String]| {
        let end = lines.len().min(at + 3);
        lines[at.min(end)..end].join("\n    ")
    };
    Some(format!(
        "line {at} of {}:\n  ours\n    {}\n  Recharts\n    {}",
        theirs.len(),
        show(ours),
        show(theirs)
    ))
}
