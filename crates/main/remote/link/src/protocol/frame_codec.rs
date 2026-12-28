//! The frame format between the link and the helper.
//!
//! One ordered byte stream carries frames in each direction, over an `ssh` connection that can lose, delay
//! or cut bytes. Every frame checks itself, so a damaged stream ends the connection instead of being applied:
//!
//! ```text
//! offset  size  field
//! 0       4     magic, the bytes "KGF1"
//! 4       1     kind
//! 5       1     flags, zero, reserved
//! 6       2     reserved, zero
//! 8       4     JSON body length
//! 12      4     raw body length
//! 16      8     offset
//! 24      4     CRC-32 of the JSON body followed by the raw body
//! 28      4     CRC-32 of header bytes 0 to 27
//! ```
//!
//! Big-endian throughout. The body is the JSON bytes, then the raw bytes. The header is checked before the
//! receiver waits for a body, so a damaged length never leaves it waiting for bytes that will not come.
//!
//! A frame whose kind has the high bit set is sequenced: its offset is where it starts in the sender's stream,
//! and each one has to start where the last ended. The other kinds steer one connection, and their offset
//! means what their kind says.

use bytes::{Buf, Bytes, BytesMut};
use kangentic_shared_domain::js::stringify;
use serde_json::Value;

use crate::json;

/// The bytes "KGF1". The digit is the version of this header's layout, not of the protocol.
pub const FRAME_MAGIC: u32 = 0x4B47_4631;
pub const FRAME_HEADER_BYTES: usize = 32;
/// The largest JSON body a frame may carry. A bigger message is split by its sender.
pub const MAX_FRAME_JSON_BYTES: usize = 256 * 1024;
/// The largest raw body a frame may carry.
pub const MAX_FRAME_RAW_BYTES: usize = 1024 * 1024;

const SEQUENCED_BIT: u8 = 0x80;
const HEADER_CRC_COVERS_BYTES: usize = 28;

/// The kinds of a frame. A plain byte, because a newer peer may send one this side does not know.
pub mod frame_kind {
    /// The first frame of a connection, each way. Its offset is the next one the sender expects to receive.
    pub const HELLO: u8 = 0x01;
    /// The sender has received every sequenced byte below this offset.
    pub const ACK: u8 = 0x02;
    /// A sign of life while nothing else flows.
    pub const HEARTBEAT: u8 = 0x03;
    /// The sender's stream goes on at this offset. What the receiver expected is gone.
    pub const RESET: u8 = 0x04;
    /// The sender hangs up on purpose. The JSON body says why, in words for the user.
    pub const CLOSE: u8 = 0x05;
    /// A sequenced message, with output bytes as the raw part.
    pub const MESSAGE: u8 = 0x81;
}

#[must_use]
pub const fn is_sequenced_kind(kind: u8) -> bool {
    kind & SEQUENCED_BIT != 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameErrorCode {
    BadMagic,
    BadHeaderCrc,
    TooLarge,
    BadPayloadCrc,
    BadJson,
    OffsetGap,
}

impl FrameErrorCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadMagic => "bad-magic",
            Self::BadHeaderCrc => "bad-header-crc",
            Self::TooLarge => "too-large",
            Self::BadPayloadCrc => "bad-payload-crc",
            Self::BadJson => "bad-json",
            Self::OffsetGap => "offset-gap",
        }
    }

    /// The frame passed its checksums and still breaks the protocol. Lost or damaged bytes cannot cause that, so
    /// it is the peer's encoder and not the wire.
    #[must_use]
    pub const fn is_protocol_fault(self) -> bool {
        matches!(self, Self::BadJson | Self::TooLarge)
    }
}

/// The stream is damaged or out of step. The only safe answer is to end the connection and resume.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FrameError {
    pub code: FrameErrorCode,
    pub message: String,
}

impl FrameError {
    pub const NAME: &str = "FrameError";

    fn new(code: FrameErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// A message too large for one frame. Nothing of it was sent or kept.
///
/// A helper of 0.68.0 or older sends this text back in its reply, and the link reads it to name the error, so
/// the wording never changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "a {} byte {} body is over the {} byte limit",
    self.size(),
    if self.json_is_over() { "JSON" } else { "raw" },
    if self.json_is_over() { MAX_FRAME_JSON_BYTES } else { MAX_FRAME_RAW_BYTES }
)]
pub struct FrameTooLargeError {
    pub json_bytes: usize,
    pub raw_bytes: usize,
}

impl FrameTooLargeError {
    pub const NAME: &str = "FrameTooLargeError";

