//! A board as it is drawn, made into files with nothing left to run: one sheet, one piece of markup, and each
//! picture and font beside them. A board that does more than draw itself once keeps its own page.

use std::collections::{HashMap, VecDeque};
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use futures_util::future::try_join_all;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::{FlatBoard, HtmlAttribute, PublishFile};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_agent_launch::css::{CssPiece, closed_css_text, css_pieces, css_text};
use kangentic_artifact_viewer::board_script::board_height_reporter;
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use kangentic_shared_domain::js::{decode_uri_component, encode_uri_component, trim};
use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;
use url::Url;

use crate::drawn_boards::{DrawnBoard, DrawnScript, ReadBoard, board_token_pattern};
use crate::error::{ArtifactError, Result, failed};
use crate::lock;
use crate::originals::brought::from_base64;
use crate::page_copy::files::with_imports;

/// A sheet that imports itself, through any number of others, stops here.
const MAX_IMPORT_DEPTH: usize = 8;
/// Where an address points that reaches nothing in the view. It reaches nothing here either.
const NO_FILE: &str = "./files/none";

/// The files of a version, by their paths.
#[async_trait]
pub trait BoardSource: Send + Sync {
    /// `None` for a file that is not there.
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>>;
}

pub struct FlatBoardInput<'input> {
    pub title: &'input str,
    pub width: f64,
    pub read: &'input ReadBoard,
    /// The word that marked the tokens of the read.
    pub nonce: &'input str,
    pub files: &'input dyn BoardSource,
}

/// Why a board did not become files.
enum Stopped {
    KeepsItsPage,
    Failed(ArtifactError),
}

impl From<ArtifactError> for Stopped {
    fn from(error: ArtifactError) -> Self {
        Self::Failed(error)
    }
}

type Flat<T> = Result<T, Stopped>;

fn extension_of(media_type: &str) -> Option<&'static str> {
    Some(match media_type {
        "image/png" => ".png",
        "image/jpeg" | "image/jpg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/avif" => ".avif",
        "image/svg+xml" => ".svg",
        "font/woff2" | "application/font-woff2" | "application/x-font-woff2" => ".woff2",
        "font/woff" | "application/font-woff" | "application/x-font-woff" => ".woff",
        "font/ttf" | "application/x-font-ttf" | "application/x-font-truetype" => ".ttf",
        "font/otf" | "application/x-font-opentype" => ".otf",
        _ => return None,
    })
}

fn is_data(address: &str) -> bool {
    address
        .get(.."data:".len())
        .is_some_and(|start| start.eq_ignore_ascii_case("data:"))
}

/// `percentDecoded(text)`: `%41` as a byte, and everything else as it is.
fn percent_decoded(text: &str) -> Vec<u8> {
    let digit = |byte: Option<&u8>| byte.and_then(|byte| char::from(*byte).to_digit(16));
    let mut left = text.as_bytes();
    let mut decoded = Vec::with_capacity(left.len());
    while let Some((&byte, rest)) = left.split_first() {
        let escaped = (byte == b'%')
            .then(|| Some(digit(rest.first())? * 16 + digit(rest.get(1))?))
            .flatten()
            .and_then(|byte| u8::try_from(byte).ok());
        decoded.push(escaped.unwrap_or(byte));
        left = if escaped.is_some() { &rest[2..] } else { rest };
    }
    decoded
}

struct DataAddress {
    media_type: String,
    bytes: Vec<u8>,
}

/// `dataAddress(address)`: what a `data:` address holds, or `None` when it is not one.
fn data_address(address: &str) -> Option<DataAddress> {
    let (head, body) = address.split_once(',').filter(|_| is_data(address))?;
    let parts = head["data:".len()..].split(';');
    let mut parts = parts.map(|part| trim(part).to_lowercase());
    let media_type = parts.next().unwrap_or_default();
    let bytes = percent_decoded(body);
    let bytes = if parts.any(|parameter| parameter == "base64") {
        from_base64(
            &bytes
                .iter()
                .map(|byte| char::from(*byte))
                .collect::<String>(),
        )
    } else {
        bytes
    };
    Some(DataAddress { media_type, bytes })
}

