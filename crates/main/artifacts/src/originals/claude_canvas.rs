//! A design canvas of claude.ai as a canvas of this app. claude.ai draws only the boards in view, so each other
//! board is asked for by its address, and copied out of its own frame.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use crate::board_script::before_body_end;
use futures_util::future::join_all;
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_i18n::{Message, Text, msg, t, text};
use kangentic_shared_content::artifacts::canvas_manifest::{
    CanvasBoard, CanvasManifest, MAX_BOARD_TITLE_LENGTH, MAX_CANVAS_BOARDS, PAGE_ENTRY_FILE,
    validate_canvas_manifest,
};
use kangentic_shared_content::artifacts::local_artifacts::{
    MAX_ARTIFACT_FILE_BYTES, MAX_ARTIFACT_VERSION_BYTES,
};
use kangentic_shared_domain::js::{is_space, round, trim};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::time::{Instant, sleep, timeout};

use super::claude::{ClaudeLayoutAssumption, ClaudeLayoutReports};
use super::file::wrapper_page;
use crate::canvas::canvas_manifest_file::{allowed_board_width, canvas_manifest_file};
use crate::error::{Result, failed, refused};
use crate::js::cut;
use crate::page::live_page::{LivePage, PageFrame, SnapshotPage, frames_below, within};
use crate::page::page_copy::saved_frame;
use crate::store::ArtifactFileInput;

const DEFAULT_BOARD_WIDTH: f64 = 1280.0;
const MAX_BOARD_HEIGHT: f64 = 20_000.0;
const BOARD_FILE_ENDING: &str = ".dc.html";
const LIST_FETCH_TIMEOUT: Duration = Duration::from_secs(5);
const MARKUP_WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(250);
const FRAME_ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const BOARD_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// How long after the last board came up the next one is asked for.
const MOUNT_QUIET: Duration = Duration::from_secs(4);
const ADDRESSED_BOARD_WAIT: Duration = Duration::from_secs(8);
const READ_BASE: Duration = Duration::from_secs(20);
const READ_PER_BOARD: Duration = Duration::from_secs(3);
const READ_MAX: Duration = Duration::from_secs(150);

// claude.ai's page runs these, so they stay JavaScript.
/// Fetches the canvas's own list of its boards.
pub const READ_LIST_SCRIPT: &str = include_str!("../scripts/canvas-list.js").trim_ascii_end();
/// The boards that are on the page.
pub const READ_MARKUP_SCRIPT: &str = include_str!("../scripts/canvas-markup.js").trim_ascii_end();
/// Which board a frame is, and whether it is drawn.
pub const READ_FRAME_SCRIPT: &str = include_str!("../scripts/canvas-frame.js").trim_ascii_end();
/// Takes claude.ai's editor out of the copy of a board.
pub const LEAVE_OUT_EDITOR_SCRIPT: &str =
    concat!("\n", include_str!("../scripts/canvas-leave-out-editor.js"));

/// A board of the canvas on claude.ai.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaudeBoard {
    pub file: String,
    pub title: String,
    pub width: Number,
    pub height: Option<Number>,
}

/// A board as the page marks it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkedBoard {
    pub file: String,
    pub title: String,
    pub width: Option<Number>,
    pub height: Option<Number>,
}

/// `sizeOf(value)`
fn size_of(value: Option<&Value>) -> Option<f64> {
    value?.as_f64().filter(|size| *size > 0.0).map(round)
}

/// `boardTitle(...candidates)`: the first that is some text.
fn board_title<'title>(candidates: impl IntoIterator<Item = Option<&'title str>>) -> String {
    let clean = |candidate: &str| {
        let words =
            candidate.split(|character: char| character.is_control() || is_space(character));
        let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
        trim(&cut(&words.join(" "), MAX_BOARD_TITLE_LENGTH)).to_owned()
    };
    let mut titles = candidates.into_iter().flatten().map(clean);
    titles
        .find(|title| !title.is_empty())
        .unwrap_or_else(|| "Board".to_owned())
}

