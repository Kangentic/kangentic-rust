//! A copied page written out: as one file, or as a design kit whose files stand beside it.

use std::collections::HashMap;
use std::sync::LazyLock;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_agent_launch::css::{CssPiece, css_pieces, css_text};
use kangentic_i18n::t;
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use kangentic_shared_domain::js::trim;
use regex::{Captures, Regex};
use sha2::{Digest, Sha256};
use url::Url;

use super::SerializedPage;
use super::files::{
    FetchedPage, MAX_IMAGES, PageFile, fetch_page_files, style_file, under_conditions,
};
use crate::design_kit::PageKit;
use crate::design_kit::kit_folders::{KIT_ASSETS_FOLDER, KIT_FOLDER_FROM_BOARD, KIT_STYLES_FILE};
use crate::page::live_page::PageFiles;
use crate::page::markup_lines::markup_lines;

#[expect(
    clippy::expect_used,
    reason = "the patterns are constants, and the tests use every one"
)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a pattern in the source is valid")
}

/// What a box says that stands in the place of an embedded page.
fn left_out_text(host: &str) -> String {
    if host.is_empty() {
        t!("Embedded content was not copied")
    } else {
        t!("Embedded content was not copied ({host})", host = host)
    }
}

/// `writtenStyles(fetched, addressOf)`: each style with the new address of its files. `address_of` is given the
/// place of the style. A file that was not taken becomes an empty one.
fn written_styles(
    fetched: &FetchedPage,
    address_of: impl Fn(&str, usize) -> Option<String>,
) -> Vec<String> {
    // The copy runs nothing, so no element of its own is ever defined. The script marks them.
    static DEFINED: LazyLock<Regex> = LazyLock::new(|| pattern(r":defined(?-u:\b)"));
    let written = fetched.styles.iter().enumerate().map(|(place, style)| {
        let pieces: Vec<CssPiece> = style
            .pieces
            .iter()
            .map(|piece| match piece {
                CssPiece::Text { text } => CssPiece::Text {
                    text: DEFINED
                        .replace_all(text, ":not(.kng-undefined)")
                        .into_owned(),
                },
                CssPiece::Url { address } => match style_file(address, &style.base) {
                    None => piece.clone(),
                    Some(file) => CssPiece::Url {
                        address: address_of(&file.address, place)
                            .map_or_else(|| "data:,".to_owned(), |written| written + &file.part),
                    },
                },
                CssPiece::String { .. } | CssPiece::Comment => piece.clone(),
            })
            .collect();
        under_conditions(css_text(&pieces), &style.conditions)
    });
    written.collect()
}

/// Puts the styles and pictures in the place of their tokens, all in one pass, so that nothing in them is taken
/// for a token.
struct TokenFiller<'page, AddressOf, RootStyles> {
    page: &'page SerializedPage,
    /// Each sheet as it is written.
    sheets: Vec<String>,
    /// The sheets of the page and of each shadow root, by the bits of its number.
    sheet_texts: HashMap<u64, String>,
    attribute_texts: Vec<String>,
    /// The new address of a file. The second value says whether a file of styles names it.
    address_of: AddressOf,
    /// The tag for the styles of the page itself.
    root_styles: RootStyles,
}