/// A file of the version that an address names, and what follows it from the `#` on.
struct Served {
    file: String,
    hash: String,
}

/// The files that one board needs beside it.
struct BoardFiles<'board> {
    board_address: &'board str,
    source: &'board dyn BoardSource,
    /// `/a/<token>/<version>/` on the server the board came from.
    root: String,
    origin: String,
    by_path: Mutex<IndexMap<String, Vec<u8>>>,
    /// Where each file of the version went. On a host a read is a round trip, so each is read once.
    kept: Mutex<HashMap<String, Arc<OnceCell<Option<String>>>>>,
}

impl<'board> BoardFiles<'board> {
    fn new(board_address: &'board str, source: &'board dyn BoardSource) -> Result<Self> {
        let address = Url::parse(board_address).map_err(|_| failed("Invalid URL"))?;
        let origin = address.origin().ascii_serialization();
        let folder: Vec<&str> = address.path().split('/').take(4).collect();
        Ok(Self {
            board_address,
            source,
            root: format!("{origin}{}/", folder.join("/")),
            origin,
            by_path: Mutex::default(),
            kept: Mutex::default(),
        })
    }

    /// The version's file that `address` names from `base`, or `None` for an address anywhere else.
    fn served(&self, address: &str, base: &str) -> Option<Served> {
        let mut url = Url::parse(base).ok()?.join(address).ok()?;
        let hash = url.fragment().filter(|hash| !hash.is_empty());
        let hash = hash.map_or_else(String::new, |hash| format!("#{hash}"));
        url.set_fragment(None);
        url.set_query(None);
        let file = decode_uri_component(url.as_str().strip_prefix(&self.root)?)?;
        Some(Served { file, hash })
    }

    fn address_of(&self, file: &str) -> String {
        let parts: Vec<String> = file.split('/').map(encode_uri_component).collect();
        self.root.clone() + &parts.join("/")
    }

    fn keep(&self, bytes: Vec<u8>, extension: &str) -> String {
        let hash = bytes_to_hex(&Sha256::digest(&bytes)[..8]);
        let path = format!("files/{hash}{extension}");
        let address = format!("./{path}");
        lock(&self.by_path).insert(path, bytes);
        address
    }

    /// Where the version's file went, or `None` when it is not there.
    async fn kept_file(&self, file: &str) -> Result<Option<String>> {
        let kept = Arc::clone(lock(&self.kept).entry(file.to_owned()).or_default());
        let address = kept.get_or_try_init(|| async {
            let bytes = self.source.read(file).await?;
            let extension = Platform::Linux.extname(file).to_lowercase();
            Ok::<_, ArtifactError>(bytes.map(|bytes| self.keep(bytes, &extension)))
        });
        address.await.cloned()
    }

    /// Where `address` points once the board is flat.
    async fn moved(&self, address: &str, base: &str) -> Flat<String> {
        let written = trim(address);
        if written.is_empty() || written.starts_with('#') {
            return Ok(written.to_owned());
        }
        if is_data(written) {
            let (address, hash) = written.split_at(written.find('#').unwrap_or(written.len()));
            let data = data_address(address).filter(|data| !data.bytes.is_empty());
            let Some(data) = data else {
                return Ok(NO_FILE.to_owned());
            };
            let extension = extension_of(&data.media_type).ok_or(Stopped::KeepsItsPage)?;
            return Ok(self.keep(data.bytes, extension) + hash);
        }
        // The view loads nothing from anywhere else, so a copy that did would not be the board.
        let Some(served) = self.served(written, base) else {
            return Ok(NO_FILE.to_owned());
        };
        let kept = self.kept_file(&served.file).await?;
        Ok(kept.map_or_else(|| NO_FILE.to_owned(), |kept| kept + &served.hash))
    }

