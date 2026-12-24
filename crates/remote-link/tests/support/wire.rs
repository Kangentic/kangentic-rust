//! A connection in memory: what one end writes, the other end reads.

use std::time::Duration;

use bytes::Bytes;
use kangentic_remote_link::connection::{Connection, StreamEvent};
use kangentic_remote_link::protocol::resume_endpoint::LinkStream;
use tokio::sync::mpsc;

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