    const fn json_is_over(self) -> bool {
        self.json_bytes > MAX_FRAME_JSON_BYTES
    }

    const fn size(self) -> usize {
        if self.json_is_over() {
            self.json_bytes
        } else {
            self.raw_bytes
        }
    }
}

/// The size named by an overflow's text, which is all an older helper sends back of a [`FrameTooLargeError`].
#[must_use]
pub fn frame_overflow_size(message: &str) -> Option<u64> {
    let digits_at = |text: &str| {
        text.find(|character: char| !character.is_ascii_digit())
            .filter(|end| *end > 0)
    };
    let rest = message.strip_prefix("a ")?;
    let (size, rest) = rest.split_at(digits_at(rest)?);
    let rest = rest.strip_prefix(" byte ")?;
    let rest = rest
        .strip_prefix("JSON")
        .or_else(|| rest.strip_prefix("raw"))?;
    let rest = rest.strip_prefix(" body is over the ")?;
    let (_, rest) = rest.split_at(digits_at(rest)?);
    (rest == " byte limit").then(|| size.parse().ok())?
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedFrame {
    pub kind: u8,
    pub offset: u64,
    /// `None` when the frame carried no JSON body.
    pub json: Option<Value>,
    pub raw: Bytes,
    /// Header plus body, which is how far a sequenced frame moves its stream on.
    pub byte_length: u64,
}

impl DecodedFrame {
    #[must_use]
    pub const fn is_sequenced(&self) -> bool {
        is_sequenced_kind(self.kind)
    }
}

/// One frame as bytes.
///
/// # Errors
/// When a body is over its limit.
pub fn encode_frame(
    kind: u8,
    offset: u64,
    json: Option<&Value>,
    raw: &[u8],
) -> Result<Bytes, FrameTooLargeError> {
    let json = json.map(stringify).unwrap_or_default();
    if json.len() > MAX_FRAME_JSON_BYTES || raw.len() > MAX_FRAME_RAW_BYTES {
        return Err(FrameTooLargeError {
            json_bytes: json.len(),
            raw_bytes: raw.len(),
        });
    }
    Ok(assemble(kind, offset, json.as_bytes(), raw))
}

/// A frame that only steers its connection. Its JSON is small, so it cannot fail.
pub(crate) fn encode_control_frame(kind: u8, offset: u64, json: Option<&Value>) -> Bytes {
    let json = json.map(stringify).unwrap_or_default();
    assemble(kind, offset, json.as_bytes(), &[])
}

fn assemble(kind: u8, offset: u64, json: &[u8], raw: &[u8]) -> Bytes {
    // Both lengths passed their limits, or are a control frame's few bytes, so neither is cut short.
    let length = |bytes: &[u8]| u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    let mut body_crc = crc32fast::Hasher::new();
    body_crc.update(json);
    body_crc.update(raw);

    let mut frame = Vec::with_capacity(FRAME_HEADER_BYTES + json.len() + raw.len());
    frame.extend_from_slice(&FRAME_MAGIC.to_be_bytes());
    frame.extend_from_slice(&[kind, 0, 0, 0]);
    frame.extend_from_slice(&length(json).to_be_bytes());
    frame.extend_from_slice(&length(raw).to_be_bytes());
    frame.extend_from_slice(&offset.to_be_bytes());
    frame.extend_from_slice(&body_crc.finalize().to_be_bytes());
    let header_crc = crc32fast::hash(&frame);
    frame.extend_from_slice(&header_crc.to_be_bytes());
    frame.extend_from_slice(json);
    frame.extend_from_slice(raw);
    frame.into()
}

#[derive(Debug, Clone, Copy)]
struct Header {
    kind: u8,
    json_length: usize,
    raw_length: usize,
    offset: u64,
    payload_crc: u32,
}

fn parse_header(mut header: &[u8]) -> Result<Header, FrameError> {
    let computed_crc = crc32fast::hash(&header[..HEADER_CRC_COVERS_BYTES]);
    let magic = header.get_u32();
    if magic != FRAME_MAGIC {
        return Err(FrameError::new(
            FrameErrorCode::BadMagic,
            format!("expected the frame magic, found 0x{magic:x}"),
        ));
    }
    let kind = header.get_u8();
    header.advance(3);
    let json_length = header.get_u32() as usize;
    let raw_length = header.get_u32() as usize;
    let offset = header.get_u64();
    let payload_crc = header.get_u32();
    if header.get_u32() != computed_crc {
        return Err(FrameError::new(
            FrameErrorCode::BadHeaderCrc,
            "the frame header failed its checksum",
        ));
    }
    if json_length > MAX_FRAME_JSON_BYTES || raw_length > MAX_FRAME_RAW_BYTES {
        return Err(FrameError::new(
            FrameErrorCode::TooLarge,
            format!("a frame announced {json_length} JSON bytes and {raw_length} raw bytes"),
        ));
    }
    Ok(Header {
        kind,
        json_length,
        raw_length,
        offset,
        payload_crc,
    })
}

/// Cuts frames out of a byte stream that arrives in any pieces.
///
/// Any damage is an error, and the decoder then stays failed: the stream is not trusted again until a new
/// connection starts a new decoder at the resume offset.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffered: BytesMut,
    header: Option<Header>,
    next_offset: u64,
    failure: Option<FrameError>,
}

