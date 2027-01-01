//! A motion check: what is done on a board, and when it is pictured on the way.

use crate::pictures::picture::RgbaPicture;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_STEP_WAIT_MS: u32 = 3_000;
pub const MAX_TOTAL_WAIT_MS: u32 = 8_000;
pub const MAX_STEP_PICTURES: usize = 6;
pub const MAX_STEPS: usize = 24;
pub const MAX_PICTURE_LABEL_LENGTH: usize = 60;
pub const MAX_WHEEL_DELTA: f64 = 5_000.0;
const MAX_STEP_SELECTOR_LENGTH: usize = 500;

const CLICK_SCRIPT: &str = include_str!("../scripts/step-click.js");
const WHEEL_SCRIPT: &str = include_str!("../scripts/step-wheel.js");

/// A turn of the mouse wheel over an element, or over the middle of the board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wheel {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    pub delta_x: Number,
    pub delta_y: Number,
    pub shift_key: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MotionStep {
    /// In milliseconds.
    Wait(u32),
    /// The selector of what is clicked.
    Click(String),
    Wheel(Wheel),
    /// The label of the picture.
    Picture(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepMissReason {
    Invalid,
    Missing,
    LeftBoard,
}

/// A step that did not find what it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub struct MotionStepMiss {
    pub step_index: usize,
    pub reason: StepMissReason,
}

impl MotionStepMiss {
    fn message(self) -> String {
        let index = self.step_index;
        match self.reason {
            StepMissReason::Invalid => {
                format!("Step {index} names something that is not a CSS selector.")
            }
            StepMissReason::Missing => {
                format!("Nothing on the board matches the selector in step {index}.")
            }
            StepMissReason::LeftBoard => {
                format!(
                    "The board's page was gone by step {index}. A step before it may have followed a link."
                )
            }
        }
    }
}

fn selector_of(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let selector = trim(text);
    (!selector.is_empty() && length(text) <= MAX_STEP_SELECTOR_LENGTH).then(|| selector.to_owned())
}

/// How far the wheel turns. One that is not there is 0.
fn delta_of(value: Option<&Value>) -> Option<f64> {
    match value {
        None | Some(Value::Null) => Some(0.0),
        Some(value) => value
            .as_f64()
            .filter(|delta| delta.abs() <= MAX_WHEEL_DELTA),
    }
}

fn wait_of(index: usize, value: &Value) -> Result<u32, String> {
    let refusal =
        || format!("Step {index}: wait is whole milliseconds from 0 to {MAX_STEP_WAIT_MS}.");
    let wait = value.as_f64().ok_or_else(refusal)?;
    (0..=MAX_STEP_WAIT_MS)
        .find(|whole| f64::from(*whole) == wait)
        .ok_or_else(refusal)
}

fn wheel_of(index: usize, value: &Value) -> Result<Wheel, String> {
    let deltas = |fields: &Map<String, Value>| {
        let (delta_x, delta_y) = (
            delta_of(fields.get("deltaX"))?,
            delta_of(fields.get("deltaY"))?,
        );
        (delta_x != 0.0 || delta_y != 0.0).then_some((Number::new(delta_x), Number::new(delta_y)))
    };
    let turned = value
        .as_object()
        .and_then(|fields| Some((fields, deltas(fields)?)));
    let Some((fields, (delta_x, delta_y))) = turned else {
        return Err(format!(
            "Step {index}: wheel needs deltaX or deltaY, in pixels up to {MAX_WHEEL_DELTA} either way."
        ));
    };
    let named = fields
        .get("selector")
        .filter(|selector| !selector.is_null());
    let selector = selector_of(named);
    if named.is_some() && selector.is_none() {
        return Err(format!(
            "Step {index}: wheel's selector is a CSS selector on the board."
        ));
    }
    Ok(Wheel {
        selector,
        delta_x,
        delta_y,
        shift_key: fields.get("shiftKey") == Some(&Value::Bool(true)),
    })
}

fn label_of(index: usize, value: &Value) -> Result<String, String> {
    let label = value
        .as_str()
        .filter(|label| length(label) <= MAX_PICTURE_LABEL_LENGTH)
        .map(trim)
        .filter(|label| !label.is_empty());
    label.map(str::to_owned).ok_or_else(|| {
        format!(
            "Step {index}: picture is a short label for the moment, up to {MAX_PICTURE_LABEL_LENGTH} characters, \
             like \"B7 panned\"."
        )
    })
}

/// `motionStepsOf(raw)`: the steps an agent asked for, or `None` when it asked for none.
///
/// # Errors
/// What is wrong with them, for the agent to read.
pub fn motion_steps_of(raw: Option<&Value>) -> Result<Option<Vec<MotionStep>>, String> {
    let Some(raw) = raw.filter(|raw| !raw.is_null()) else {
        return Ok(None);
    };
    let Some(entries) = raw.as_array().filter(|entries| !entries.is_empty()) else {
        let message = "steps is a list of steps, each one of { \"wait\": ms }, { \"click\": selector }, \
                       { \"wheel\": { deltaY } } or { \"picture\": label }.";
        return Err(message.to_owned());
    };
    if entries.len() > MAX_STEPS {
        return Err(format!("steps holds at most {MAX_STEPS} steps."));
    }
    let mut steps = Vec::with_capacity(entries.len());
    let (mut waited, mut pictures) = (0, 0);
    for (index, entry) in entries.iter().enumerate() {
        let mut fields = entry.as_object().into_iter().flatten();
        let (Some((kind, value)), None) = (fields.next(), fields.next()) else {
            return Err(format!(
                "Step {index} needs exactly one of wait, click, wheel or picture."
            ));
        };
        steps.push(match kind.as_str() {
            "wait" => {
                let wait = wait_of(index, value)?;
                waited += wait;
                if waited > MAX_TOTAL_WAIT_MS {
                    return Err(format!(
                        "The waits add up to more than {MAX_TOTAL_WAIT_MS} ms. Picture fewer moments, or closer \
                         together."
                    ));
                }
                MotionStep::Wait(wait)
            }
            "click" => MotionStep::Click(selector_of(Some(value)).ok_or_else(|| {
                format!(
                    "Step {index}: click is a CSS selector on the board, like \"[aria-pressed] + button\"."
                )
            })?),
            "wheel" => MotionStep::Wheel(wheel_of(index, value)?),
            "picture" => {
                let label = label_of(index, value)?;
                pictures += 1;
                if pictures > MAX_STEP_PICTURES {
                    return Err(format!("steps takes at most {MAX_STEP_PICTURES} pictures."));
                }
                MotionStep::Picture(label)
            }
            _ => {
                return Err(format!(
                    "Step {index}: {kind} is not a step. Use wait, click, wheel or picture."
                ));
            }
        });
    }
    if pictures == 0 {
        return Err(
            "steps needs at least one { \"picture\": label }, or it pictures nothing.".to_owned(),
        );
    }
    Ok(Some(steps))
}

/// `JSON.stringify(text)`, for a place in a script.
pub(crate) fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

/// Clicks what a selector finds on the board. The board's page runs it, so it stays JavaScript.
#[must_use]
pub fn click_script(selector: &str) -> String {
    CLICK_SCRIPT
        .trim_ascii_end()
        .replacen("SELECTOR", &quoted(selector), 1)
}

/// Turns the wheel on the board. The board's page runs it, so it stays JavaScript.
#[must_use]
pub fn wheel_script(wheel: &Wheel) -> String {
    let mut fields = Map::new();
    if let Some(selector) = &wheel.selector {
        fields.insert("selector".to_owned(), Value::from(selector.as_str()));
    }
    // `JSON.stringify` writes no minus before a zero.
    let delta = |delta: Number| {
        serde_json::to_value(Number::new(if delta == 0.0 { 0.0 } else { delta.get() }))
            .unwrap_or_default()
    };
    fields.insert("deltaX".to_owned(), delta(wheel.delta_x));
    fields.insert("deltaY".to_owned(), delta(wheel.delta_y));
    fields.insert("shiftKey".to_owned(), Value::Bool(wheel.shift_key));
    WHEEL_SCRIPT
        .trim_ascii_end()
        .replacen("WHEEL", &Value::Object(fields).to_string(), 1)
}

const STRIP_GAP: usize = 16;
const STRIP_BACKGROUND: [u8; 4] = [0x80, 0x80, 0x80, 0xff];

/// `stripBitmap(frames)`: the pictures side by side on gray. `None` for one whose pixels do not match its size,
/// or when the strip is wider than a picture can be.
#[must_use]
pub fn strip_picture(frames: &[RgbaPicture]) -> Option<RgbaPicture> {
    let is_whole = |frame: &RgbaPicture| {
        frame.rgba.len() as u64 == u64::from(frame.width) * u64::from(frame.height) * 4
    };
    if !frames.iter().all(is_whole) {
        return None;
    }
    let width = frames
        .iter()
        .map(|frame| frame.width as usize)
        .sum::<usize>()
        + STRIP_GAP * (frames.len() + 1);
    let tallest = frames.iter().map(|frame| frame.height as usize).max();
    let height = tallest.unwrap_or(0) + STRIP_GAP * 2;
    let mut rgba = STRIP_BACKGROUND.repeat(width * height);
    let mut left = STRIP_GAP;
    for frame in frames.iter().filter(|frame| frame.width > 0) {
        let row_bytes = frame.width as usize * 4;
        let rows = rgba.chunks_exact_mut(width * 4).skip(STRIP_GAP);
        for (row, pixels) in rows.zip(frame.rgba.chunks_exact(row_bytes)) {
            if let Some(place) = row.get_mut(left * 4..left * 4 + row_bytes) {
                place.copy_from_slice(pixels);
            }
        }
        left += frame.width as usize + STRIP_GAP;
    }
    Some(RgbaPicture {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        rgba,
    })
}
