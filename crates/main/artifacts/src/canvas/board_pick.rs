//! A click on a still board picks the element under it, and a box picks the elements it holds. The board is a
//! sandboxed frame that neither the viewer page nor the app's window can read, so the app runs one script in it.

use std::sync::Arc;

use kangentic_shared_domain::js::length;
use kangentic_shared_types::{ArtifactPickedElement, Number};
use serde_json::Value;

use crate::error::{Result, refused};
use crate::page::live_page::{PageFrame, frame_below};

/// The most elements one box names.
pub const MAX_BOX_ELEMENTS: usize = 12;
/// The longest selector of one element. A box names up to [`MAX_BOX_ELEMENTS`] in one.
const MAX_SELECTOR_CHARACTERS: usize = 500;

/// A width and a height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickBox {
    pub width: f64,
    pub height: f64,
}

/// A point on a board, or the top left corner of a box and its size.
#[derive(Debug, Clone, PartialEq)]
pub struct PickRequest {
    /// The page of the viewer.
    pub page_id: i64,
    pub frame_url: String,
    pub x: f64,
    pub y: f64,
    pub size: Option<PickBox>,
}

/// What a window sends for a pick, as it came. A value that is missing is `null`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PickInput {
    pub page_id: Value,
    pub frame_url: Value,
    pub x: Value,
    pub y: Value,
    pub width: Value,
    pub height: Value,
}

/// `checkedPickRequest(..)`
///
/// # Errors
/// When it is no page, no point, or half a box.
pub fn checked_pick_request(input: &PickInput) -> Result<PickRequest> {
    let Some(page_id) = input
        .page_id
        .as_f64()
        .and_then(|id| Number::new(id).as_i64())
    else {
        return refused("That is not a page.");
    };
    let (Some(frame_url), Some(x), Some(y)) =
        (input.frame_url.as_str(), input.x.as_f64(), input.y.as_f64())
    else {
        return refused("That is not a point on a board.");
    };
    let side = |value: &Value| value.as_f64().filter(|side| *side > 0.0);
    let size = match (side(&input.width), side(&input.height)) {
        (Some(width), Some(height)) => Some(PickBox { width, height }),
        _ if input.width.is_null() && input.height.is_null() => None,
        _ => return refused("That is not a box on a board."),
    };
    Ok(PickRequest {
        page_id,
        frame_url: frame_url.to_owned(),
        x,
        y,
        size,
    })
}

/// `pickScript(x, y, box)`: what runs in the board's frame. It stays JavaScript, because the page runs it.
#[must_use]
pub fn pick_script(x: f64, y: f64, size: Option<PickBox>) -> String {
    let number = |value: f64| Number::new(value).to_string();
    let area = size.map_or_else(
        || "null".to_owned(),
        |size| {
            format!(
                "{{ left: {}, top: {}, right: {}, bottom: {} }}",
                number(x),
                number(y),
                number(x + size.width),
                number(y + size.height)
            )
        },
    );
    include_str!("../scripts/pick-on-board.js")
        .trim_ascii_end()
        .replacen("BOX", &area, 1)
        .replacen("LEFT, TOP", &format!("{}, {}", number(x), number(y)), 1)
}

/// `isPicked(value)`: what the frame answered, when it is an element that can be marked.
#[must_use]
pub fn picked(answer: &Value) -> Option<ArtifactPickedElement> {
    let selector = answer.get("selector")?.as_str()?;
    if selector.is_empty() || length(selector) > MAX_SELECTOR_CHARACTERS * MAX_BOX_ELEMENTS {
        return None;
    }
    let rect = answer.get("rect")?;
    let sides = ["x", "y", "width", "height"];
    if !sides
        .iter()
        .all(|side| rect.get(side).is_some_and(Value::is_number))
    {
        return None;
    }
    serde_json::from_value(answer.clone()).ok()
}

/// The viewers the app's windows show.
pub trait ViewerPages: Send + Sync {
    /// The document of the viewer `page_id`, when the window that asks shows it. `None` for a page that is gone, is
    /// in another window, or is no page in a window at all.
    fn shown_in(&self, window_id: u32, page_id: i64) -> Option<Arc<dyn PageFrame>>;
}

/// `pickBoardElement(sender, ..)`: the element at a point of a board, or what a box holds. `None` when there is
/// none, or the board has gone.
///
/// # Errors
/// When the pick is not one, the page is not in the window that asks, or the frame does not run the script.
pub async fn pick_board_element(
    viewers: &dyn ViewerPages,
    window_id: u32,
    input: &PickInput,
) -> Result<Option<ArtifactPickedElement>> {
    let request = checked_pick_request(input)?;
    let Some(viewer) = viewers.shown_in(window_id, request.page_id) else {
        return refused("That page is not in this window.");
    };
    // Never the viewer page itself.
    let board = frame_below(&*viewer, |url| url == request.frame_url).await?;
    let Some(board) = board else {
        return Ok(None);
    };
    let script = pick_script(request.x, request.y, request.size);
    Ok(picked(&board.evaluate(&script).await?))
}