impl<'page, AddressOf, RootStyles> TokenFiller<'page, AddressOf, RootStyles>
where
    AddressOf: Fn(&str, bool) -> Option<String>,
    RootStyles: Fn(&str) -> String,
{
    fn new(
        page: &'page SerializedPage,
        fetched: &FetchedPage,
        address_of: AddressOf,
        root_styles: RootStyles,
    ) -> Self {
        static STYLE_END: LazyLock<Regex> = LazyLock::new(|| pattern("(?i-u)</(style)"));
        let mut sheets = written_styles(fetched, |address, place| {
            let is_in_sheet_file = place < fetched.sheet_count && fetched.styles[place].root == 0.0;
            address_of(address, is_in_sheet_file)
        });
        let attributes = sheets.split_off(fetched.sheet_count);
        let mut sheet_texts = HashMap::<u64, String>::new();
        for (style, sheet) in fetched.styles.iter().zip(&sheets) {
            let text = sheet_texts.entry(root_key(style.root)).or_default();
            text.push_str(&STYLE_END.replace_all(sheet, r"<\/$1"));
            text.push('\n');
        }
        let attribute_texts = attributes
            .iter()
            .map(|text| text.replace('&', "&amp;").replace('"', "&quot;"))
            .collect();
        Self {
            page,
            sheets,
            sheet_texts,
            attribute_texts,
            address_of,
            root_styles,
        }
    }

    fn fill(&self, html: &str) -> String {
        static PLACES: LazyLock<Regex> = LazyLock::new(|| {
            pattern(concat!(
                r#""kng-(?<kind>image|style)-(?<number>[0-9]+)""#,
                r#"|<style data-kng="(?<root>[0-9]+)"></style>"#,
                r#"|(?<box><div data-kangentic-left-out="(?<host>[^"]*)"[^>]*>)</div>"#,
            ))
        });
        PLACES
            .replace_all(html, |found: &Captures<'_>| self.filled(found))
            .into_owned()
    }

    fn filled(&self, found: &Captures<'_>) -> String {
        let group = |name: &str| found.name(name).map(|group| group.as_str());
        if let Some(open) = group("box") {
            let text = left_out_text(group("host").unwrap_or_default());
            return format!("{open}{}</div>", escape_html(&text));
        }
        if let Some(root) = group("root") {
            let root = root.parse().unwrap_or(f64::INFINITY);
            let text = self.sheet_texts.get(&root_key(root));
            let text = text.map_or("", String::as_str);
            return if root == 0.0 {
                (self.root_styles)(text)
            } else {
                format!("<style>{text}</style>")
            };
        }
        let token = &found[0];
        // A number too large to be a place is no place.
        let place = group("number").and_then(|number| number.parse::<usize>().ok());
        let Some(place) = place else {
            return token.to_owned();
        };
        if group("kind") == Some("style") {
            let text = self.attribute_texts.get(place);
            return text.map_or_else(|| token.to_owned(), |text| format!("\"{text}\""));
        }
        let Some(image) = self.page.images.get(place) else {
            return token.to_owned();
        };
        let address = (place < MAX_IMAGES).then(|| (self.address_of)(image, false));
        format!("\"{}\"", address.flatten().unwrap_or_default())
    }
}

/// The two zeros are one place.
fn root_key(root: f64) -> u64 {
    if root == 0.0 { 0 } else { root.to_bits() }
}

/// `inlineFiles(session, page)`: the page as one file, with its pictures and fonts written into it.
pub async fn inline_files(files: &dyn PageFiles, page: &SerializedPage) -> String {
    let fetched = fetch_page_files(files, page).await;
    let data_urls: HashMap<&str, String> = fetched
        .files
        .iter()
        .map(|(address, file)| {
            let encoded = BASE64_STANDARD.encode(&file.bytes);
            let written = format!("data:{};base64,{encoded}", file.media_type);
            (address.as_str(), written)
        })
        .collect();
    let address_of = |address: &str, _: bool| data_urls.get(address).cloned();
    TokenFiller::new(page, &fetched, address_of, |text| {
        format!("<style>{text}</style>")
    })
    .fill(&page.html)
}

const EXTENSION_BY_TYPE: [(&str, &str); 15] = [
    ("image/png", ".png"),
    ("image/jpeg", ".jpg"),
    ("image/gif", ".gif"),
    ("image/webp", ".webp"),
    ("image/avif", ".avif"),
    ("image/svg+xml", ".svg"),
    ("image/x-icon", ".ico"),
    ("image/vnd.microsoft.icon", ".ico"),
    ("font/woff2", ".woff2"),
    ("font/woff", ".woff"),
    ("font/ttf", ".ttf"),
    ("font/otf", ".otf"),
    ("application/font-woff", ".woff"),
    ("application/font-woff2", ".woff2"),
    ("application/x-font-ttf", ".ttf"),
];

/// `assetName(address, file)`: a name that says what is in the file, so that two copies of one are one file.
fn asset_name(address: &str, file: &PageFile) -> String {
    static EXTENSION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.[a-z0-9]+$", "i"));
    let name = bytes_to_hex(&Sha256::digest(&file.bytes)[..8]);
    let media_type = file.media_type.to_ascii_lowercase();
    let by_type = EXTENSION_BY_TYPE
        .iter()
        .find(|(known, _)| *known == media_type);
    let by_address = || {
        let url = Url::parse(address).ok()?;
        let extension = EXTENSION.group(url.path(), 0)?.to_lowercase();
        EXTENSION_BY_TYPE
            .iter()
            .find(|(_, known)| *known == extension)
    };
    let extension = by_type.or_else(by_address);
    name + extension.map_or(".bin", |(_, extension)| extension)
}

/// `oneRulePerLine(css)`: a stylesheet an agent can search by line.
#[must_use]
pub fn one_rule_per_line(css: &str) -> String {
    static RULE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\}\s*", ""));
    static EMPTY_LINES: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?:\n[ \t]*)+\n"));
    let mut pieces = css_pieces(css);
    for piece in &mut pieces {
        if let CssPiece::Text { text } = piece {
            *text = RULE_END.replace_all_with(text, |_| "}\n".to_owned());
        }
    }
    EMPTY_LINES
        .replace_all(&css_text(&pieces), "\n")
        .into_owned()
}

/// `kitFromPage(session, page)`: the page as a design kit, with its files beside it.
pub async fn kit_from_page(files: &dyn PageFiles, page: &SerializedPage) -> PageKit {
    let mut fetched = fetch_page_files(files, page).await;
    let mut names = HashMap::new();
    let mut assets = IndexMap::new();
    for (address, file) in std::mem::take(&mut fetched.files) {
        let name = asset_name(&address, &file);
        names.insert(address, name.clone());
        assets.insert(name, file.bytes);
    }
    let address_of = |address: &str, is_in_sheet_file: bool| {
        let name = names.get(address)?;
        Some(if is_in_sheet_file {
            format!("{KIT_ASSETS_FOLDER}/{name}")
        } else {
            format!("{KIT_FOLDER_FROM_BOARD}/{KIT_ASSETS_FOLDER}/{name}")
        })
    };
    let link = |_: &str| {
        format!(r#"<link rel="stylesheet" href="{KIT_FOLDER_FROM_BOARD}/{KIT_STYLES_FILE}">"#)
    };
    let filler = TokenFiller::new(page, &fetched, address_of, link);
    let sheets = fetched
        .styles
        .iter()
        .zip(&filler.sheets)
        .filter(|(style, _)| style.root == 0.0)
        .map(|(_, sheet)| trim(&one_rule_per_line(sheet)).to_owned())
        .filter(|sheet| !sheet.is_empty())
        .collect();
    let markup = |html: &str| markup_lines(&filler.fill(html));
    let fragments = page.fragments.iter().flatten();
    let fragments = fragments
        .map(|fragment| fragment.as_deref().map(markup))
        .collect();
    PageKit {
        sheets,
        page: markup(&page.html),
        fragments,
        assets,
    }
}
