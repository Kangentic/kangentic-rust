//! `browser-payload.ts`: what the agent reads when the user sends it a page, with what they pointed at on it.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use indexmap::IndexMap;
use kangentic_agent_launch::prompt::escape_xml;
use kangentic_browser_sessions::annotation_drafts::{is_annotation_capture_id, is_annotation_item};
use kangentic_ipc_helpers::session_captures::PayloadRules;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BrowserAnnotationItem, BrowserAnnotationSendInput, BrowserAnnotationStroke,
    BrowserAnnotationViewport, BrowserCaptureInput, BrowserPickedElement,
    BrowserPickedElementAncestor, Number,
};
use serde_json::Value;

/// How much of the selected text goes into the message, in UTF-16 units.
pub const SELECTION_INLINE_LIMIT: usize = 800;

/// A longer message about annotations leaves the styles and the HTML of each element to a file. In UTF-16 units.
pub const ANNOTATIONS_INLINE_LIMIT: usize = 6000;

/// The highest number of an annotation. The pane allows fewer.
const MAX_SENT_ANNOTATION_NUMBER: i64 = 100;

/// What a browser gives an element that has no style of its own.
const STYLE_DEFAULTS: [&str; 10] = [
    "normal",
    "auto",
    "none",
    "0px",
    "0",
    "1",
    "static",
    "rgba(0, 0, 0, 0)",
    "rgb(0, 0, 0, 0)",
    "transparent",
];

/// The size is in the element's box, and `display` mostly follows its tag.
const STYLES_LEFT_OUT: [&str; 3] = ["width", "height", "display"];

const ANNOTATIONS_PREAMBLE: [&str; 2] = [
    "The user annotated this page. Each numbered annotation is one change to make; its",
    "number matches the badges in the screenshot. Coordinates are CSS pixels of the whole page.",
];

/// `isMeaningfulStyle`
#[must_use]
pub fn is_meaningful_style(key: &str, value: &str) -> bool {
    !value.is_empty()
        && !STYLES_LEFT_OUT.contains(&key)
        && !STYLE_DEFAULTS.contains(&value)
        && value != "0px 0px 0px 0px"
        && (key != "border" || !value.starts_with("0px"))
}

/// `formatStyles`. The original gives `(defaults)` for none, which nobody who asks shows.
#[must_use]
pub fn format_styles(styles: &IndexMap<String, String>) -> Vec<String> {
    let meaningful = styles
        .iter()
        .filter(|(key, value)| is_meaningful_style(key, value));
    meaningful
        .map(|(key, value)| format!("{key}: {value}"))
        .collect()
}

/// A member of the page that is there and not empty.
fn given(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|value| !value.is_empty())
}

/// `formatAncestors`
#[must_use]
pub fn format_ancestors(ancestors: &[BrowserPickedElementAncestor]) -> String {
    let named = ancestors.iter().map(|ancestor| {
        let mut name = ancestor.tag_name.to_lowercase();
        if let Some(id) = given(ancestor.id.as_ref()) {
            name.push('#');
            name.push_str(id);
        }
        if let Some(test_id) = given(ancestor.test_id.as_ref()) {
            let _ = write!(name, "[data-testid=\"{test_id}\"]");
        }
        for class in ancestor.classes.iter().take(3) {
            name.push('.');
            name.push_str(class);
        }
        if let Some(role) = given(ancestor.role.as_ref()) {
            let _ = write!(name, "[role=\"{role}\"]");
        }
        name
    });
    let named: Vec<String> = named.collect();
    if named.is_empty() {
        "(none)".to_owned()
    } else {
        named.join(" > ")
    }
}

/// `outerHTML.replace(/^<[^>]+>/, '')`
fn without_first_tag(html: &str) -> &str {
    match html.strip_prefix('<').and_then(|tag| tag.split_once('>')) {
        Some((name, rest)) if !name.is_empty() => rest,
        _ => html,
    }
}

/// `html.replace(/<\/[^>]+>\s*$/, '')`
fn without_last_tag(html: &str) -> &str {
    let Some(open) = js::trim_end(html).strip_suffix('>') else {
        return html;
    };
    let start = open.rfind('>').map_or(0, |index| index + 1);
    match open[start..].find("</") {
        Some(index) if open.len() > start + index + 2 => &html[..start + index],
        _ => html,
    }
}