    /// Everything in it is asked for at once, as in the original, which decides the order of the files.
    async fn moved_pieces(&self, pieces: Vec<CssPiece>, base: &str) -> Flat<Vec<CssPiece>> {
        try_join_all(pieces.into_iter().map(async |piece| match piece {
            CssPiece::Url { address } => Ok(CssPiece::Url {
                address: self.moved(&address, base).await?,
            }),
            other => Ok(other),
        }))
        .await
    }

    /// `flatSheet(css, base, files, depth)`: one sheet with its imports read in, each address moved and its
    /// `@charset` dropped.
    fn flat_sheet<'call>(
        &'call self,
        css: String,
        base: String,
        depth: usize,
    ) -> Pin<Box<dyn Future<Output = Flat<String>> + Send + 'call>> {
        Box::pin(async move {
            refuse_named_by_string(&css)?;
            let sheet = css_pieces(&css);
            let mut imports = Vec::new();
            with_imports(&sheet, |address, condition| {
                imports.push((address.to_owned(), condition.to_owned()));
                String::new()
            });
            let mut read = VecDeque::new();
            for (address, condition) in imports {
                static NOT_FLAT: LazyLock<JsRegex> =
                    LazyLock::new(|| JsRegex::new(r"\b(layer|supports)\b", "i"));
                if NOT_FLAT.is_match(&condition) {
                    return Err(Stopped::KeepsItsPage);
                }
                let imported = self.linked_sheet(&address, &base, depth + 1).await?;
                read.push_back(if condition.is_empty() {
                    imported
                } else {
                    format!("@media {condition}{{{imported}}}")
                });
            }
            let pieces = with_imports(&sheet, |_, _| read.pop_front().unwrap_or_default());
            Ok(closed_css_text(&self.moved_pieces(pieces, &base).await?))
        })
    }

    /// `linkedSheet(address, base, files, depth)`: one of the version's files, or nothing, because the view loads
    /// no other.
    async fn linked_sheet(&self, address: &str, base: &str, depth: usize) -> Flat<String> {
        if depth > MAX_IMPORT_DEPTH {
            return Ok(String::new());
        }
        if let Some(data) = data_address(address) {
            let css = String::from_utf8_lossy(&data.bytes).into_owned();
            return self.flat_sheet(css, base.to_owned(), depth).await;
        }
        let Some(served) = self.served(address, base) else {
            return Ok(String::new());
        };
        let Some(bytes) = self.source.read(&served.file).await? else {
            return Ok(String::new());
        };
        let text = String::from_utf8_lossy(&bytes);
        let css = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
        self.flat_sheet(css, self.address_of(&served.file), depth)
            .await
    }

    /// `flatDeclarations(declarations, files)`: the text of a `style`, or a computed value.
    async fn flat_declarations(&self, declarations: &str) -> Flat<String> {
        refuse_named_by_string(declarations)?;
        let pieces = self.moved_pieces(css_pieces(declarations), self.board_address);
        Ok(css_text(&pieces.await?))
    }

    /// `reacts(scripts, files)`: whether a script does more than build the picture. The one that the server adds
    /// does not count.
    async fn reacts(&self, scripts: &[DrawnScript]) -> Result<bool> {
        /// It answers the person, or keeps the board moving, so a copy taken once is not the board.
        static REACTIVE: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(
                r"addEventListener|\.on[a-z]+\s*=[^=]|requestAnimationFrame|setInterval|setTimeout|Observer\s*\(|\.animate\s*\(|\bimport\b",
                "",
            )
        });
        static HELD: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^(data|blob):", "i"));
        let reporter = board_height_reporter(&self.origin, true);
        for DrawnScript { source, text } in scripts {
            let Some(source) = source else {
                let written = trim(text);
                let is_reporter = !written.is_empty() && reporter.contains(written);
                if !is_reporter && REACTIVE.is_match(text) {
                    return Ok(true);
                }
                continue;
            };
            if HELD.is_match(trim(source)) {
                return Ok(true);
            }
            // The view runs no script from anywhere else.
            let Some(served) = self.served(source, self.board_address) else {
                continue;
            };
            let script = self.source.read(&served.file).await?;
            if script.is_some_and(|script| REACTIVE.is_match(&String::from_utf8_lossy(&script))) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn flat_attributes(&self, attributes: &[HtmlAttribute]) -> Flat<Vec<HtmlAttribute>> {
        try_join_all(attributes.iter().map(async |(name, value)| {
            let value = if name.to_lowercase() == "style" {
                self.flat_declarations(value).await?
            } else {
                value.clone()
            };
            Ok((name.clone(), value))
        }))
        .await
    }
}

