//! A message as the bytes of one frame.
//!
//! A frame is the message's JSON, or for a long one the byte 1, the JSON's length as four bytes with the
//! lowest first, and the JSON deflated. JSON starts with `{`, so the first byte says which it is.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::{TINFLStatus, decompress_slice_iter_to_slice};
use serde::Serialize;
use serde_json::{Map, Value};

use super::json_value::{parse_json_bytes, to_json_bytes};
use super::messages::{BridgeMessage, ReceivedEvent, ResponseCode};
use crate::capabilities::verbs::CapabilityVerb;

/// The most bytes in a frame. The relay refuses a longer one.
pub const MAX_FRAME_LENGTH: usize = 1024 * 1024;
/// The most bytes a frame may unpack to.
pub const MAX_DECODED_LENGTH: usize = 4 * 1024 * 1024;
/// JSON up to this long is sent as it is.
pub const COMPRESSION_THRESHOLD: usize = 4 * 1024;

const FRAME_FORMAT_DEFLATE: u8 = 0x01;
const DEFLATE_HEADER_LENGTH: usize = 5;
/// What the original's library uses when it is not told.
const DEFLATE_LEVEL: u8 = 6;

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("Encoded bridge message exceeds {MAX_DECODED_LENGTH} bytes before compression")]
    TooLongBeforeCompression,
    #[error("Encoded bridge message exceeds {MAX_FRAME_LENGTH} bytes")]
    TooLong,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("Bridge message frame exceeds {MAX_FRAME_LENGTH} bytes")]
    TooLong,
    #[error("Bridge message frame is empty")]
    Empty,
    #[error("Compressed bridge message frame is truncated")]
    Truncated,
    #[error("Compressed bridge message declares an invalid decoded length: {0}")]
    InvalidDeclaredLength(u32),
    #[error("Compressed bridge message decoded length does not match its declaration")]
    LengthMismatch,
    /// The original passes on its library's own text here.
    #[error("Compressed bridge message cannot be unpacked")]
    Corrupt,
    #[error("Unknown bridge message frame format: 0x{0:x}")]
    UnknownFormat(u8),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// The request is whole, and only its verb is not known, so the desktop can answer it.
    #[error("capability-request has an unsupported \"verb\": {verb}")]
    UnsupportedVerb { request_id: String, verb: String },
    /// The message lacks a part it needs.
    #[error("{0}")]
    Invalid(String),
}

fn frame(json: Vec<u8>) -> Result<Vec<u8>, EncodeError> {
    if json.len() > MAX_DECODED_LENGTH {
        return Err(EncodeError::TooLongBeforeCompression);
    }
    let mut frame = json;
    if frame.len() > COMPRESSION_THRESHOLD {
        let compressed = compress_to_vec(&frame, DEFLATE_LEVEL);
        if compressed.len() + DEFLATE_HEADER_LENGTH < frame.len() {
            let length =
                u32::try_from(frame.len()).map_err(|_| EncodeError::TooLongBeforeCompression)?;
            frame = [
                &[FRAME_FORMAT_DEFLATE],
                &length.to_le_bytes()[..],
                &compressed,
            ]
            .concat();
        }
    }
    if frame.len() > MAX_FRAME_LENGTH {
        return Err(EncodeError::TooLong);
    }
    Ok(frame)
}

/// # Errors
/// When the message is too long for one frame.
pub fn encode_message<Event: Serialize>(
    message: &BridgeMessage<Event>,
) -> Result<Vec<u8>, EncodeError> {
    frame(to_json_bytes(message)?)
}

/// Why [`encode_message`] would fail, or `None`. A message short enough to be sent as it is costs no
/// compression.
#[must_use]
pub fn encode_message_failure<Event: Serialize>(
    message: &BridgeMessage<Event>,
) -> Option<EncodeError> {
    match to_json_bytes(message) {
        Ok(json) if json.len() <= MAX_FRAME_LENGTH => None,
        Ok(json) => frame(json).err(),
        Err(error) => Some(error.into()),
    }
}

/// Unpacks to exactly `declared` bytes. As in the original, a stream that holds more is cut there.
///
/// The two libraries part ways on streams that only a hand can make. This one reads a stream that breaks off
/// after the declared length, which the original refuses. It refuses one whose last block is not marked as the
/// last, and a stored block with a wrong check of its length, which the original reads.
fn unpack(packed: &[u8], declared: usize) -> Result<Vec<u8>, DecodeError> {
    let mut json = vec![0; declared];
    match decompress_slice_iter_to_slice(&mut json, std::iter::once(packed), false, true) {
        Ok(length) if length == declared => Ok(json),
        Err(TINFLStatus::HasMoreOutput) => Ok(json),
        Ok(_) => Err(DecodeError::LengthMismatch),
        Err(_) => Err(DecodeError::Corrupt),
    }
}

