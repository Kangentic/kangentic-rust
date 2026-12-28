//! How bytes are cut into messages: one byte of kind, four of length, then the body.
//!
//! The connection is a local pipe, which loses and damages nothing, so there is no checksum. The body is
//! JSON, except where raw bytes travel: terminal input is the bytes themselves, and terminal output is
//! its 8-byte offset and then the bytes.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::LinkError;
use crate::message::{Failure, JoinFrom, RunId, TerminalId};

const HEADER_BYTES: usize = 5;
/// The room a message starts with.
const SMALL_FRAME_BYTES: usize = 256;
/// Above any answer the app gives. It bounds what a broken peer can make this side allocate.
pub(crate) const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
const READ_BYTES: usize = 64 * 1024;
const OFFSET_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Kind {
    /// The first frame each way, on either sort of connection.
    Hello = 1,
    /// A [`ToCore`] or a [`ToWindow`].
    Message = 2,
    Input = 3,
    Output = 4,
    /// Two offsets: output from the first up to the second is no longer held.
    Gap = 5,
    /// The terminal's last byte came before this offset, and no more will follow.
    Ended = 6,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        [
            Self::Hello,
            Self::Message,
            Self::Input,
            Self::Output,
            Self::Gap,
            Self::Ended,
        ]
        .into_iter()
        .find(|kind| *kind as u8 == byte)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub kind: Kind,
    pub body: Vec<u8>,
}

impl Frame {
    /// The offset a terminal frame starts with, and what follows it.
    pub fn offset(&self) -> Result<(u64, &[u8]), LinkError> {
        let (offset, rest) = self
            .body
            .split_first_chunk::<OFFSET_BYTES>()
            .ok_or(LinkError::Malformed("a terminal frame without its offset"))?;
        Ok((u64::from_be_bytes(*offset), rest))
    }
}

/// One frame, ready to write. `parts` are written one after another as its body.
pub(crate) fn encode(kind: Kind, parts: &[&[u8]]) -> Result<Vec<u8>, LinkError> {
    let bytes: usize = parts.iter().map(|part| part.len()).sum();
    let length = body_length(bytes)?;
    let mut frame = Vec::with_capacity(HEADER_BYTES + bytes);
    frame.push(kind as u8);
    frame.extend_from_slice(&length.to_be_bytes());
    for part in parts {
        frame.extend_from_slice(part);
    }
    Ok(frame)
}

/// Written behind the place of its header, so that a large message is not copied once more.
pub(crate) fn encode_json(kind: Kind, message: &impl Serialize) -> Result<Vec<u8>, LinkError> {
    // Most messages are small, and fit without growing.
    let mut frame = Vec::with_capacity(SMALL_FRAME_BYTES);
    frame.resize(HEADER_BYTES, 0);
    serde_json::to_writer(&mut frame, message)?;
    let length = body_length(frame.len() - HEADER_BYTES)?;
    frame[0] = kind as u8;
    frame[1..HEADER_BYTES].copy_from_slice(&length.to_be_bytes());
    Ok(frame)
}

fn body_length(bytes: usize) -> Result<u32, LinkError> {
    u32::try_from(bytes)
        .ok()
        .filter(|_| bytes <= MAX_BODY_BYTES)
        .ok_or(LinkError::TooLarge {
            bytes,
            limit: MAX_BODY_BYTES,
        })
}

/// Cuts frames out of a byte stream. Dropping an unfinished [`FrameReader::next`] loses nothing.
pub(crate) struct FrameReader<R> {
    reader: R,
    buffer: Vec<u8>,
    /// How much of `buffer` was already handed out.
    taken: usize,
    /// A frame whose body has not all come. It is read straight into its own place.
    unfinished: Option<Unfinished>,
}

struct Unfinished {
    frame: Frame,
    length: usize,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            buffer: Vec::new(),
            taken: 0,
            unfinished: None,
        }
    }

    /// The next frame, or `None` once the peer has gone.
    pub async fn next(&mut self) -> Result<Option<Frame>, LinkError> {
        loop {
            if let Some(frame) = self.take()? {
                return Ok(Some(frame));
            }
            let read = if let Some(Unfinished { frame, length }) = &mut self.unfinished {
                let missing = (*length - frame.body.len()) as u64;
                (&mut self.reader)
                    .take(missing)
                    .read_buf(&mut frame.body)
                    .await
            } else {
                self.buffer.drain(..self.taken);
                self.taken = 0;
                self.buffer.reserve(READ_BYTES);
                self.reader.read_buf(&mut self.buffer).await
            };
            // A peer can go in the middle of a frame. On a local pipe an error means that it went, too.
            if let Ok(0) | Err(_) = read {
                return Ok(None);
            }
        }
    }

    fn take(&mut self) -> Result<Option<Frame>, LinkError> {
        if self.unfinished.is_some() {
            let whole = self
                .unfinished
                .take_if(|unfinished| unfinished.frame.body.len() == unfinished.length);
            return Ok(whole.map(|unfinished| unfinished.frame));
        }
        let waiting = &self.buffer[self.taken..];
        let Some((&[kind, length @ ..], rest)) = waiting.split_first_chunk::<HEADER_BYTES>() else {
            return Ok(None);
        };
        let kind = Kind::from_byte(kind).ok_or(LinkError::Malformed("an unknown kind of frame"))?;
        let length = u32::from_be_bytes(length) as usize;
        if length > MAX_BODY_BYTES {
            return Err(LinkError::TooLarge {
                bytes: length,
                limit: MAX_BODY_BYTES,
            });
        }
        if let Some(body) = rest.get(..length) {
            let body = body.to_vec();
            self.taken += HEADER_BYTES + length;
            return Ok(Some(Frame { kind, body }));
        }
        let mut body = Vec::with_capacity(length);
        body.extend_from_slice(rest);
        self.taken = self.buffer.len();
        self.unfinished = Some(Unfinished {
            frame: Frame { kind, body },
            length,
        });
        Ok(None)
    }
}