fn without_board_ending(file: &str) -> &str {
    let start = file.len().checked_sub(BOARD_FILE_ENDING.len());
    start
        .and_then(|start| file.split_at_checked(start))
        .filter(|(_, ending)| ending.eq_ignore_ascii_case(BOARD_FILE_ENDING))
        .map_or(file, |(stem, _)| stem)
}

/// `canvasBoardList(manifest, marked)`: the boards in the canvas's order, page by page, and after them those only
/// the page shows.
#[must_use]
pub fn canvas_board_list(manifest: &Value, marked: &[MarkedBoard]) -> Vec<ClaudeBoard> {
    let none = Map::new();
    let listed = manifest["boards"].as_object().unwrap_or(&none);
    let list = |name: &str| {
        manifest[name]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let page_ids: Vec<Option<&Value>> = list("pages").iter().map(|page| page.get("id")).collect();
    let marked: IndexMap<&str, &MarkedBoard> = marked
        .iter()
        .map(|board| (board.file.as_str(), board))
        .collect();

    let ordered = list("order").iter().filter_map(Value::as_str);
    let files: IndexSet<&str> = ordered
        .filter(|file| listed.contains_key(*file))
        .chain(listed.keys().map(String::as_str))
        .chain(marked.keys().copied())
        .collect();
    let mut boards: Vec<(usize, ClaudeBoard)> = files
        .into_iter()
        .map(|file| {
            let entry = listed.get(file).unwrap_or(&Value::Null);
            let page = entry.get("page").filter(|page| page.is_string());
            // A page nobody lists is the first.
            let page = page.and_then(|page| page_ids.iter().position(|id| *id == Some(page)));
            let shown = marked.get(file);
            let shown_size = |size: Option<Number>| size.map(Number::get);
            let width = size_of(entry.get("w"))
                .or_else(|| shown_size(shown?.width))
                .unwrap_or(DEFAULT_BOARD_WIDTH);
            let height = size_of(entry.get("h")).or_else(|| shown_size(shown?.height));
            let titles = [
                entry.get("title").and_then(Value::as_str),
                shown.map(|shown| shown.title.as_str()),
                Some(without_board_ending(file)),
            ];
            let board = ClaudeBoard {
                file: file.to_owned(),
                title: board_title(titles),
                width: Number::new(allowed_board_width(width)),
                height: height.map(|height| Number::new(height.min(MAX_BOARD_HEIGHT))),
            };
            (page.unwrap_or(0), board)
        })
        .collect();
    boards.sort_by_key(|(page, _)| *page);
    boards.into_iter().map(|(_, board)| board).collect()
}

/// `boardSlug(file)`: a board's name in claude.ai's addresses.
#[must_use]
pub fn board_slug(file: &str) -> String {
    let name = without_board_ending(file).to_lowercase();
    let words = name.split(|character: char| !matches!(character, 'a'..='z' | '0'..='9'));
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join("-")
}

fn board_file_name(index: usize) -> String {
    if index == 0 {
        PAGE_ENTRY_FILE.to_owned()
    } else {
        format!("board-{:02}.html", index + 1)
    }
}

/// The page in the place of a board that is not here.
fn notice_page(title: &str, reason: &Text) -> Vec<u8> {
    let next_step = t!(
        "{playButton} opens the canvas on claude.ai.",
        playButton = t!("Play")
    );
    let body = format!(
        r#"<div class="link">{}<br><br>{}</div>"#,
        escape_html(&reason.show()),
        escape_html(&next_step)
    );
    wrapper_page(title, &body)
}

const NOT_READ: Message =
    msg!("This board could not be copied. claude.ai did not show it in time.");
const TOO_LARGE: Message = msg!("This board could not be copied. It is larger than 25 MB.");
const NO_ROOM: Message =
    msg!("This board could not be copied. The boards before it fill the 80 MB a copy may hold.");

/// All of them, or as many as leave a place for the board that says how many are left out.
fn boards_to_read(boards: &[ClaudeBoard]) -> &[ClaudeBoard] {
    if boards.len() > MAX_CANVAS_BOARDS {
        &boards[..MAX_CANVAS_BOARDS - 1]
    } else {
        boards
    }
}

/// The page of each board that was read, by the board's file. `None` for one that is too large.
pub type BoardPages = HashMap<String, Option<String>>;

/// `canvasOriginalFiles(boards, pages, listRead)`: a file for each board, and the list of them. A board that is
/// not here says why in its place.
///
/// # Errors
/// When there is no board at all.
pub fn canvas_original_files(
    boards: &[ClaudeBoard],
    pages: &BoardPages,
    list_was_read: bool,
) -> Result<Vec<ArtifactFileInput>> {
    let entries = boards_to_read(boards);
    let left_out = boards.len() - entries.len();
    let notice = if left_out > 0 {
        Some((
            text!(
                "{leftOut, plural, one {# more board} other {# more boards}}",
                leftOut = left_out
            ),
            text!(
                "{leftOut, plural, one {This canvas has # more board than a copy can hold.} other {This canvas has # more boards than a copy can hold.}}",
                leftOut = left_out
            ),
        ))
    } else if !list_was_read && entries.len() < MAX_CANVAS_BOARDS {
        Some((
            msg!("Other pages").into(),
            msg!("The list of this canvas's boards could not be read, so a board on another of its pages is not here.").into(),
        ))
    } else {
        None
    };

    // Room is kept for a notice in the place of every board.
    let notices = entries
        .iter()
        .map(|entry| notice_page(&entry.title, &NO_ROOM.into()).len() as u64);
    let mut room = (MAX_ARTIFACT_VERSION_BYTES - 1024 * 1024).saturating_sub(notices.sum());
    let mut files: Vec<ArtifactFileInput> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let page = match pages.get(&entry.file) {
                None => Err(NOT_READ),
                Some(None) => Err(TOO_LARGE),
                Some(Some(page)) if page.len() as u64 > MAX_ARTIFACT_FILE_BYTES => Err(TOO_LARGE),
                Some(Some(page)) if page.len() as u64 > room => Err(NO_ROOM),
                Some(Some(page)) => Ok(page),
            };
            let bytes = match page {
                Ok(page) => {
                    room -= page.len() as u64;
                    page.clone().into_bytes()
                }
                Err(reason) => notice_page(&entry.title, &reason.into()),
            };
            ArtifactFileInput::bytes(board_file_name(index), bytes)
        })
        .collect();

    let listed = |file: String, title: String, width: Number| CanvasBoard {
        file,
        title,
        width,
        options: None,
        fidelity: None,
    };
    let mut listed_boards: Vec<CanvasBoard> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| listed(board_file_name(index), entry.title.clone(), entry.width))
        .collect();
    if let Some((title, reason)) = notice {
        let path = board_file_name(files.len());
        let title = board_title([Some(title.show().as_str())]);
        files.push(ArtifactFileInput::bytes(
            &path,
            notice_page(&title, &reason),
        ));
        listed_boards.push(listed(path, title, Number::new(DEFAULT_BOARD_WIDTH)));
    }

    let manifest = CanvasManifest {
        boards: listed_boards,
    };
    let is_valid =
        serde_json::to_value(&manifest).is_ok_and(|value| validate_canvas_manifest(&value).is_ok());
    if !is_valid {
        return Err(failed(
            "The copy of a claude.ai canvas listed its boards wrongly",
        ));
    }
    files.push(canvas_manifest_file(&manifest)?);
    Ok(files)
}