/// Reads one frame. It checks the message, and not what its payload holds.
///
/// # Errors
/// When the frame or the message in it is bad.
pub fn decode_message(bytes: &[u8]) -> Result<BridgeMessage<ReceivedEvent>, DecodeError> {
    if bytes.len() > MAX_FRAME_LENGTH {
        return Err(DecodeError::TooLong);
    }
    let value = match bytes {
        [] => return Err(DecodeError::Empty),
        [b'{', ..] => parse_json_bytes(bytes)?,
        [FRAME_FORMAT_DEFLATE, rest @ ..] => {
            let (declared, packed) = rest
                .split_first_chunk::<4>()
                .filter(|(_, packed)| !packed.is_empty())
                .ok_or(DecodeError::Truncated)?;
            let declared = u32::from_le_bytes(*declared);
            let length = usize::try_from(declared)
                .ok()
                .filter(|length| (1..=MAX_DECODED_LENGTH).contains(length))
                .ok_or(DecodeError::InvalidDeclaredLength(declared))?;
            parse_json_bytes(&unpack(packed, length)?)?
        }
        [format, ..] => return Err(DecodeError::UnknownFormat(*format)),
    };
    read_message(value)
}

fn invalid(text: impl Into<String>) -> DecodeError {
    DecodeError::Invalid(text.into())
}

/// Takes a text out of the message, or fails with `error`.
fn take_text(
    message: &mut Map<String, Value>,
    field: &str,
    error: &str,
) -> Result<String, DecodeError> {
    match message.shift_remove(field) {
        Some(Value::String(text)) => Ok(text),
        _ => Err(invalid(error)),
    }
}

/// As [`take_text`], for a member that may be missing.
fn take_optional_text(
    message: &mut Map<String, Value>,
    field: &str,
    error: &str,
) -> Result<Option<String>, DecodeError> {
    if message.contains_key(field) {
        take_text(message, field, error).map(Some)
    } else {
        Ok(None)
    }
}

fn read_message(value: Value) -> Result<BridgeMessage<ReceivedEvent>, DecodeError> {
    let no_type = "Invalid bridge message: missing \"type\"";
    let Value::Object(mut message) = value else {
        return Err(invalid(no_type));
    };
    let kind = take_text(&mut message, "type", no_type)?;
    match kind.as_str() {
        "heartbeat" => Ok(BridgeMessage::Heartbeat),
        "capability-request" => {
            let request_id = take_text(
                &mut message,
                "requestId",
                "capability-request missing \"requestId\"",
            )?;
            let verb = take_text(
                &mut message,
                "verb",
                "capability-request has an invalid \"verb\"",
            )?;
            let payload = message
                .shift_remove("payload")
                .ok_or_else(|| invalid("capability-request has a non-JSON \"payload\""))?;
            // Last, so an unknown verb is only named for a request that could be answered.
            match CapabilityVerb::from_wire(&verb) {
                Some(verb) => Ok(BridgeMessage::CapabilityRequest {
                    request_id,
                    verb,
                    payload,
                }),
                None => Err(DecodeError::UnsupportedVerb { request_id, verb }),
            }
        }
        "capability-response" => Ok(BridgeMessage::CapabilityResponse {
            request_id: take_text(
                &mut message,
                "requestId",
                "capability-response missing \"requestId\"",
            )?,
            ok: message
                .get("ok")
                .and_then(Value::as_bool)
                .ok_or_else(|| invalid("capability-response missing \"ok\""))?,
            payload: message.shift_remove("payload"),
            error: take_optional_text(
                &mut message,
                "error",
                "capability-response has a non-string \"error\"",
            )?,
            code: take_optional_text(
                &mut message,
                "code",
                "capability-response has a non-string \"code\"",
            )?
            .map(|code| ResponseCode::from_wire(&code)),
        }),
        "event" => match message.shift_remove("event") {
            Some(Value::Object(event)) => {
                check_event(&event)?;
                Ok(BridgeMessage::Event { event })
            }
            _ => Err(invalid("event message missing a valid \"event\"")),
        },
        _ => Err(invalid(format!("Unknown bridge message type: {kind}"))),
    }
}

fn check_event(event: &ReceivedEvent) -> Result<(), DecodeError> {
    let kind = event
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("event message missing a valid \"kind\""))?;
    if !event.contains_key("payload") {
        return Err(invalid("event payload is not JSON-serializable"));
    }
    let needs = |field: &str| match event.get(field) {
        Some(Value::String(_)) => Ok(()),
        _ => Err(invalid(format!("\"{kind}\" event is missing \"{field}\""))),
    };
    let allows = |field: &str| match event.get(field) {
        None | Some(Value::String(_)) => Ok(()),
        _ => Err(invalid(format!(
            "\"{kind}\" event has a non-string \"{field}\""
        ))),
    };
    match kind {
        "transcript" | "activity" | "terminal" | "terminal-resize" => {
            needs("sessionId")?;
            needs("taskId")
        }
        "board" => {
            needs("projectId")?;
            allows("taskId")
        }
        "diff" => {
            allows("taskId")?;
            allows("projectId")?;
            if event.contains_key("taskId") == event.contains_key("projectId") {
                return Err(invalid(
                    "\"diff\" event must carry exactly one of \"taskId\" and \"projectId\"",
                ));
            }
            Ok(())
        }
        _ => Err(invalid(format!(
            "event message has an unknown event kind: {kind}"
        ))),
    }
}