/// `isTrivialWrapper`: an element with no other element in it, whose text and classes the message has already.
#[must_use]
pub fn is_trivial_wrapper(outer_html: &str) -> bool {
    let inner = without_last_tag(without_first_tag(outer_html));
    let mut pairs = inner.as_bytes().windows(2);
    !pairs.any(|pair| pair[0] == b'<' && pair[1].is_ascii_alphabetic())
}

/// `isValidSessionId`: a UUID. The id goes into the path of a file.
#[must_use]
pub fn is_valid_session_id(value: &str) -> bool {
    let is_part = |(index, byte): (usize, u8)| match index {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    };
    value.len() == 36 && value.bytes().enumerate().all(is_part)
}

/// `isCrossDrivePath`: a path from one folder to another that is a whole path, because they are on different
/// drives or network shares.
#[must_use]
pub fn is_cross_drive_path(relative_path: &str) -> bool {
    match relative_path.as_bytes() {
        [b'\\', b'\\', ..] => true,
        [drive, b':', separator, ..] => {
            drive.is_ascii_alphabetic() && matches!(separator, b'\\' | b'/')
        }
        _ => false,
    }
}

/// The two checks, for `kangentic-ipc-helpers`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CaptureRules;

impl PayloadRules for CaptureRules {
    fn is_valid_session_id(&self, session_id: &str) -> bool {
        is_valid_session_id(session_id)
    }

    fn is_cross_drive_path(&self, relative_path: &str) -> bool {
        is_cross_drive_path(relative_path)
    }
}

/// `validAnnotationInputs`: the annotations that are well formed. The number goes into the name of a file.
#[must_use]
pub fn valid_annotation_inputs(value: &Value) -> Vec<BrowserAnnotationSendInput> {
    let candidates = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let valid = candidates.iter().filter(|candidate| {
        let items = candidate["items"].as_array();
        let capture = candidate.get("captureId");
        items.is_some_and(|items| items.iter().all(is_annotation_item))
            && capture
                .is_some_and(|id| id.is_null() || id.as_str().is_some_and(is_annotation_capture_id))
    });
    let read = valid.filter_map(|candidate| {
        serde_json::from_value::<BrowserAnnotationSendInput>(candidate.clone()).ok()
    });
    read.filter(|annotation| {
        let number = annotation.number.as_i64();
        number.is_some_and(|number| (1..=MAX_SENT_ANNOTATION_NUMBER).contains(&number))
    })
    .collect()
}

/// The input of a Send as the page gives it. Each annotation that is malformed is left out, and a number that JSON
/// has no word for, which arrives as `null`, is none.
///
/// # Errors
/// When what every page sends is missing, which a page of this app never does.
pub fn read_capture_input(mut input: Value) -> serde_json::Result<BrowserCaptureInput> {
    let annotations = valid_annotation_inputs(&input["annotations"]);
    let side = |name: &str| Number::new(input["viewport"][name].as_f64().unwrap_or(f64::NAN));
    let viewport = input["viewport"]
        .is_object()
        .then(|| BrowserAnnotationViewport {
            width: side("width"),
            height: side("height"),
            scroll_x: side("scrollX"),
            scroll_y: side("scrollY"),
        });
    if let Some(input) = input.as_object_mut() {
        input.insert("annotations".to_owned(), Value::Array(Vec::new()));
        input.insert("viewport".to_owned(), Value::Null);
    }
    let input = serde_json::from_value::<BrowserCaptureInput>(input)?;
    Ok(BrowserCaptureInput {
        annotations,
        viewport,
        ..input
    })
}

/// Where the files of a message are, as its agent names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationsPayloadPaths {
    pub screenshot: String,
    /// The copy of each capture, by the capture's id.
    pub captures: IndexMap<String, String>,
    /// Where the detail goes when the message is long.
    pub details: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationsPayload {
    pub payload: String,
    /// What to write at [`AnnotationsPayloadPaths::details`]. `None` when the message has it all.
    pub details_xml: Option<String>,
}

/// `toPosix`
fn to_posix(path: &str) -> String {
    path.replace('\\', "/")
}

