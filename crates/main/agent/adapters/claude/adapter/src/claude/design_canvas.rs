//! `design-canvas.ts`: a canvas as the Design type of claude.ai takes one, a `project/canvas.json` with a `.dc.html` for
//! each board.
//!
//! A board there is no page of its own: its markup is inside the type's. So its `<html>` and `<body>` become elements with
//! other names, and its sheet names those.

use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::{FlatBoard, HtmlAttribute, PublishFile};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_agent_launch::css::{CssPiece, css_pieces, css_text};
use kangentic_shared_domain::js;
use serde_json::{Map, Value, json};

/// The type a new canvas is made from.
pub const DESIGN_TYPE_URL: &str = "https://claude.ai/artifact/QKN21svewxgyPb6SYRqWnd";

pub const DESIGN_CANVAS_INDEX: &str = "project/canvas.json";

/// The sides of a board the type takes, in pixels.
const BOARD_SIDES: std::ops::RangeInclusive<f64> = 40.0..=8000.0;
const MAX_CANVAS_FILES: usize = 512;
/// The most one upload holds, and with that the most one file can.
pub const DESIGN_UPLOAD_BYTES: usize = 16 * 1024 * 1024;

/// The room between two boards, where the type writes the title of the lower one.
const BOARD_GAP: f64 = 120.0;

/// The type's page around a board undone, and then what a browser gives a page without styles. That part is in a layer, so
/// a board's own rules win over it, as they do over a browser's.
const PAGE_STYLES: &str = concat!(
    "html,body,#dc-root,.sc-host{margin:0!important;padding:0!important;border:0!important;height:auto!important;background:none!important}",
    "@layer kng-page{board-root{all:initial;display:flow-root}board-body{display:block;margin:8px}}",
);

/// The board's `<html>` and `<body>` in a selector, as the elements that stand for them.
fn board_selector(selector: &str) -> String {
    static ROOT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r":root(?![\w-])", "i"));
    static ELEMENT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"(?<![\w\-.#:[=\\|"'])(html|body)(?![\w\-\\(|])"#, "i"));
    let selector = ROOT.replace_all(selector, "[data-board-root]");
    ELEMENT.replace_all_with(&selector, |found| {
        let is_root = found
            .get(0)
            .is_some_and(|element| element.as_str().eq_ignore_ascii_case("html"));
        if is_root { "board-root" } else { "board-body" }.to_owned()
    })
}

/// The sheet with selectors for the board's own root and body. Only what stands before a `{` is a selector, and that of an
/// at-rule is not, so no value, name or string changes.
#[must_use]
pub fn board_sheet(css: &str) -> String {
    static SCOPE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^@scope\b", "i"));
    let mut written: Vec<CssPiece> = Vec::new();
    // Where the texts since the last `{`, `}` or `;` are: a selector, if a `{` comes next.
    let mut ahead: Vec<usize> = Vec::new();
    for piece in css_pieces(css) {
        let CssPiece::Text { text } = piece else {
            written.push(piece);
            continue;
        };
        for part in split_at_blocks(&text) {
            if !matches!(part, "{" | "}" | ";") {
                ahead.push(written.len());
            } else if part == "{" {
                let prelude: Vec<CssPiece> =
                    ahead.iter().map(|&index| written[index].clone()).collect();
                let prelude = css_text(&prelude);
                let prelude = js::trim_start(&prelude);
                if !prelude.starts_with('@') || SCOPE.is_match(prelude) {
                    for &index in &ahead {
                        if let CssPiece::Text { text } = &mut written[index] {
                            *text = board_selector(text);
                        }
                    }
                }
                ahead.clear();
            } else {
                ahead.clear();
            }
            written.push(CssPiece::Text {
                text: part.to_owned(),
            });
        }
    }
    for piece in &mut written {
        if let CssPiece::String { text } = piece {
            *text = text.replace("{{", r"\7b \7b ");
        }
    }
    in_style_element(&css_text(&written))
}

/// `text.split(/([{};])/)` without its empty parts.
fn split_at_blocks(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(['{', '}', ';']).flat_map(|part| {
        let mark = part.len() - usize::from(part.ends_with(['{', '}', ';']));
        let (before, mark) = part.split_at(mark);
        [before, mark].into_iter().filter(|part| !part.is_empty())
    })
}

/// CSS as a `<style>` of the type holds it. The type fills in what is between `{{` and `}}`, and `</style` would end the
/// sheet.
fn in_style_element(css: &str) -> String {
    css.replace("{{", "{ {").replace("</", r"<\/")
}

/// The board's font files, as data, by the address its sheet has for them.
fn board_fonts(board: &FlatBoard) -> IndexMap<String, String> {
    let font = |file: &PublishFile| {
        let kind = match Platform::Linux.extname(&file.path) {
            ".woff2" => "woff2",
            ".woff" => "woff",
            ".ttf" => "ttf",
            ".otf" => "otf",
            _ => return None,
        };
        let data = format!("data:font/{kind};base64,{}", STANDARD.encode(&file.bytes));
        Some((format!("./{}", file.path), data))
    };
    board.files.iter().filter_map(font).collect()
}