/// `ask(frame, script, milliseconds)`: `null` when the frame fails or takes longer.
async fn ask(frame: &dyn PageFrame, script: &str, longest: Duration) -> Value {
    within(longest, frame.evaluate(script))
        .await
        .unwrap_or_default()
}

/// `markedBoards(value)`
fn marked_boards(value: &Value) -> Vec<MarkedBoard> {
    let size = |value: Option<&Value>| size_of(value).map(Number::new);
    let entries = value.as_array().into_iter().flatten();
    entries
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let file = entry
                .get("file")?
                .as_str()
                .filter(|file| !file.is_empty())?;
            Some(MarkedBoard {
                file: file.to_owned(),
                title: entry
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                width: size(entry.get("width")),
                height: size(entry.get("height")),
            })
        })
        .collect()
}

/// `boardAddresses(boards)`: the part after the `#` that brings a board up. Boards that share one have none,
/// and neither has one whose name leaves nothing.
#[must_use]
pub fn board_addresses(boards: &[ClaudeBoard]) -> IndexMap<String, String> {
    let mut by_slug = IndexMap::<String, Vec<&str>>::new();
    for board in boards {
        by_slug
            .entry(board_slug(&board.file))
            .or_default()
            .push(&board.file);
    }
    by_slug
        .into_iter()
        .filter_map(|(slug, files)| match files.as_slice() {
            [file] if !slug.is_empty() => Some(((*file).to_owned(), format!("#artboard-{slug}"))),
            _ => None,
        })
        .collect()
}