/// `Math.round`, as text.
fn rounded(value: f64) -> Number {
    Number::new(js::round(value))
}

/// What the agent is told of a drawing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DrawingFacts {
    pub strokes: usize,
    /// Left, top, width and height.
    pub r#box: String,
    pub start: String,
}

/// `describeDrawing`
#[must_use]
pub fn describe_drawing(strokes: &[BrowserAnnotationStroke]) -> Option<DrawingFacts> {
    let first = strokes.iter().flatten().next()?;
    let (mut left, mut top) = (f64::INFINITY, f64::INFINITY);
    let (mut right, mut bottom) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in strokes.iter().flatten() {
        left = left.min(point.x.get());
        top = top.min(point.y.get());
        right = right.max(point.x.get());
        bottom = bottom.max(point.y.get());
    }
    let (width, height) = (rounded(right - left), rounded(bottom - top));
    Some(DrawingFacts {
        strokes: strokes.iter().filter(|stroke| !stroke.is_empty()).count(),
        r#box: format!("{},{},{width},{height}", rounded(left), rounded(top)),
        start: format!("{},{}", rounded(first.x.get()), rounded(first.y.get())),
    })
}

fn trimmed(value: Option<&String>) -> &str {
    value.map(|value| js::trim(value)).unwrap_or_default()
}

fn element_attributes(element: &BrowserPickedElement) -> String {
    let attribute = |name: &str, value: &str| format!("{name}=\"{}\"", escape_xml(value));
    let when_given = |name: &str, value: Option<&str>| {
        let value = value.filter(|value| !value.is_empty());
        value.map(|value| attribute(name, value))
    };
    let tag = attribute("tag", &element.tag_name.to_lowercase());
    let rect = &element.rect;
    let sides =
        [rect.x, rect.y, rect.width, rect.height].map(|side| rounded(side.get()).to_string());
    let attributes = [
        when_given("role", element.role.as_deref()),
        when_given("name", Some(trimmed(element.accessible_name.as_ref()))),
        Some(tag),
        when_given("testid", element.test_id.as_deref()),
        when_given("id", element.id.as_deref()),
        Some(attribute("rect", &sides.join(","))),
    ];
    attributes
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

/// What an element has beside what finds it in the code. It goes to the file when the message is long.
fn element_detail_lines(element: &BrowserPickedElement, indent: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let styles = format_styles(&element.computed_styles);
    if !styles.is_empty() {
        lines.push(format!(
            "{indent}<styles>{}</styles>",
            escape_xml(&styles.join("; "))
        ));
    }
    if !element.ancestors.is_empty() {
        let ancestors = escape_xml(&format_ancestors(&element.ancestors));
        lines.push(format!("{indent}<ancestors>{ancestors}</ancestors>"));
    }
    if !element.outer_html.is_empty() && !is_trivial_wrapper(&element.outer_html) {
        lines.push(format!("{indent}<outer_html>"));
        let parts = element.outer_html.split('\n');
        lines.extend(parts.map(|part| format!("{indent}  {}", escape_xml(part))));
        lines.push(format!("{indent}</outer_html>"));
    }
    lines
}

fn element_lines(element: &BrowserPickedElement, with_detail: bool) -> Vec<String> {
    let mut lines = vec![format!("    <element {}>", element_attributes(element))];
    let selector = escape_xml(&element.selector);
    lines.push(format!("      <selector>{selector}</selector>"));
    if !element.classes.is_empty() {
        let classes = escape_xml(&element.classes.join(" "));
        lines.push(format!("      <classes>{classes}</classes>"));
    }
    let text = trimmed(element.text.as_ref());
    if !text.is_empty() && text != trimmed(element.accessible_name.as_ref()) {
        lines.push(format!("      <text>{}</text>", escape_xml(text)));
    }
    if with_detail {
        lines.extend(element_detail_lines(element, "      "));
    }
    lines.push("    </element>".to_owned());
    lines
}

fn annotation_lines(
    annotation: &BrowserAnnotationSendInput,
    page_url: &str,
    with_detail: bool,
) -> Vec<String> {
    let mut opening = format!("  <annotation n=\"{}\"", annotation.number);
    if !annotation.url.is_empty() && annotation.url != page_url {
        let _ = write!(opening, " url=\"{}\"", escape_xml(&annotation.url));
    }
    if !annotation.on_page {
        opening.push_str(" on_page=\"false\"");
    }
    let mut lines = vec![opening + ">"];
    let note = js::trim(&annotation.note);
    lines.push(if note.is_empty() {
        "    <note />".to_owned()
    } else {
        format!("    <note>{}</note>", escape_xml(note))
    });
    for item in &annotation.items {
        match item {
            BrowserAnnotationItem::Element { element, .. } => {
                lines.extend(element_lines(element, with_detail));
            }
            BrowserAnnotationItem::Drawing { strokes, .. } => {
                lines.extend(describe_drawing(strokes).map(|drawing| {
                    let DrawingFacts {
                        strokes,
                        r#box,
                        start,
                    } = drawing;
                    format!("    <drawing strokes=\"{strokes}\" box=\"{box}\" start=\"{start}\" />")
                }));
            }
            // An element whose optional members are of another kind. The pane makes none.
            BrowserAnnotationItem::Unknown(_) => {}
        }
    }
    lines.push("  </annotation>".to_owned());
    lines
}

/// `scale`: how many pixels of the screenshot one of the page takes.
fn scale_of(viewport: &BrowserAnnotationViewport, image_width: Option<u32>) -> Option<f64> {
    let image_width = image_width.filter(|width| *width > 0)?;
    let scale = js::round(f64::from(image_width) / viewport.width.get() * 100.0) / 100.0;
    #[expect(
        clippy::float_cmp,
        reason = "a rounded number, as the original compares it"
    )]
    (scale > 0.0 && scale != 1.0).then_some(scale)
}