impl FrameDecoder {
    /// `expected_offset` is where the first sequenced frame has to start.
    #[must_use]
    pub fn new(expected_offset: u64) -> Self {
        Self {
            next_offset: expected_offset,
            ..Self::default()
        }
    }

    /// Where the next sequenced frame has to start.
    #[must_use]
    pub const fn next_offset(&self) -> u64 {
        self.next_offset
    }

    /// Move where the next sequenced frame has to start. The bytes already buffered stay.
    pub const fn set_expected_offset(&mut self, offset: u64) {
        self.next_offset = offset;
    }

    #[must_use]
    pub fn buffered_bytes(&self) -> usize {
        self.buffered.len()
    }

    /// Take the next piece of the stream, and give every frame it completes.
    ///
    /// # Errors
    /// When the stream is damaged. The frames before the damage in the same piece are lost with it, as in the
    /// original: none was handed out, so the resume brings them again.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<DecodedFrame>, FrameError> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        self.buffered.extend_from_slice(chunk);
        let mut frames = Vec::new();
        loop {
            match self.next_frame() {
                Ok(Some(frame)) => frames.push(frame),
                Ok(None) => return Ok(frames),
                Err(error) => {
                    self.failure = Some(error.clone());
                    return Err(error);
                }
            }
        }
    }

    fn next_frame(&mut self) -> Result<Option<DecodedFrame>, FrameError> {
        let header = match self.header {
            Some(header) => header,
            None => {
                let Some(bytes) = self.buffered.get(..FRAME_HEADER_BYTES) else {
                    return Ok(None);
                };
                let header = parse_header(bytes)?;
                if is_sequenced_kind(header.kind) && header.offset != self.next_offset {
                    return Err(FrameError::new(
                        FrameErrorCode::OffsetGap,
                        format!(
                            "expected a frame at offset {}, found {}",
                            self.next_offset, header.offset
                        ),
                    ));
                }
                *self.header.insert(header)
            }
        };
        let byte_length = FRAME_HEADER_BYTES + header.json_length + header.raw_length;
        if self.buffered.len() < byte_length {
            return Ok(None);
        }
        let frame = self.complete_frame(header, byte_length)?;
        self.header = None;
        Ok(Some(frame))
    }

    fn complete_frame(
        &mut self,
        header: Header,
        byte_length: usize,
    ) -> Result<DecodedFrame, FrameError> {
        let body = &self.buffered[FRAME_HEADER_BYTES..byte_length];
        if crc32fast::hash(body) != header.payload_crc {
            return Err(FrameError::new(
                FrameErrorCode::BadPayloadCrc,
                "the frame body failed its checksum",
            ));
        }
        let (json, raw) = body.split_at(header.json_length);
        let json = if json.is_empty() {
            None
        } else {
            Some(json::parse(json).map_err(|error| {
                // The original has the JavaScript parser's words here, which quote the input.
                FrameError::new(
                    FrameErrorCode::BadJson,
                    format!("the frame's JSON body does not parse: SyntaxError: {error}"),
                )
            })?)
        };
        let raw = Bytes::copy_from_slice(raw);
        self.buffered.advance(byte_length);
        let byte_length = byte_length as u64;
        if is_sequenced_kind(header.kind) {
            self.next_offset = self.next_offset.saturating_add(byte_length);
        }
        // The sender can no longer send what this side missed, so its stream picks up where it says. The owner
        // learns of the loss from the frame.
        if header.kind == frame_kind::RESET {
            self.next_offset = header.offset;
        }
        Ok(DecodedFrame {
            kind: header.kind,
            offset: header.offset,
            json,
            raw,
            byte_length,
        })
    }
}
