//! Each board of a canvas as it is drawn, for a host that draws boards in a format of its own. It is read after
//! its scripts ran, in the page the Artifacts view uses. [`crate::canvas::flat_board`] makes files of what is read.

use std::sync::LazyLock;
use std::time::Duration;

use futures_util::future::join_all;
use kangentic_agent_common::js_regex::JsRegex;
use serde::Deserialize;
use serde_json::{Map, Value};
use tokio::time::{Instant, sleep};

use crate::error::{Result, failed};
use crate::js::present;
use crate::page::live_page::{LivePage, frame_at, frames_below, within};
use crate::pictures::talk::END_ENTRANCES_SCRIPT;

/// How long the page may take to load its boards: a base, and more for each.
const LAYOUT_BASE: Duration = Duration::from_secs(15);
const LAYOUT_PER_BOARD: Duration = Duration::from_millis(500);
const LAYOUT_POLL: Duration = Duration::from_millis(150);
/// Room for what a board draws just after it loads.
const SETTLE: Duration = Duration::from_millis(700);
const FRAME_ANSWER: Duration = Duration::from_secs(15);

const VIEWER_STATE_SCRIPT: &str = "document.documentElement.dataset.viewerState ?? \"\"";
/// The viewer's page runs it: where each board's frame is loaded from, and how high it is.
pub const READ_FRAMES_SCRIPT: &str = include_str!("../scripts/read-frames.js").trim_ascii_end();

/// A stylesheet of the board, in the page's order: one written on the page, or one it links.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DrawnStyle {
    #[serde(deserialize_with = "present")]
    pub css: Option<String>,
    #[serde(deserialize_with = "present")]
    pub href: Option<String>,
    pub media: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DrawnScript {
    #[serde(deserialize_with = "present")]
    pub source: Option<String>,
    pub text: String,
}

/// What [`read_board_script`] answers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawnBoard {
    pub root_attributes: Vec<(String, String)>,
    pub body_attributes: Vec<(String, String)>,
    pub root_font_size: String,
    #[serde(deserialize_with = "present")]
    pub body_background: Option<String>,
    pub plain_white: bool,
    pub styles: Vec<DrawnStyle>,
    /// The body's markup, with a token for each address in `references` and each `style` in `inline_styles`.
    pub html: String,
    pub references: Vec<String>,
    pub inline_styles: Vec<String>,
    /// They tell whether the board does more than draw itself once.
    pub scripts: Vec<DrawnScript>,
    /// It has something a flat copy cannot hold: a frame, a video, a handler.
    pub needs_its_page: bool,
}

/// Whether a list of a board's holds objects only. A struct of Rust also reads from a list.
fn holds_objects(board: &Map<String, Value>, list: &str) -> bool {
    let list = board.get(list).and_then(Value::as_array);
    list.is_some_and(|list| list.iter().all(Value::is_object))
}

impl DrawnBoard {
    /// `isDrawnBoard(value)`: the board, when it is one. It comes from the board's own frame, where the board's
    /// script ran first, so every field is checked.
    #[must_use]
    pub fn read(value: Value) -> Option<Self> {
        // It goes into a sheet, so nothing but a size passes.
        static PIXELS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\d+(\.\d+)?px$", ""));
        let fields = value.as_object()?;
        if !holds_objects(fields, "styles") || !holds_objects(fields, "scripts") {
            return None;
        }
        let board: Self = serde_json::from_value(value).ok()?;
        PIXELS.is_match(&board.root_font_size).then_some(board)
    }
}

/// `boardTokenPattern(nonce)`: each token a read leaves, with its kind and its index.
pub(crate) fn board_token_pattern(nonce: &str) -> JsRegex {
    JsRegex::new(&format!(r"kng(reference|style){nonce}n(\d+)e"), "g")
}

/// `readBoardScript(nonce)`: runs in the board's own frame, so it stays JavaScript. `nonce` is a random word of
/// letters and digits.
#[must_use]
pub fn read_board_script(nonce: &str) -> String {
    include_str!("../scripts/read-board.js")
        .trim_ascii_end()
        .replacen("NONCE", nonce, 1)
}

/// One board of the hidden page.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadBoard {
    /// Where it was served from.
    pub address: String,
    pub height: f64,
    /// What its frame answered, or `None` when it could not be read.
    pub board: Option<DrawnBoard>,
}

/// Where a board is, and how high. `None` for anything else.
fn laid_out(frame: &Value) -> Option<(String, f64)> {
    let address = frame.get("address")?.as_str()?.to_owned();
    let height = frame.get("height")?.as_f64()?;
    (height > 0.0).then_some((address, height))
}

/// `readBoards(guest, expected, nonce)`: every board of the canvas in the viewer's page. `None` when the page did
/// not lay out `expected` boards in time.
///
/// # Errors
/// When the page does not answer.
pub async fn read_boards(
    page: &dyn LivePage,
    expected: usize,
    nonce: &str,
) -> Result<Option<Vec<ReadBoard>>> {
    let main = page.main_frame();
    let more = u32::try_from(expected).map_err(|error| failed(&error.to_string()))?;
    let deadline = Instant::now() + LAYOUT_BASE + LAYOUT_PER_BOARD * more;
    while main.evaluate(VIEWER_STATE_SCRIPT).await? != "laid-out" {
        if Instant::now() > deadline {
            return Ok(None);
        }
        sleep(LAYOUT_POLL).await;
    }
    let frames = frames_below(&*main).await?;
    let ends = frames
        .iter()
        .map(|frame| within(SETTLE, frame.evaluate(END_ENTRANCES_SCRIPT)));
    join_all(ends).await;
    sleep(SETTLE).await;
    let frames = main.evaluate(READ_FRAMES_SCRIPT).await?;
    let frames = frames.as_array().filter(|frames| frames.len() == expected);
    let Some(frames) =
        frames.and_then(|frames| frames.iter().map(laid_out).collect::<Option<Vec<_>>>())
    else {
        return Ok(None);
    };
    let script = read_board_script(nonce);
    // All at once, so that boards which never answer cost one wait between them.
    let boards = frames.into_iter().map(async |(address, height)| {
        let answer = within(FRAME_ANSWER, async {
            match frame_at(page, &Value::from(address.as_str())).await? {
                Some(frame) => frame.evaluate(&script).await,
                None => Ok(Value::Null),
            }
        });
        ReadBoard {
            board: answer.await.and_then(DrawnBoard::read),
            address,
            height,
        }
    });
    Ok(Some(join_all(boards).await))
}
