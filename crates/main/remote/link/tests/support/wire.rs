//! A connection in memory: what one end writes, the other end reads.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use kangentic_remote_link::connection::{Connection, StreamEvent};
use kangentic_remote_link::protocol::frame_codec::{
    MAX_FRAME_JSON_BYTES, encode_frame, frame_kind,
};
use kangentic_remote_link::protocol::resume_endpoint::LinkStream;
use tokio::sync::mpsc;
use tokio::time::sleep;

/// Far more than a test writes between two reads.
const ROOM: usize = 1 << 16;

struct End {
    this: mpsc::Sender<StreamEvent>,
    peer: mpsc::Sender<StreamEvent>,
}

impl LinkStream for End {
    fn write(&mut self, bytes: Bytes) {
        // An end nobody reads any more takes nothing.
        let _ = self.peer.try_send(StreamEvent::Data(bytes));
    }

    fn queued_bytes(&self) -> usize {
        0
    }

    fn end(&mut self, _destroy_after: Duration) {
        let _ = self.peer.try_send(StreamEvent::Ended);
    }

    fn destroy(&mut self) {
        let _ = self.this.try_send(StreamEvent::Closed);
        let _ = self.peer.try_send(StreamEvent::Closed);
    }
}

/// Cuts the connection from outside.
pub struct Cut(End);

impl Cut {
    pub fn now(mut self) {
        self.0.destroy();
    }
}

/// The two ends of one connection, and what cuts it.
pub fn wire() -> (Connection, Connection, Cut) {
    let (to_first, first) = mpsc::channel(ROOM);
    let (to_second, second) = mpsc::channel(ROOM);
    let end = |this: &mpsc::Sender<StreamEvent>, peer: &mpsc::Sender<StreamEvent>| End {
        this: this.clone(),
        peer: peer.clone(),
    };
    let cut = Cut(end(&to_first, &to_second));
    let connection = |output: End, input| Connection {
        output: Box::new(output),
        input,
    };
    (
        connection(end(&to_first, &to_second), first),
        connection(end(&to_second, &to_first), second),
        cut,
    )
}

struct SlowEnd {
    end: End,
    chunks: mpsc::UnboundedSender<Bytes>,
    queued: Arc<AtomicUsize>,
}

impl LinkStream for SlowEnd {
    fn write(&mut self, bytes: Bytes) {
        self.queued.fetch_add(bytes.len(), Ordering::Relaxed);
        let _ = self.chunks.send(bytes);
    }

    fn queued_bytes(&self) -> usize {
        self.queued.load(Ordering::Relaxed)
    }

    fn end(&mut self, destroy_after: Duration) {
        self.end.end(destroy_after);
    }

    fn destroy(&mut self) {
        self.end.destroy();
    }
}

/// A connection whose second end sends no faster than this. A chunk counts as queued until all of it left.
pub fn slow_wire(bytes_per_second: usize) -> (Connection, Connection) {
    const PIECES_PER_SECOND: usize = 100;
    let (to_first, first) = mpsc::channel(ROOM);
    let (to_second, second) = mpsc::channel(ROOM);
    let fast = End {
        this: to_first.clone(),
        peer: to_second.clone(),
    };
    let (chunks, mut waiting) = mpsc::unbounded_channel::<Bytes>();
    let queued = Arc::new(AtomicUsize::new(0));
    let slow = SlowEnd {
        end: End {
            this: to_second,
            peer: to_first.clone(),
        },
        chunks,
        queued: Arc::clone(&queued),
    };
    tokio::spawn(async move {
        while let Some(chunk) = waiting.recv().await {
            let mut left = chunk.clone();
            while !left.is_empty() {
                let piece = left.split_to(left.len().min(bytes_per_second / PIECES_PER_SECOND));
                sleep(
                    Duration::from_secs(1) * u32::try_from(piece.len()).unwrap_or(u32::MAX)
                        / u32::try_from(bytes_per_second).unwrap_or(u32::MAX),
                )
                .await;
                if to_first.send(StreamEvent::Data(piece)).await.is_err() {
                    return;
                }
            }
            queued.fetch_sub(chunk.len(), Ordering::Relaxed);
        }
    });
    let connection = |output, input| Connection { output, input };
    (
        connection(Box::new(fast), first),
        connection(Box::new(slow), second),
    )
}

/// A connection that brings these to whoever holds it, and takes what is written without a reader.
pub fn brings(events: Vec<StreamEvent>) -> Connection {
    let (mut connection, _, _) = wire();
    let (sender, input) = mpsc::channel(ROOM);
    for event in events {
        sender.try_send(event).unwrap();
    }
    connection.input = input;
    connection
}

/// A frame whose header passes its checksum and announces more than a frame may carry.
pub fn oversized_frame() -> Bytes {
    let frame = encode_frame(frame_kind::MESSAGE, 0, None, &[]).unwrap();
    let mut frame = frame.to_vec();
    let length = u32::try_from(MAX_FRAME_JSON_BYTES + 1).unwrap();
    frame[8..12].copy_from_slice(&length.to_be_bytes());
    let checksum = crc32fast::hash(&frame[..28]);
    frame[28..32].copy_from_slice(&checksum.to_be_bytes());
    frame.into()
}
