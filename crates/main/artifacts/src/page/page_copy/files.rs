//! The files a page's copy needs, asked for as the page would, up to a limit on all of them together.

use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use futures_util::{FutureExt, StreamExt, stream};
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::css::{CssPiece, closed_css_text, css_pieces, with_imports_read};
use kangentic_shared_domain::js::trim;
use tokio::sync::OnceCell;
use tokio::time::timeout;
use url::Url;

use super::SerializedPage;
use crate::js::to_number;
use crate::lock;
use crate::page::live_page::PageFiles;

pub(super) const MAX_IMAGES: usize = 80;
const MAX_STYLE_FILES: usize = 80;
/// Every file of a page together.
const MAX_FILE_BYTES: u64 = 30 * 1024 * 1024;
const FILE_TIMEOUT: Duration = Duration::from_secs(10);
const FETCHES_AT_ONCE: usize = 6;
const MAX_IMPORT_DEPTH: usize = 4;

pub(super) struct PageFile {
    pub bytes: Vec<u8>,
    /// Safe to write into a page.
    pub media_type: String,
}

/// A stylesheet of the page with its text at hand, or the `style` of one element.
pub(super) struct ReadStyle {
    pub base: String,
    pub conditions: Vec<String>,
    pub root: f64,
    /// Whether what the page loaded says which of its files were used.
    counted: bool,
    pub pieces: Vec<CssPiece>,
}

pub(super) struct FetchedPage {
    /// The page's sheets, and after them the `style` of each element.
    pub styles: Vec<ReadStyle>,
    pub sheet_count: usize,
    pub files: IndexMap<String, PageFile>,
}

/// `aFewAtATime(items, work)`
async fn a_few_at_a_time<Work: Future<Output = ()>>(
    items: impl IntoIterator<Item = String>,
    work: impl Fn(String) -> Work,
) {
    let work = stream::iter(items)
        .map(work)
        .buffer_unordered(FETCHES_AT_ONCE);
    work.collect::<()>().await;
}

fn has_prefix(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// A file a style names: where it is, and the part of it after the `#`.
pub(super) struct StyleFile {
    pub address: String,
    pub part: String,
}

/// `styleFile(address, base)`: `None` for what is in the page itself, or nowhere.
pub(super) fn style_file(address: &str, base: &str) -> Option<StyleFile> {
    if address.is_empty() || address.starts_with('#') || has_prefix(address, "data:") {
        return None;
    }
    let mut url = Url::parse(base).ok()?.join(address).ok()?;
    let part = url.fragment().filter(|part| !part.is_empty());
    let part = part.map_or_else(String::new, |part| format!("#{part}"));
    url.set_fragment(None);
    Some(StyleFile {
        address: url.into(),
        part,
    })
}

type FontRange = Vec<[Option<u64>; 2]>;

/// `parseInt(text, 16)`. `None` for `NaN`.
fn leading_hex(text: &str) -> Option<u64> {
    let text = trim(text);
    let text = text.strip_prefix('+').unwrap_or(text);
    let text = if has_prefix(text, "0x") {
        &text[2..]
    } else {
        text
    };
    let digits = text.chars().map_while(|character| character.to_digit(16));
    digits.fold(None, |number: Option<u64>, digit| {
        Some(
            number
                .unwrap_or(0)
                .saturating_mul(16)
                .saturating_add(digit.into()),
        )
    })
}

/// `fontRange(text)`: the characters of a `unicode-range`, however they are written.
fn font_range(text: &str) -> FontRange {
    let parts = text.split(',').map(|part| {
        let part = trim(part);
        let part = if has_prefix(part, "u+") {
            &part[2..]
        } else {
            part
        };
        let mut ends = part.split('-');
        let first = ends.next().unwrap_or_default();
        let last = ends.next().unwrap_or(first);
        [
            leading_hex(&first.replace('?', "0")),
            leading_hex(&last.replace('?', "f")),
        ]
    });
    parts.collect()
}

/// `withoutUnusedFontSlices(css, used)`: a font comes in many slices, and the page drew with a few.
#[must_use]
pub fn without_unused_font_slices(css: &str, used_ranges: &[String]) -> String {
    drawn_slices(
        css,
        &used_ranges.iter().map(|range| font_range(range)).collect(),
    )
}

fn drawn_slices(css: &str, used: &HashSet<FontRange>) -> String {
    static FACE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"@font-face\s*\{[^}]*\}", "i"));
    static RANGE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"unicode-range\s*:([^;}]+)", "i"));
    FACE.replace_all_with(css, |found| {
        let face = found.get(0).map_or("", |face| face.as_str());
        let is_used = RANGE
            .group(face, 1)
            .is_none_or(|range| used.contains(&font_range(range)));
        if is_used {
            face.to_owned()
        } else {
            String::new()
        }
    })
}