fn annotations_root_tag(input: &BrowserCaptureInput, image_width: Option<u32>) -> String {
    let mut tag = format!("<annotations url=\"{}\"", escape_xml(&input.url));
    let is_size = |side: Number| side.get().is_finite() && side > 0.0;
    let viewport = input.viewport.as_ref();
    if let Some(viewport) =
        viewport.filter(|viewport| is_size(viewport.width) && is_size(viewport.height))
    {
        let (width, height) = (
            rounded(viewport.width.get()),
            rounded(viewport.height.get()),
        );
        let _ = write!(tag, " viewport=\"{width}x{height}\"");
        let (left, top) = (viewport.scroll_x.get(), viewport.scroll_y.get());
        if left.is_finite() && top.is_finite() {
            let _ = write!(tag, " scroll=\"{},{}\"", rounded(left), rounded(top));
        }
        if let Some(scale) = scale_of(viewport, image_width) {
            let _ = write!(tag, " scale=\"{}\"", Number::new(scale));
        }
    }
    tag + ">"
}

/// The original can leave half an emoji where it cuts the text.
fn selected_text_line(input: &BrowserCaptureInput) -> Option<String> {
    let selection = js::trim(&input.selected_text);
    if selection.is_empty() {
        None
    } else if js::length(selection) <= SELECTION_INLINE_LIMIT {
        Some(format!(
            "  <selected_text>{}</selected_text>",
            escape_xml(selection)
        ))
    } else {
        let start = escape_xml(js::first_units(selection, SELECTION_INLINE_LIMIT));
        Some(format!(
            "  <selected_text truncated=\"true\">{start}...</selected_text>"
        ))
    }
}

/// One line for each capture of what the screenshot does not show, with every annotation that shares it.
fn capture_lines(
    input: &BrowserCaptureInput,
    annotations: &[BrowserAnnotationSendInput],
    captures: &IndexMap<String, String>,
) -> Vec<String> {
    let mut groups: IndexMap<&str, Vec<&BrowserAnnotationSendInput>> = IndexMap::new();
    for annotation in annotations
        .iter()
        .filter(|annotation| !annotation.in_viewport)
    {
        let id = given(annotation.capture_id.as_ref());
        if let Some(id) = id.filter(|id| captures.contains_key(*id)) {
            groups.entry(id).or_default().push(annotation);
        }
    }
    let lines = groups.into_iter().map(|(id, annotations)| {
        let numbers: Vec<String> = annotations
            .iter()
            .map(|annotation| annotation.number.to_string())
            .collect();
        let numbers = numbers.join(", ");
        let label = if annotations.len() == 1 {
            "Annotation"
        } else {
            "Annotations"
        };
        let is_elsewhere = |annotation: &&BrowserAnnotationSendInput| {
            !annotation.url.is_empty() && annotation.url != input.url
        };
        let place = if annotations.iter().all(is_elsewhere) {
            "captured on another page"
        } else {
            "captured before the page scrolled"
        };
        format!("{label} {numbers}, {place}: @{}", to_posix(&captures[id]))
    });
    lines.collect()
}

