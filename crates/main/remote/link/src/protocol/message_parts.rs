//! A message from the helper that is too large for one frame crosses the link in parts.
//!
//! The whole message is packed into one buffer (a 4-byte JSON length, the JSON as UTF-8, then the raw bytes)
//! and cut into pieces, each the raw body of a `{ t: 'part' }` frame. The receiver joins the bytes before it
//! reads any, so a cut through a character does no harm.
//!
//! - The sequenced stream keeps the parts in order and sends them back to back, so joining needs only the next
//!   index. A part out of order, or a total past the cap, is the peer's encoder at fault, never the wire.
//! - The cap is well below what the endpoint keeps for a resume, so a drop in the middle of a message can still
//!   replay all of it.
//! - Only a link that says it joins parts is sent them. An older one drops a kind of message it does not know,
//!   so it gets a named error instead.

use bytes::{Bytes, BytesMut};
use kangentic_shared_domain::js::stringify;
use serde_json::{Value, json};

use crate::json;

/// Raw bytes in one part, under the frame's cap with room to spare.
pub const MESSAGE_PART_BYTES: usize = 512 * 1024;
/// The largest message sent in parts. A session's whole output is 2.25 million UTF-16 units, and each can take three bytes.
pub const MAX_SPLIT_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
/// What a link puts in its hello identity to say it joins parts.
pub const JOINS_PARTS_IDENTITY_KEY: &str = "joinsParts";

const LENGTH_PREFIX_BYTES: usize = 4;

/// Which message a part belongs to, and where in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartHeader {
    pub split_id: u64,
    pub index: u64,
    pub last: bool,
}

impl PartHeader {
    #[must_use]
    pub fn to_json(self) -> Value {
        json!({ "t": "part", "splitId": self.split_id, "index": self.index, "last": self.last })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagePart {
    pub header: PartHeader,
    pub raw: Bytes,
}

/// A whole message: its JSON and its raw bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct JoinedMessage {
    pub json: Value,
    pub raw: Bytes,
}

/// How large the packed message would be, from the sizes the frame codec already measured.
#[must_use]
pub const fn packed_message_bytes(json_bytes: usize, raw_bytes: usize) -> usize {
    LENGTH_PREFIX_BYTES + json_bytes + raw_bytes
}

/// Cut one message into parts of at most `part_bytes` raw bytes each.
#[must_use]
pub fn split_message(
    split_id: u64,
    json: &Value,
    raw: &[u8],
    part_bytes: usize,
) -> Vec<MessagePart> {
    let json = stringify(json);
    let mut packed = BytesMut::with_capacity(packed_message_bytes(json.len(), raw.len()));
    // A message past the cap is refused before it gets here, so its length fits.
    packed.extend_from_slice(&u32::try_from(json.len()).unwrap_or(u32::MAX).to_be_bytes());
    packed.extend_from_slice(json.as_bytes());
    packed.extend_from_slice(raw);
    let packed = packed.freeze();
    let part_bytes = part_bytes.max(1);
    (0..packed.len())
        .step_by(part_bytes)
        .zip(0..)
        .map(|(start, index)| {
            let end = packed.len().min(start + part_bytes);
            let last = end == packed.len();
            MessagePart {
                header: PartHeader {
                    split_id,
                    index,
                    last,
                },
                raw: packed.slice(start..end),
            }
        })
        .collect()
}

/// A part that breaks the protocol. The text is fixed words and numbers only, because a joined body can hold
/// a terminal's output.
#[derive(Debug, thiserror::Error)]
pub enum MessagePartError {
    #[error("part {index} of message {split_id} arrived out of order")]
    OutOfOrder { index: u64, split_id: u64 },
    #[error("a message in parts passed the {0} byte limit")]
    TooLarge(usize),
    #[error("a message in parts is shorter than its length prefix")]
    NoLengthPrefix,
    #[error("a message in parts names more JSON than it holds")]
    JsonCutShort,
    #[error("a message in parts does not parse")]
    NotJson(#[source] serde_json::Error),
}

impl MessagePartError {
    pub const NAME: &str = "MessagePartError";
}

/// Joins the parts of one message at a time, in the order the stream delivers them.
#[derive(Debug)]
pub struct MessagePartJoiner {
    max_bytes: usize,
    state: Joining,
}

#[derive(Debug, Default)]
enum Joining {
    /// Between messages.
    #[default]
    Idle,
    Message {
        split_id: u64,
        next_index: u64,
        packed: BytesMut,
    },
    /// The start of a message is lost: its remaining parts are dropped until the next message begins.
    Discarding,
}

impl Default for MessagePartJoiner {
    fn default() -> Self {
        Self::new(MAX_SPLIT_MESSAGE_BYTES)
    }
}

impl MessagePartJoiner {
    #[must_use]
    pub const fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            state: Joining::Idle,
        }
    }

    /// Add a part. Gives the message once its last part is in.
    ///
    /// # Errors
    /// When the part is out of order, the message is past the cap, or what was joined is no message. The rest
    /// of a message cut short here is dropped quietly, so one fault is one report.
    pub fn push(
        &mut self,
        header: PartHeader,
        raw: &[u8],
    ) -> Result<Option<JoinedMessage>, MessagePartError> {
        let mut packed = match std::mem::take(&mut self.state) {
            _ if header.index == 0 => BytesMut::new(),
            Joining::Discarding => {
                self.state = Joining::Discarding;
                return Ok(None);
            }
            Joining::Message {
                split_id,
                next_index,
                packed,
            } if split_id == header.split_id && next_index == header.index => packed,
            _ => {
                self.abandon();
                return Err(MessagePartError::OutOfOrder {
                    index: header.index,
                    split_id: header.split_id,
                });
            }
        };
        if packed.len() + raw.len() > self.max_bytes {
            self.abandon();
            return Err(MessagePartError::TooLarge(self.max_bytes));
        }
        packed.extend_from_slice(raw);
        if !header.last {
            self.state = Joining::Message {
                split_id: header.split_id,
                next_index: header.index.saturating_add(1),
                packed,
            };
            return Ok(None);
        }
        unpack(packed.freeze()).map(Some)
    }

    /// The stream skipped bytes, so a message being joined, or one whose first parts fell in the gap, can never
    /// be whole. Its parts are dropped until the next message's first part, without a fault.
    pub fn abandon(&mut self) {
        self.state = Joining::Discarding;
    }
}

fn unpack(packed: Bytes) -> Result<JoinedMessage, MessagePartError> {
    let Some((prefix, rest)) = packed.split_first_chunk::<LENGTH_PREFIX_BYTES>() else {
        return Err(MessagePartError::NoLengthPrefix);
    };
    let json_length = u32::from_be_bytes(*prefix) as usize;
    let json = rest
        .get(..json_length)
        .ok_or(MessagePartError::JsonCutShort)?;
    let json = json::parse(json).map_err(MessagePartError::NotJson)?;
    Ok(JoinedMessage {
        json,
        raw: packed.slice(LENGTH_PREFIX_BYTES + json_length..),
    })
}