/// `importConditions(condition)`: what follows the address of an `@import`, as the blocks that say the same.
#[must_use]
pub fn import_conditions(condition: &str) -> Vec<String> {
    static LAYER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^layer(?:\(([^)]*)\))?(?![\w(-])", "i"));
    let mut rest = condition;
    let mut conditions = Vec::new();
    if let Some(layer) = LAYER.captures(rest) {
        let name = layer.get(1).map_or("", |name| name.as_str());
        conditions.push(trim(&format!("@layer {name}")).to_owned());
        rest = trim(&rest[layer.get(0).map_or(0, |layer| layer.end())..]);
    }
    if has_prefix(rest, "supports(") {
        let inside = &rest["supports(".len()..];
        let mut open = 1;
        let end = inside.char_indices().find(|(_, character)| {
            match character {
                '(' => open += 1,
                ')' => open -= 1,
                _ => {}
            }
            open == 0
        });
        // One that is not closed goes on to the end.
        let end = end.map_or(inside.len(), |(end, _)| end);
        conditions.push(format!("@supports ({})", &inside[..end]));
        rest = trim(inside.get(end + 1..).unwrap_or_default());
    }
    if !rest.is_empty() {
        conditions.push(format!("@media {rest}"));
    }
    conditions
}

/// `underConditions(css, conditions)`
pub(super) fn under_conditions(css: String, conditions: &[String]) -> String {
    conditions.iter().rev().fold(css, |inner, condition| {
        format!("{condition} {{\n{inner}\n}}")
    })
}

/// `withImportsRead` with the texts at hand. A future that holds its reader across an await cannot be shown to be
/// `Send`, so the caller lists the imports with it, fetches them, and then writes them in.
pub(crate) fn with_imports(
    sheet: &[CssPiece],
    mut read: impl FnMut(&str, &str) -> String,
) -> Vec<CssPiece> {
    let read = async |address: &str, condition: &str| Ok::<_, Infallible>(read(address, condition));
    match with_imports_read(sheet, read).now_or_never() {
        Some(Ok(pieces)) => pieces,
        // Nothing in it waits.
        None => sheet.to_vec(),
    }
}

/// What is taken for one page.
struct Downloads<'page> {
    files: &'page dyn PageFiles,
    total: AtomicU64,
    used_ranges: HashSet<FontRange>,
    /// Each sheet once, however many sheets import it.
    sheets: Mutex<HashMap<String, Arc<OnceCell<String>>>>,
}

impl Downloads<'_> {
    /// The bytes at an address and their declared type. `None` when it does not answer, or when it is more than
    /// is left.
    async fn download(&self, address: &str) -> Option<(Vec<u8>, Option<String>)> {
        if !has_prefix(address, "http:") && !has_prefix(address, "https:") {
            return None;
        }
        let whole = async {
            let mut answer = self.files.fetch(address).await.ok()?;
            if !answer.ok {
                return None;
            }
            let declared = to_number(answer.content_length.as_deref().unwrap_or_default());
            #[expect(
                clippy::cast_precision_loss,
                reason = "the total stays near 30 MB, and the header is a guess"
            )]
            let is_over = declared.is_some_and(|declared| {
                self.total.load(Ordering::Relaxed) as f64 + declared > MAX_FILE_BYTES as f64
            });
            if is_over {
                return None;
            }
            let mut bytes = Vec::new();
            while let Some(part) = answer.body.next().await.ok()? {
                let length = part.len() as u64;
                if self.total.fetch_add(length, Ordering::Relaxed) + length > MAX_FILE_BYTES {
                    return None;
                }
                bytes.extend(part);
            }
            Some((bytes, answer.content_type))
        };
        timeout(FILE_TIMEOUT, whole).await.ok()?
    }

    /// The text of a sheet, without the font slices the page did not draw with. One that fails is empty.
    async fn sheet_text(&self, address: &str) -> String {
        let sheet = Arc::clone(lock(&self.sheets).entry(address.to_owned()).or_default());
        let text = sheet.get_or_init(|| async {
            let bytes = self.download(address).await.map(|(bytes, _)| bytes);
            let text = String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned();
            drawn_slices(&text, &self.used_ranges)
        });
        text.await.clone()
    }

    /// A sheet with what it imports in it, and its addresses counted from nowhere. `imported_by` are the sheets
    /// on the way to it.
    fn fetched_sheet<'call>(
        &'call self,
        address: String,
        imported_by: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = String> + Send + 'call>> {
        Box::pin(async move {
            let text = self.sheet_text(&address).await;
            let mut chain = imported_by;
            chain.push(address.clone());
            let sheet = css_pieces(&text);
            let mut imports = Vec::new();
            with_imports(&sheet, |imported, condition| {
                imports.push((style_file(imported, &address), import_conditions(condition)));
                String::new()
            });
            let mut read = VecDeque::new();
            for (file, conditions) in imports {
                let file = file.filter(|file| {
                    !chain.contains(&file.address) && chain.len() <= MAX_IMPORT_DEPTH
                });
                read.push_back(match file {
                    Some(file) => {
                        let css = self.fetched_sheet(file.address, chain.clone()).await;
                        under_conditions(css, &conditions)
                    }
                    None => String::new(),
                });
            }
            let mut pieces = with_imports(&sheet, |_, _| read.pop_front().unwrap_or_default());
            for piece in &mut pieces {
                if let CssPiece::Url { address: named } = piece
                    && let Some(file) = style_file(named, &address)
                {
                    *named = file.address + &file.part;
                }
            }
            closed_css_text(&pieces)
        })
    }
}

