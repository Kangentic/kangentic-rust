//! A socket as a [`Connection`], with what Node's `net.Socket` does around its end.

use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc};
use tokio::time::sleep;

use crate::connection::{Connection, StreamEvent};
use crate::error::RemoteError;
use crate::node_error::stream_error;
use crate::process::{ProgramWrite, ProgramWriter, ProgramWrites};
use crate::protocol::resume_endpoint::LinkStream;

/// The most that is read at once.
pub(super) const READ_BYTES: usize = 64 * 1024;
/// Pieces nobody has read yet. With more than these waiting, the peer waits too.
const UNREAD_EVENTS: usize = 64;

/// Read and write a socket in the background. It needs a Tokio runtime.
#[must_use]
pub fn connection_over(socket: impl AsyncRead + AsyncWrite + Send + 'static) -> Connection {
    let (events, input) = mpsc::channel(UNREAD_EVENTS);
    let (writer, writes) = ProgramWriter::new();
    let cut = Arc::new(Notify::new());
    let runtime = Handle::current();
    runtime.spawn(carry(
        socket,
        events,
        writer.clone(),
        writes,
        Arc::clone(&cut),
    ));
    Connection {
        output: Box::new(SocketOutput {
            writer,
            cut,
            runtime,
        }),
        input,
    }
}

struct SocketOutput {
    writer: ProgramWriter,
    cut: Arc<Notify>,
    runtime: Handle,
}

impl LinkStream for SocketOutput {
    fn write(&mut self, bytes: Bytes) {
        self.writer.write(bytes);
    }

    fn queued_bytes(&self) -> usize {
        self.writer.waiting_bytes()
    }

    fn end(&mut self, destroy_after: Duration) {
        self.writer.end();
        let cut = Arc::clone(&self.cut);
        self.runtime.spawn(async move {
            sleep(destroy_after).await;
            cut.notify_one();
        });
    }

    fn destroy(&mut self) {
        self.cut.notify_one();
    }
}

/// Carry both directions until both ended, one broke, or the connection is cut.
async fn carry(
    socket: impl AsyncRead + AsyncWrite,
    events: mpsc::Sender<StreamEvent>,
    writer: ProgramWriter,
    writes: ProgramWrites,
    cut: Arc<Notify>,
) {
    let (from_peer, to_peer) = tokio::io::split(socket);
    let failure = {
        let both =
            async { tokio::try_join!(read(from_peer, &events, &writer), write(to_peer, writes)) };
        tokio::select! {
            biased;
            () = cut.notified() => None,
            ended = both => ended.err(),
        }
    };
    if let Some(error) = failure {
        tell(&events, StreamEvent::Failed(error.message)).await;
    }
    tell(&events, StreamEvent::Closed).await;
}

/// When the peer sends no more, this end closes too, once what waits is written: `allowHalfOpen` is off.
async fn read(
    mut from_peer: impl AsyncRead + Unpin,
    events: &mpsc::Sender<StreamEvent>,
    writer: &ProgramWriter,
) -> Result<(), RemoteError> {
    let mut buffer = BytesMut::new();
    loop {
        buffer.reserve(READ_BYTES);
        let read = from_peer
            .read_buf(&mut buffer)
            .await
            .map_err(|error| stream_error(&error, "read"))?;
        if read == 0 {
            tell(events, StreamEvent::Ended).await;
            writer.end();
            return Ok(());
        }
        tell(events, StreamEvent::Data(buffer.split().freeze())).await;
    }
}

async fn write(
    mut to_peer: impl AsyncWrite + Unpin,
    mut writes: ProgramWrites,
) -> Result<(), RemoteError> {
    let failed = |error| stream_error(&error, "write");
    while let Some(ProgramWrite::Bytes(bytes)) = writes.next().await {
        to_peer.write_all(&bytes).await.map_err(failed)?;
        writes.taken(bytes.len());
    }
    // A peer that is gone has nothing left to be told.
    let _ = to_peer.shutdown().await;
    Ok(())
}

/// A reader that is gone misses the rest.
async fn tell(events: &mpsc::Sender<StreamEvent>, event: StreamEvent) {
    let _ = events.send(event).await;
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;

    #[tokio::test]
    async fn carries_both_ways_and_ends_with_the_peer() {
        let (near, mut far) = duplex(8);
        let mut connection = connection_over(near);
        connection
            .output
            .write(Bytes::from_static(b"more than fits at once"));
        assert_eq!(connection.output.queued_bytes(), 22);
        let mut written = [0; 22];
        far.read_exact(&mut written).await.unwrap();
        assert_eq!(&written, b"more than fits at once");

        far.write_all(b"answer").await.unwrap();
        assert_eq!(
            connection.input.recv().await,
            Some(StreamEvent::Data(Bytes::from_static(b"answer")))
        );
        assert_eq!(connection.output.queued_bytes(), 0);
        far.shutdown().await.unwrap();
        assert_eq!(connection.input.recv().await, Some(StreamEvent::Ended));
        assert_eq!(connection.input.recv().await, Some(StreamEvent::Closed));
        assert_eq!(far.read(&mut written).await.unwrap(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn an_end_carries_what_waits_and_is_cut_after_a_while() {
        let (near, mut far) = duplex(64);
        let mut connection = connection_over(near);
        connection.output.write(Bytes::from_static(b"goodbye"));
        connection.output.end(Duration::from_secs(1));
        let mut said = Vec::new();
        far.read_to_end(&mut said).await.unwrap();
        assert_eq!(said, b"goodbye");
        // The peer keeps its own side open, so only the cut ends it.
        assert_eq!(connection.input.recv().await, Some(StreamEvent::Closed));
        assert!(far.write_all(b"late").await.is_err());
    }

    #[tokio::test]
    async fn a_peer_that_is_gone_breaks_the_write() {
        let (near, far) = duplex(8);
        let mut connection = connection_over(near);
        connection.output.destroy();
        assert_eq!(connection.input.recv().await, Some(StreamEvent::Closed));
        drop(far);

        let (near, far) = duplex(8);
        let mut connection = connection_over(near);
        connection
            .output
            .write(Bytes::from_static(b"nobody reads this"));
        drop(far);
        let mut told = Vec::new();
        while let Some(event) = connection.input.recv().await {
            told.push(event);
        }
        assert!(
            told.contains(&StreamEvent::Failed("write EPIPE".to_owned())),
            "{told:?}"
        );
        assert_eq!(told.last(), Some(&StreamEvent::Closed));
    }
}