fn refuse_if_closed(page: &dyn LivePage) -> Result<()> {
    if page.is_destroyed() {
        return refused("Kangentic is closing its windows. Try again.");
    }
    Ok(())
}

/// How far the boards of a canvas are read.
struct Reading<'canvas> {
    wanted: IndexMap<&'canvas str, &'canvas ClaudeBoard>,
    pages: BoardPages,
    failures: HashMap<String, u32>,
}

impl Reading<'_> {
    fn is_waiting(&self, file: &str) -> bool {
        self.wanted.contains_key(file)
            && !self.pages.contains_key(file)
            && self.failures.get(file).is_none_or(|failures| *failures < 2)
    }

    /// The copy of a board, held to the height claude.ai gives it, because a board may fill its frame.
    async fn read(
        &mut self,
        page: &dyn SnapshotPage,
        frame: &dyn PageFrame,
        file: &str,
        longest: Duration,
    ) -> bool {
        let files = page.files();
        let copy = timeout(
            longest,
            saved_frame(&*files, frame, LEAVE_OUT_EDITOR_SCRIPT),
        )
        .await;
        let Ok(Ok(copy)) = copy else {
            *self.failures.entry(file.to_owned()).or_default() += 1;
            return false;
        };
        let height = self.wanted.get(file).and_then(|board| board.height);
        let html = height.map_or(copy.html.clone(), |height| {
            let style = format!("<style>html{{height:{}px!important}}</style>", height.get());
            before_body_end(&copy.html, &style)
        });
        let html = Some(html).filter(|html| html.len() as u64 <= MAX_ARTIFACT_FILE_BYTES);
        self.pages.insert(file.to_owned(), html);
        true
    }
}

/// `readBoards(guest, content, all)`
async fn read_boards(
    page: &dyn SnapshotPage,
    content: &dyn PageFrame,
    all: &[ClaudeBoard],
) -> BoardPages {
    let mut reading = Reading {
        wanted: boards_to_read(all)
            .iter()
            .map(|board| (board.file.as_str(), board))
            .collect(),
        pages: BoardPages::new(),
        failures: HashMap::new(),
    };
    let addresses = board_addresses(all);
    let mut to_ask: Vec<String> = reading
        .wanted
        .keys()
        .filter(|file| addresses.contains_key(**file))
        .map(|file| (*file).to_owned())
        .collect();
    let mut finished = HashSet::<String>::new();
    let mut seen_drawn = HashSet::<String>::new();
    let boards = u32::try_from(reading.wanted.len()).unwrap_or(u32::MAX);
    let start = Instant::now();
    let deadline = start + READ_MAX.min(READ_BASE + READ_PER_BOARD.saturating_mul(boards));
    let mut ask_at = start + MOUNT_QUIET;

    while Instant::now() < deadline
        && !page.is_destroyed()
        && reading.wanted.keys().any(|file| reading.is_waiting(file))
    {
        // The content lists its frames itself, and cannot while a board in it is stuck in a loop.
        let listed = within(FRAME_ANSWER_TIMEOUT, frames_below(content)).await;
        let mut frames = listed.unwrap_or_default();
        frames.retain(|frame| !finished.contains(frame.id()));
        let answers = frames
            .iter()
            .map(|frame| ask(&**frame, READ_FRAME_SCRIPT, FRAME_ANSWER_TIMEOUT));
        for (frame, answer) in frames.iter().zip(join_all(answers).await) {
            let Some(file) = answer["file"].as_str() else {
                continue;
            };
            if answer["drawn"] != Value::Bool(true) || !reading.is_waiting(file) {
                continue;
            }
            // One that has just come up may still draw, so it is read the next time around.
            if seen_drawn.insert(file.to_owned()) {
                ask_at = ask_at.max(Instant::now() + POLL * 2);
                continue;
            }
            let time_left = deadline.saturating_duration_since(Instant::now());
            if time_left.is_zero() {
                break;
            }
            if reading
                .read(page, &**frame, file, BOARD_READ_TIMEOUT.min(time_left))
                .await
            {
                finished.insert(frame.id().to_owned());
            }
            ask_at = ask_at.max(Instant::now() + MOUNT_QUIET);
        }
        if Instant::now() >= ask_at {
            let next = to_ask.iter().position(|file| reading.is_waiting(file));
            let next = next.map(|next| to_ask.remove(next));
            let address = next.and_then(|file| addresses.get(&file));
            let Some(address) = address.filter(|_| !page.is_destroyed()) else {
                break;
            };
            let script = format!("location.hash = \"{address}\"");
            ask(&*page.main_frame(), &script, FRAME_ANSWER_TIMEOUT).await;
            ask_at = Instant::now() + ADDRESSED_BOARD_WAIT;
        }
        sleep(POLL).await;
    }
    reading.pages
}