/// The type a file is written with. A header that is no plain type never reaches the page.
fn media_type(header: Option<&str>) -> String {
    static PLAIN: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^[a-z0-9][a-z0-9.+-]*\/[a-z0-9][a-z0-9.+-]*$", "i"));
    let declared = trim(
        header
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default(),
    );
    let declared = if PLAIN.is_match(declared) {
        declared
    } else {
        "image/png"
    };
    declared.to_owned()
}

fn without_part(address: &str) -> &str {
    address.split('#').next().unwrap_or_default()
}

/// `fetchPageFiles(session, page)`
pub(super) async fn fetch_page_files(files: &dyn PageFiles, page: &SerializedPage) -> FetchedPage {
    let downloads = Downloads {
        files,
        total: AtomicU64::new(0),
        used_ranges: page
            .font_ranges
            .iter()
            .map(|range| font_range(range))
            .collect(),
        sheets: Mutex::default(),
    };

    let unread = page.styles.iter().filter(|style| style.css.is_none());
    let unread: IndexSet<String> = unread.map(|style| style.base.clone()).collect();
    let fetched = Mutex::new(HashMap::new());
    a_few_at_a_time(unread, async |address| {
        let css = downloads.fetched_sheet(address.clone(), Vec::new()).await;
        lock(&fetched).insert(address, css);
    })
    .await;
    let fetched = fetched.into_inner().unwrap_or_default();

    let sheets = page.styles.iter().map(|style| {
        let css = style.css.as_ref().or_else(|| fetched.get(&style.base));
        ReadStyle {
            base: style.base.clone(),
            conditions: style.conditions.clone(),
            root: style.root,
            counted: style.css.is_some(),
            pieces: css.map(|css| css_pieces(css)).unwrap_or_default(),
        }
    });
    let attributes = page.attribute_styles.iter().map(|css| ReadStyle {
        base: page.base.clone(),
        conditions: Vec::new(),
        root: 0.0,
        counted: true,
        pieces: css_pieces(css),
    });
    let styles: Vec<ReadStyle> = sheets.chain(attributes).collect();

    let loaded = page.loaded.as_ref();
    let loaded: Option<HashSet<&str>> =
        loaded.map(|loaded| loaded.iter().map(|address| without_part(address)).collect());
    let mut style_files = IndexSet::new();
    for style in &styles {
        for piece in &style.pieces {
            let CssPiece::Url { address } = piece else {
                continue;
            };
            let Some(file) = style_file(address, &style.base) else {
                continue;
            };
            let was_loaded = |loaded: &HashSet<&str>| loaded.contains(file.address.as_str());
            if style_files.len() < MAX_STYLE_FILES
                && (!style.counted || loaded.as_ref().is_none_or(was_loaded))
            {
                style_files.insert(file.address);
            }
        }
    }

    let images = page.images.iter().take(MAX_IMAGES).cloned();
    let wanted: IndexSet<String> = images.chain(style_files).collect();
    let taken = Mutex::new(IndexMap::new());
    a_few_at_a_time(wanted, async |address| {
        if downloads.total.load(Ordering::Relaxed) >= MAX_FILE_BYTES {
            return;
        }
        if let Some((bytes, header)) = downloads.download(&address).await {
            let media_type = media_type(header.as_deref());
            lock(&taken).insert(address, PageFile { bytes, media_type });
        }
    })
    .await;
    FetchedPage {
        sheet_count: page.styles.len(),
        styles,
        files: taken.into_inner().unwrap_or_default(),
    }
}