/// The sheet with each font in it. The type shows a board in a frame that may not load a font from beside it. A picture it
/// may.
fn with_fonts_inside(css: &str, fonts: &IndexMap<String, String>) -> String {
    if fonts.is_empty() {
        return css.to_owned();
    }
    let mut pieces = css_pieces(css);
    for piece in &mut pieces {
        if let CssPiece::Url { address } = piece
            && let Some(font) = fonts.get(address)
        {
            address.clone_from(font);
        }
    }
    css_text(&pieces)
}

/// Markup with no `{{`. What is put between the two takes no room.
fn without_holes(html: &str) -> String {
    html.replace("{{", "{&#8203;{")
}

/// The element's attributes, with a `style` that ends in `declarations`, so they win.
fn attribute_list(pairs: &[HtmlAttribute], declarations: &str) -> String {
    static NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[a-z_][\w:.-]*$", "i"));
    let is_style = |name: &str| name.to_lowercase() == "style";
    let own = pairs
        .iter()
        .filter(|(name, _)| NAME.is_match(name) && !is_style(name));
    let style = pairs.iter().find(|(name, _)| is_style(name));
    let style = style.map_or(String::new(), |(_, style)| {
        let style = js::trim(style);
        format!("{};", style.strip_suffix(';').unwrap_or(style))
    });
    let style = ("style".to_owned(), format!("{style}{declarations}"));
    let written = own.chain([&style]);
    let written: String = written
        .map(|(name, value)| format!(r#" {name}="{}""#, escape_html(value)))
        .collect();
    without_holes(&written)
}

fn board_file(
    board: &FlatBoard,
    fonts: &IndexMap<String, String>,
    width: f64,
    height: f64,
) -> String {
    let mut rules = vec![
        PAGE_STYLES.to_owned(),
        // A `rem` counts in the font size of the document, which is the type's page here.
        in_style_element(&format!(
            "html{{font-size:{}!important}}",
            board.root_font_size
        )),
        board_sheet(&with_fonts_inside(&board.css, fonts)),
    ];
    // A browser spreads the background of a body over the page, which is the root here.
    let white = board.plain_white.then_some("#ffffff");
    if let Some(background) = board.body_background.as_deref().or(white) {
        rules.push(in_style_element(&format!(
            "board-root{{background:{background}!important}}board-body{{background:none!important}}"
        )));
    }
    let title = without_holes(&escape_html(&board.title));
    let root = attribute_list(
        &board.root_attributes,
        &format!("width:{width}px;height:{height}px"),
    );
    let body = attribute_list(&board.body_attributes, "");
    [
        &format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{title}</title>"#),
        &format!(
            r#"<script src="./support.js"></script></head><body><x-dc><helmet><style>{}</style></helmet>"#,
            rules.join("\n")
        ),
        &format!(
            r#"<board-root data-board-root=""{root}><board-body{body}>{}</board-body></board-root>"#,
            without_holes(&board.html)
        ),
        &format!(
            r#"</x-dc><script type="text/x-dc" data-dc-script data-props='{{"$preview":{{"width":{width},"height":{height}}}}}'>"#
        ),
        "class Component extends DCLogic { renderVals() { return {}; } }",
        "</script></body></html>",
        "",
    ]
    .join("\n")
}

/// The files of a canvas made at `now_ms`, or `None` when the type cannot hold one of the boards.
#[must_use]
pub fn design_canvas_files(
    title: &str,
    boards: &[FlatBoard],
    now_ms: i64,
) -> Option<Vec<PublishFile>> {
    let mut placed = Map::new();
    let mut files: IndexMap<String, Vec<u8>> = IndexMap::new();
    let mut top = 0.0;
    for (index, board) in boards.iter().enumerate() {
        let (width, height) = (js::round(board.width), board.height.ceil());
        if !BOARD_SIDES.contains(&width) || !BOARD_SIDES.contains(&height) {
            return None;
        }
        // The type opens on the board with this name.
        let name = if index == 0 {
            "Main.dc.html".to_owned()
        } else {
            format!("Board-{}.dc.html", index + 1)
        };
        let fonts = board_fonts(board);
        let text = board_file(board, &fonts, width, height);
        files.insert(format!("project/{name}"), text.into_bytes());
        for file in &board.files {
            if !fonts.contains_key(&format!("./{}", file.path)) {
                files.insert(format!("project/{}", file.path), file.bytes.clone());
            }
        }
        placed.insert(
            name,
            json!({ "x": 0, "y": top, "w": width, "h": height, "title": board.title }),
        );
        top += height + BOARD_GAP;
    }
    let made_at = jiff::Timestamp::from_millisecond(now_ms).unwrap_or_default();
    let order: Vec<Value> = placed
        .keys()
        .map(|name| Value::from(name.as_str()))
        .collect();
    let index = json!({
        "v": 3,
        "createdOnFiles": { "v": 1, "at": js::to_iso_string(made_at) },
        "title": title,
        "launch": { "view": "canvas" },
        "pages": [],
        "boards": placed,
        "order": order,
        "notes": {},
        "designSystems": [],
    });
    let index = format!("{}\n", js::stringify_pretty(&index)).into_bytes();
    let fits = files.len() < MAX_CANVAS_FILES
        && files
            .values()
            .all(|bytes| bytes.len() + index.len() <= DESIGN_UPLOAD_BYTES);
    let index = (DESIGN_CANVAS_INDEX.to_owned(), index);
    let written = [index].into_iter().chain(files);
    fits.then(|| {
        written
            .map(|(path, bytes)| PublishFile { path, bytes })
            .collect()
    })
}