const UNPADDED: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

/// `Buffer.from(text, 'base64')`, which reads both alphabets, skips what is in neither and stops at a `=`.
pub(crate) fn from_base64(text: &str) -> Vec<u8> {
    let read = text.bytes().take_while(|byte| *byte != b'=');
    let mut digits: Vec<u8> = read
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'+' | b'/' => Some(byte),
            _ => byte.is_ascii_alphanumeric().then_some(byte),
        })
        .collect();
    // One digit alone is less than a byte.
    if digits.len() % 4 == 1 {
        digits.pop();
    }
    UNPADDED.decode(digits).unwrap_or_default()
}

/// `pngWidth`: the width that a PNG gives in its first chunk.
#[must_use]
pub fn png_width(png_base64: &str) -> Option<u32> {
    let header = from_base64(js::first_units(png_base64, 44));
    if header.len() < 24 || header[12..16] != *b"IHDR" {
        return None;
    }
    Some(u32::from_be_bytes(header[16..20].try_into().ok()?))
}

/// `buildAnnotationsPayload`: the message of a page with annotations. The files come before the XML, where the
/// agent looks for them.
#[must_use]
pub fn build_annotations_payload(
    input: &BrowserCaptureInput,
    paths: &AnnotationsPayloadPaths,
) -> AnnotationsPayload {
    let annotations = &input.annotations;
    let mut head: Vec<String> = Vec::new();
    let note = js::trim(&input.note);
    if !note.is_empty() {
        head.extend([note.to_owned(), String::new()]);
    }
    head.extend(ANNOTATIONS_PREAMBLE.map(str::to_owned));
    head.push(String::new());
    head.push(format!("Screenshot: @{}", to_posix(&paths.screenshot)));
    head.extend(capture_lines(input, annotations, &paths.captures));
    let head = head.join("\n");

    let root = annotations_root_tag(input, png_width(&input.png_base64));
    let block = |with_detail: bool| {
        let lines = annotations
            .iter()
            .flat_map(|annotation| annotation_lines(annotation, &input.url, with_detail));
        let mut block = vec![root.clone()];
        block.extend(lines);
        block.extend(selected_text_line(input));
        block.push("</annotations>".to_owned());
        block.join("\n")
    };
    let full = block(true);
    let payload = format!("{head}\n\n{full}");
    let items = annotations.iter().flat_map(|annotation| &annotation.items);
    // A message that is long for its notes alone stays whole: the file would hold nothing else.
    let has_detail = items.into_iter().any(|item| match item {
        BrowserAnnotationItem::Element { element, .. } => {
            !element_detail_lines(element, "").is_empty()
        }
        _ => false,
    });
    if js::length(&payload) <= ANNOTATIONS_INLINE_LIMIT || !has_detail {
        return AnnotationsPayload {
            payload,
            details_xml: None,
        };
    }
    let details = to_posix(&paths.details);
    AnnotationsPayload {
        payload: format!(
            "{head}\nFull styles and HTML for every element: {details}\n\n{}",
            block(false)
        ),
        details_xml: Some(full + "\n"),
    }
}

/// `buildPromptPayload`: the message of a page with no annotations.
#[must_use]
pub fn build_prompt_payload(input: &BrowserCaptureInput, relative_png_path: &str) -> String {
    let note = match js::trim(&input.note) {
        "" => "Look at this browser capture and tell me what you see.",
        note => note,
    };
    let mut lines = vec![
        note.to_owned(),
        String::new(),
        format!("Screenshot: @{}", to_posix(relative_png_path)),
        String::new(),
        "<browser_context>".to_owned(),
        format!("  <url>{}</url>", escape_xml(&input.url)),
    ];
    lines.extend(selected_text_line(input));
    lines.push("</browser_context>".to_owned());
    lines.join("\n")
}