/// A picture named by a bare string, which only a full parser tells from any other string.
fn refuse_named_by_string(css: &str) -> Flat<()> {
    static NAMED: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"image-set\(\s*["']"#, "i"));
    if NAMED.is_match(css) {
        return Err(Stopped::KeepsItsPage);
    }
    Ok(())
}

async fn flatten(input: &FlatBoardInput<'_>, board: &DrawnBoard) -> Flat<FlatBoard> {
    let files = BoardFiles::new(&input.read.address, input.files)?;
    if board.needs_its_page || files.reacts(&board.scripts).await? {
        return Err(Stopped::KeepsItsPage);
    }

    let mut sheets = Vec::new();
    for style in &board.styles {
        let css = match &style.href {
            Some(href) => files.linked_sheet(href, files.board_address, 0).await?,
            None => {
                let css = style.css.clone().unwrap_or_default();
                files
                    .flat_sheet(css, files.board_address.to_owned(), 0)
                    .await?
            }
        };
        if trim(&css).is_empty() {
            continue;
        }
        let media = trim(&style.media);
        sheets.push(if media.is_empty() || media.to_lowercase() == "all" {
            css
        } else {
            format!("@media {media}{{{css}}}")
        });
    }

    let mut references = Vec::new();
    for reference in &board.references {
        references.push(escape_html(
            &files.moved(reference, files.board_address).await?,
        ));
    }
    let mut styles = Vec::new();
    for declarations in &board.inline_styles {
        styles.push(escape_html(&files.flat_declarations(declarations).await?));
    }
    let html = board_token_pattern(input.nonce).replace_all_with(&board.html, |token| {
        let part = |index| token.get(index).map_or("", |part| part.as_str());
        let written = if part(1) == "style" {
            &styles
        } else {
            &references
        };
        let index = part(2).parse::<usize>().ok();
        let value = index.and_then(|index| written.get(index));
        value.map_or_else(|| part(0).to_owned(), Clone::clone)
    });

    let root_attributes = files.flat_attributes(&board.root_attributes).await?;
    let body_attributes = files.flat_attributes(&board.body_attributes).await?;
    let body_background = match &board.body_background {
        Some(background) => Some(files.flat_declarations(background).await?),
        None => None,
    };
    let kept = files.by_path.into_inner().unwrap_or_default();
    Ok(FlatBoard {
        title: input.title.to_owned(),
        width: input.width,
        height: input.read.height,
        root_attributes,
        body_attributes,
        root_font_size: board.root_font_size.clone(),
        body_background,
        plain_white: board.plain_white,
        css: sheets.join("\n"),
        html,
        files: kept
            .into_iter()
            .map(|(path, bytes)| PublishFile { path, bytes })
            .collect(),
    })
}

/// `flatBoard(input)`: the board as flat files. `None` when it reacts, keeps moving, or holds what only its own
/// page can show.
///
/// # Errors
/// When a file of the version cannot be read.
pub async fn flat_board(input: &FlatBoardInput<'_>) -> Result<Option<FlatBoard>> {
    let Some(board) = &input.read.board else {
        return Ok(None);
    };
    match flatten(input, board).await {
        Ok(board) => Ok(Some(board)),
        Err(Stopped::KeepsItsPage) => Ok(None),
        Err(Stopped::Failed(error)) => Err(error),
    }
}