/// A canvas that was copied.
#[derive(Clone)]
pub struct CopiedCanvas {
    pub title: Option<String>,
    pub files: Vec<ArtifactFileInput>,
}

/// `originalFromClaudeCanvas(guest, content, report)`. `None` for a page that is no canvas.
///
/// # Errors
/// When no board came up in time, or the page was closed.
pub async fn original_from_claude_canvas(
    page: &dyn SnapshotPage,
    content: &Arc<dyn PageFrame>,
    layout: &ClaudeLayoutReports,
) -> Result<Option<CopiedCanvas>> {
    let content = &**content;
    let list = ask(
        content,
        READ_LIST_SCRIPT,
        LIST_FETCH_TIMEOUT + FRAME_ANSWER_TIMEOUT,
    )
    .await;
    let manifest = Some(list).filter(|list| list["boards"].is_object());
    let read_markup =
        async || marked_boards(&ask(content, READ_MARKUP_SCRIPT, FRAME_ANSWER_TIMEOUT).await);
    let mut marked = read_markup().await;
    if manifest.is_some() {
        let deadline = Instant::now() + MARKUP_WAIT;
        while marked.is_empty() && Instant::now() < deadline && !page.is_destroyed() {
            sleep(POLL).await;
            marked = read_markup().await;
        }
    }
    refuse_if_closed(page)?;
    if marked.is_empty() {
        let listed = manifest
            .as_ref()
            .and_then(|manifest| manifest["boards"].as_object());
        if listed.is_some_and(|boards| !boards.is_empty()) {
            layout.report(ClaudeLayoutAssumption::CanvasWithoutBoards);
        }
        return Ok(None);
    }
    let list_was_read = manifest.is_some();
    let manifest = manifest.unwrap_or_default();
    let boards = canvas_board_list(&manifest, &marked);
    let pages = read_boards(page, content, &boards).await;
    refuse_if_closed(page)?;
    if pages.is_empty() {
        layout.report(ClaudeLayoutAssumption::NoBoardRead);
        return refused("claude.ai did not show this canvas's boards in time. Try again.");
    }
    let addresses = board_addresses(&boards);
    let is_missing = |board: &ClaudeBoard| {
        addresses.contains_key(&board.file) && !pages.contains_key(&board.file)
    };
    if boards_to_read(&boards).iter().any(is_missing) {
        layout.report(ClaudeLayoutAssumption::BoardsMissing);
    }
    Ok(Some(CopiedCanvas {
        title: manifest["title"].as_str().map(str::to_owned),
        files: canvas_original_files(&boards, &pages, list_was_read)?,
    }))
}