/// What a window says first. `protocol` stays the first thing either end reads, in every version.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Hello {
    pub protocol: u64,
    pub purpose: Purpose,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Purpose {
    Control,
    Terminal {
        run: RunId,
        terminal: TerminalId,
        from: JoinFrom,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Welcome {
    pub protocol: u64,
    pub run: RunId,
    pub outcome: Outcome,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Outcome {
    Control,
    /// The offset the window's output starts at.
    Joined(u64),
    OtherProtocol,
    OtherRun,
    UnknownTerminal,
    PastEnd {
        end: u64,
    },
}

/// The version in a [`Hello`] or a [`Welcome`], whatever else is in it.
#[derive(Deserialize)]
pub(crate) struct AnyVersion {
    pub protocol: u64,
}

/// `id` is the window's own number for the request or the subscription.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ToCore {
    Request {
        id: u64,
        name: String,
        params: Box<RawValue>,
    },
    Follow {
        id: u64,
        name: String,
    },
    Unfollow {
        id: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ToWindow {
    Answer {
        id: u64,
        value: Box<RawValue>,
    },
    Failed {
        id: u64,
        failure: Failure,
    },
    /// Nothing answers to the name the window used.
    UnknownName {
        id: u64,
    },
    Whole {
        id: u64,
        revision: u64,
        state: Box<RawValue>,
    },
    Change {
        id: u64,
        revision: u64,
        change: Box<RawValue>,
    },
}

/// The [`ToWindow`] messages that can be large, as the sending end writes them: from the value itself, with no
/// text of it made first and no copy for each window.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FromCore<'value, Value: ?Sized> {
    Answer {
        id: u64,
        value: &'value Value,
    },
    Change {
        id: u64,
        revision: u64,
        change: &'value Value,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    }

    proptest! {
        #[test]
        fn any_cut_of_the_bytes_gives_the_same_frames_back(
            bodies in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..300), 0..12),
            piece in 1_usize..50,
        ) {
            let mut wire = Vec::new();
            for body in &bodies {
                wire.extend(encode(Kind::Input, &[body]).unwrap());
            }
            let read = runtime().block_on(async {
                let (mut sender, receiver) = tokio::io::duplex(piece);
                let writing = async move {
                    tokio::io::AsyncWriteExt::write_all(&mut sender, &wire).await.unwrap();
                    drop(sender);
                };
                let reading = async {
                    let mut reader = FrameReader::new(receiver);
                    let mut read = Vec::new();
                    while let Some(frame) = reader.next().await.unwrap() {
                        read.push(frame.body);
                    }
                    read
                };
                tokio::join!(writing, reading).1
            });
            prop_assert_eq!(read, bodies);
        }
    }

    #[test]
    fn refuses_a_length_over_the_limit_before_its_body_arrives() {
        let mut wire = vec![Kind::Message as u8];
        wire.extend(u32::MAX.to_be_bytes());
        let refused = runtime().block_on(FrameReader::new(wire.as_slice()).next());
        assert!(
            matches!(refused, Err(LinkError::TooLarge { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_kind_it_does_not_know() {
        let refused = runtime().block_on(FrameReader::new([0_u8, 0, 0, 0, 0].as_slice()).next());
        assert!(
            matches!(refused, Err(LinkError::Malformed(_))),
            "{refused:?}"
        );
    }

    #[test]
    fn a_dropped_read_loses_nothing() {
        runtime().block_on(async {
            let (mut sender, receiver) = tokio::io::duplex(1024);
            let mut reader = FrameReader::new(receiver);
            let wire = encode(Kind::Input, &[b"hello"]).unwrap();
            for byte in wire {
                // Polled once and dropped, with the frame still incomplete.
                tokio::select! { biased; _ = reader.next() => panic!("too early"), () = std::future::ready(()) => {} }
                tokio::io::AsyncWriteExt::write_all(&mut sender, &[byte]).await.unwrap();
            }
            assert_eq!(reader.next().await.unwrap().unwrap().body, b"hello");
        });
    }
}
