//! What one terminal wrote, numbered by byte, held so that a window can leave and come back.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::Instant;

use crate::message::JoinFrom;

/// How much a terminal keeps, and when a window that falls behind holds it up.
///
/// All but the first two are the values 0.74.0 uses between a terminal and its window, and so is how they are
/// counted (`backpressure-controller.ts`).
#[derive(Debug, Clone, Copy)]
pub struct OutputLimits {
    /// The most bytes kept for a window that has yet to take them. More than `pause_at`, or a window that is
    /// only a little slow loses output.
    pub retain: usize,
    /// Bytes kept of what nobody waits for: for a window whose connection breaks, and for one that reads a new
    /// terminal from its start. A window that finds less than it wants is told, and asks for the screen again.
    pub settled: usize,
    /// A window this many bytes behind holds the source up.
    pub pause_at: u64,
    /// The source goes on once that window is down to this.
    pub resume_at: u64,
    /// A window that held the source up and has taken nothing for this long is let go of: what it was
    /// behind by no longer counts.
    pub stall: Duration,
    /// After that it holds the source up again only at this many bytes, until it takes something.
    pub pause_stalled_at: u64,
}

impl Default for OutputLimits {
    fn default() -> Self {
        Self {
            retain: 2 * 1024 * 1024,
            settled: 256 * 1024,
            pause_at: 1024 * 1024,
            resume_at: 256 * 1024,
            stall: Duration::from_secs(10),
            pause_stalled_at: 8 * 1024 * 1024,
        }
    }
}

/// One terminal's output. The process that owns the terminal appends, and any number of windows read.
pub struct TerminalOutput {
    limits: OutputLimits,
    held: Mutex<Held>,
    /// More output, or the end of it.
    grew: Notify,
    /// A window took some, came or left.
    moved: Notify,
}

struct Held {
    bytes: VecDeque<u8>,
    /// The offset of the first byte in `bytes`.
    start: u64,
    ended: bool,
    /// Where windows were told to read on from, and until when each is waited for.
    promised: Vec<(u64, Instant)>,
    readers: HashMap<u64, Reader>,
    next_reader: u64,
}

struct Reader {
    /// Every byte before this one has been handed to the window's connection.
    position: u64,
    /// Bytes it has yet to take, without those it was let off when it stalled.
    behind: u64,
    /// When it last took something, or when it began to hold the source up.
    progress: Instant,
    holding: bool,
    /// Let go of, and it has taken nothing since.
    stalled: bool,
}

impl Held {
    fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    /// How many bytes to keep once the output ends at `end`.
    fn wanted(&mut self, end: u64, limits: &OutputLimits) -> usize {
        if !self.promised.is_empty() {
            let now = Instant::now();
            self.promised.retain(|(_, until)| *until > now);
        }
        let promised = self.promised.iter().map(|(from, _)| *from);
        let waited_for = self.readers.values().map(|reader| reader.position);
        let oldest = waited_for.chain(promised).min().unwrap_or(end);
        // One that does not fit is more than `retain` in any case.
        let waits = usize::try_from(end.saturating_sub(oldest)).unwrap_or(usize::MAX);
        waits.max(limits.settled).min(limits.retain)
    }

    /// Gives back what a window that was behind has taken, also when the terminal writes no more.
    fn settle(&mut self, limits: &OutputLimits) {
        if self.bytes.capacity() > 2 * limits.settled {
            let wanted = self.wanted(self.end(), limits);
            if wanted == limits.settled {
                let over = self.bytes.len().saturating_sub(wanted);
                self.bytes.drain(..over);
                self.start += over as u64;
                self.bytes.shrink_to(wanted);
            }
        }
    }
}

impl TerminalOutput {
    pub(crate) fn new(limits: OutputLimits) -> Self {
        Self {
            limits,
            held: Mutex::new(Held {
                bytes: VecDeque::new(),
                start: 0,
                ended: false,
                promised: Vec::new(),
                readers: HashMap::new(),
                next_reader: 0,
            }),
            grew: Notify::new(),
            moved: Notify::new(),
        }
    }

    /// Add what the terminal wrote. It never waits: past the limit the oldest bytes go. Wait for
    /// [`room`](Self::room) before reading more from the terminal, so that a slow window slows it down.
    pub fn append(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        {
            let mut held = self.lock();
            let end = held.end() + bytes.len() as u64;
            let retain = held.wanted(end, &self.limits);
            for reader in held.readers.values_mut() {
                reader.behind += bytes.len() as u64;
            }
            // What goes, goes first, and the room grows to what may be kept and no further.
            let kept = &bytes[bytes.len().saturating_sub(retain)..];
            let over = (held.bytes.len() + kept.len()).saturating_sub(retain);
            held.bytes.drain(..over);
            held.start += (over + bytes.len() - kept.len()) as u64;
            let length = held.bytes.len();
            let needed = length + kept.len();
            if needed > held.bytes.capacity() {
                let room = if retain > self.limits.settled {
                    // A window is behind. With no room to spare each piece would move all that waits for it.
                    (needed + needed / 4).min(self.limits.retain)
                } else {
                    (2 * held.bytes.capacity()).min(retain)
                };
                held.bytes.reserve_exact(room.max(needed) - length);
            } else if held.bytes.capacity() > 2 * needed.max(self.limits.settled) {
                // A window was behind and is not any more.
                held.bytes.shrink_to(needed.max(self.limits.settled));
            }
            held.bytes.extend(kept);
        }
        self.grew.notify_waiters();
    }

    /// The terminal has written its last byte. A window reads what is held and then learns of the end.
    pub fn end(&self) {
        self.lock().ended = true;
        self.grew.notify_waiters();
    }

    /// The offset the next byte will have: what a screen snapshot taken now is "as of". What comes after it is
    /// kept for the window that will read on from there, for as long as a window may stall.
    #[must_use]
    pub fn offset(&self) -> u64 {
        let mut held = self.lock();
        let end = held.end();
        let now = Instant::now();
        held.promised.retain(|(_, until)| *until > now);
        held.promised.push((end, now + self.limits.stall));
        end
    }

    /// The bytes still held, and the offset of the first.
    #[must_use]
    pub fn held(&self) -> (u64, Vec<u8>) {
        let held = self.lock();
        (held.start, held.bytes.iter().copied().collect())
    }

    /// How many windows are reading this terminal.
    #[must_use]
    pub fn windows(&self) -> usize {
        self.lock().readers.len()
    }

    /// Wait until no window is too far behind. With no window reading it returns at once, so a closed
    /// window never stops an agent.
    pub async fn room(&self) {
        loop {
            let moved = self.moved.notified();
            tokio::pin!(moved);
            moved.as_mut().enable();
            let Some(released_at) = self.held_up_until() else {
                return;
            };
            tokio::select! {
                () = moved => {}
                () = tokio::time::sleep_until(released_at) => {}
            }
        }
    }

    /// When the source may go on whatever the windows do, or `None` when nothing holds it up now.
    fn held_up_until(&self) -> Option<Instant> {
        let limits = &self.limits;
        let mut held = self.lock();
        let now = Instant::now();
        let mut until = None;
        for reader in held.readers.values_mut() {
            if !reader.holding {
                let limit = if reader.stalled {
                    limits.pause_stalled_at
                } else {
                    limits.pause_at
                };
                if reader.behind < limit {
                    continue;
                }
                reader.holding = true;
                reader.progress = now;
            } else if reader.behind <= limits.resume_at {
                reader.holding = false;
                continue;
            }
            let released_at = reader.progress + limits.stall;
            if released_at > now {
                until = until.max(Some(released_at));
            } else {
                reader.behind = 0;
                reader.holding = false;
                reader.stalled = true;
            }
        }
        until
    }

    /// Start reading for one window. The error is the end, when `from` is past it.
    pub(crate) fn join(self: &Arc<Self>, from: JoinFrom) -> Result<OutputReader, u64> {
        let mut held = self.lock();
        let end = held.end();
        let position = match from {
            // Not the first byte held, or the window would never learn that there was more.
            JoinFrom::Oldest => 0,
            JoinFrom::Offset(asked) if asked > end => return Err(end),
            JoinFrom::Offset(asked) => asked,
        };
        // The window that was waited for. From here on its own place keeps what it needs.
        if let Some(place) = held.promised.iter().position(|(from, _)| *from == position) {
            held.promised.swap_remove(place);
        }
        let id = held.next_reader;
        held.next_reader += 1;
        held.readers.insert(
            id,
            Reader {
                position,
                behind: end - position,
                progress: Instant::now(),
                holding: false,
                stalled: false,
            },
        );
        Ok(OutputReader {
            output: Arc::clone(self),
            id,
            position,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Chunk {
    Bytes { at: u64, bytes: Vec<u8> },
    Gap { from: u64, to: u64 },
    Ended { at: u64 },
}

/// One window's place in a terminal's output.
pub(crate) struct OutputReader {
    output: Arc<TerminalOutput>,
    id: u64,
    position: u64,
}

impl OutputReader {
    pub fn position(&self) -> u64 {
        self.position
    }

    /// The next piece, at most `limit` bytes. Asking for it says the piece before was delivered.
    pub async fn next(&mut self, limit: usize) -> Chunk {
        self.delivered();
        loop {
            // Cloned, so that the wait does not borrow `self`.
            let output = Arc::clone(&self.output);
            let grew = output.grew.notified();
            tokio::pin!(grew);
            grew.as_mut().enable();
            if let Some(chunk) = self.take(limit) {
                return chunk;
            }
            grew.await;
        }
    }

    fn delivered(&self) {
        {
            let mut held = self.output.lock();
            let Some(reader) = held.readers.get_mut(&self.id) else {
                return;
            };
            if reader.position == self.position {
                return;
            }
            // After a stall this also takes off bytes that were let go of, as the original does.
            reader.behind = reader
                .behind
                .saturating_sub(self.position - reader.position);
            reader.position = self.position;
            reader.progress = Instant::now();
            reader.stalled = false;
            held.settle(&self.output.limits);
        }
        self.output.moved.notify_waiters();
    }

    fn take(&mut self, limit: usize) -> Option<Chunk> {
        let held = self.output.lock();
        let at = self.position;
        if at < held.start {
            self.position = held.start;
            return Some(Chunk::Gap {
                from: at,
                to: held.start,
            });
        }
        // It fits: `at` is at most the end, and what is held is in memory.
        let skip = (at - held.start) as usize;
        let count = limit.min(held.bytes.len() - skip);
        if count == 0 {
            return held.ended.then_some(Chunk::Ended { at });
        }
        let (front, back) = held.bytes.as_slices();
        let mut bytes = Vec::with_capacity(count);
        if skip < front.len() {
            bytes.extend_from_slice(&front[skip..front.len().min(skip + count)]);
        }
        if bytes.len() < count {
            let from = skip.saturating_sub(front.len());
            bytes.extend_from_slice(&back[from..from + count - bytes.len()]);
        }
        self.position += count as u64;
        Some(Chunk::Bytes { at, bytes })
    }
}

impl Drop for OutputReader {
    fn drop(&mut self) {
        {
            let mut held = self.output.lock();
            held.readers.remove(&self.id);
            held.settle(&self.output.limits);
        }
        self.output.moved.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::future::Future;
    use std::task::Poll;

    const SMALL: OutputLimits = OutputLimits {
        retain: 100,
        settled: 100,
        pause_at: 40,
        resume_at: 10,
        stall: Duration::from_secs(10),
        pause_stalled_at: 320,
    };

    fn output(limits: OutputLimits) -> Arc<TerminalOutput> {
        Arc::new(TerminalOutput::new(limits))
    }

    /// Whether the source has to wait at this moment.
    async fn waits(output: &TerminalOutput) -> bool {
        let mut room = Box::pin(output.room());
        std::future::poll_fn(|context| Poll::Ready(room.as_mut().poll(context).is_pending())).await
    }

    proptest! {
        #[test]
        fn a_reader_gets_each_byte_once_and_names_what_it_missed(
            steps in prop::collection::vec((prop::collection::vec(any::<u8>(), 0..60), 0_usize..4, 1_usize..50), 1..40),
        ) {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            runtime.block_on(async {
                let output = output(SMALL);
                let mut written = Vec::new();
                let mut reader = output.join(JoinFrom::Oldest).unwrap();
                let mut expected = 0_u64;
                let mut check = |chunk: Chunk, written: &[u8]| match chunk {
                    Chunk::Bytes { at, bytes } => {
                        assert_eq!(at, expected);
                        assert_eq!(bytes, &written[at as usize..at as usize + bytes.len()]);
                        expected += bytes.len() as u64;
                        true
                    }
                    Chunk::Gap { from, to } => {
                        assert_eq!(from, expected);
                        assert!(to > from && to as usize == written.len() - SMALL.retain);
                        expected = to;
                        true
                    }
                    Chunk::Ended { at } => {
                        assert_eq!(at as usize, written.len());
                        assert_eq!(at, expected);
                        false
                    }
                };
                for (bytes, reads, limit) in steps {
                    written.extend_from_slice(&bytes);
                    output.append(&bytes);
                    for _ in 0..reads {
                        if reader.position() == output.offset() {
                            // Leave and come back where it stopped.
                            reader = output.join(JoinFrom::Offset(reader.position())).unwrap();
                            break;
                        }
                        assert!(check(reader.next(limit).await, &written));
                    }
                }
                output.end();
                while check(reader.next(7).await, &written) {}
            });
        }
    }

    #[tokio::test]
    async fn nobody_reading_never_holds_the_source_up() {
        let output = output(SMALL);
        for _ in 0..50 {
            output.append(&[b'x'; 30]);
            assert!(!waits(&output).await);
        }
        assert_eq!(output.held(), (1400, vec![b'x'; 100]));
    }

    #[tokio::test]
    async fn a_window_behind_holds_the_source_up_until_it_has_nearly_caught_up() {
        let output = output(SMALL);
        let mut reader = output.join(JoinFrom::Oldest).unwrap();
        output.append(&[b'x'; 39]);
        assert!(!waits(&output).await);
        output.append(b"x");
        assert!(waits(&output).await);
        reader.next(29).await;
        assert!(
            waits(&output).await,
            "a piece on its way is not delivered yet"
        );
        reader.next(1).await;
        assert!(waits(&output).await, "11 behind, over the 10 it goes on at");
        reader.next(1).await;
        assert!(!waits(&output).await);
    }

    #[tokio::test]
    async fn a_window_that_leaves_lets_the_source_go_on() {
        let output = output(SMALL);
        let reader = output.join(JoinFrom::Oldest).unwrap();
        output.append(&[b'x'; 60]);
        let waiting = tokio::spawn({
            let output = Arc::clone(&output);
            async move { output.room().await }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        drop(reader);
        waiting.await.unwrap();
        assert_eq!(output.windows(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_window_that_takes_nothing_is_let_go_after_the_stall() {
        let output = output(SMALL);
        let _stuck = output.join(JoinFrom::Oldest).unwrap();
        let mut reading = output.join(JoinFrom::Oldest).unwrap();
        output.append(&[b'x'; 60]);
        reading.next(60).await;
        reading.delivered();
        let started = Instant::now();
        output.room().await;
        assert_eq!(started.elapsed().as_secs(), SMALL.stall.as_secs());
    }

    /// The limits and the numbers of 0.74.0's own test, `backpressure-controller.test.ts`.
    const ORIGINAL: OutputLimits = OutputLimits {
        retain: 1024 * 1024,
        settled: 1024 * 1024,
        pause_at: 1000,
        resume_at: 200,
        stall: Duration::from_secs(10),
        pause_stalled_at: 8000,
    };

    #[tokio::test(start_paused = true)]
    async fn a_stalled_window_holds_the_source_up_again_only_at_the_raised_limit() {
        let output = output(ORIGINAL);
        let mut stuck = output.join(JoinFrom::Oldest).unwrap();
        output.append(&[b'x'; 1100]);
        assert!(waits(&output).await);
        tokio::time::advance(ORIGINAL.stall - Duration::from_millis(1)).await;
        assert!(waits(&output).await);
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!waits(&output).await);

        output.append(&[b'x'; 7999]);
        assert!(!waits(&output).await);
        output.append(b"x");
        assert!(waits(&output).await);
        // The clock starts again at this pause.
        tokio::time::advance(ORIGINAL.stall - Duration::from_millis(1)).await;
        assert!(waits(&output).await);
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!waits(&output).await);

        // Over the normal limit and under the raised one, until it takes something.
        output.append(&[b'x'; 5000]);
        assert!(!waits(&output).await);
        stuck.next(64).await;
        stuck.delivered();
        assert_eq!(output.lock().readers[&stuck.id].behind, 5000 - 64);
        output.append(b"x");
        assert!(waits(&output).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_window_that_keeps_reading_is_never_let_go() {
        let output = output(ORIGINAL);
        let mut slow = output.join(JoinFrom::Oldest).unwrap();
        output.append(&[b'x'; 5000]);
        assert!(waits(&output).await);
        for _ in 0..4 {
            tokio::time::advance(Duration::from_secs(5)).await;
            assert!(waits(&output).await);
            slow.next(100).await;
            slow.delivered();
        }
        assert!(waits(&output).await);
    }

    #[tokio::test]
    async fn refuses_an_offset_that_was_never_written() {
        let output = output(SMALL);
        output.append(b"four");
        assert!(output.join(JoinFrom::Offset(4)).is_ok());
        let refused = output.join(JoinFrom::Offset(5));
        assert_eq!(refused.err(), Some(4));
    }

    const SETTLES: OutputLimits = OutputLimits {
        retain: 1000,
        settled: 100,
        pause_at: 400,
        ..SMALL
    };

    #[tokio::test]
    async fn keeps_little_of_what_every_window_has_taken() {
        let output = output(SETTLES);
        output.append(&[b'x'; 5000]);
        assert_eq!(output.held().1.len(), 100, "nobody reads it");

        let mut slow = output.join(JoinFrom::Offset(5000)).unwrap();
        for _ in 0..30 {
            output.append(&[b'y'; 30]);
        }
        assert_eq!(
            output.held(),
            (5000, vec![b'y'; 900]),
            "a window waits for all of it"
        );
        output.append(&[b'z'; 300]);
        assert_eq!(
            output.held().1.len(),
            1000,
            "and not for more than there is room for"
        );
        assert_eq!(
            slow.next(2000).await,
            Chunk::Gap {
                from: 5000,
                to: 5200
            }
        );
        while slow.position() < 6200 {
            slow.next(400).await;
        }
        output.append(b"!");
        assert_eq!(output.held().1.len(), 201, "the last piece is on its way");
        assert_eq!(
            slow.next(400).await,
            Chunk::Bytes {
                at: 6200,
                bytes: b"!".to_vec()
            }
        );
        output.append(b"?");
        assert_eq!(output.held().1.len(), 100);
        assert!(output.lock().bytes.capacity() <= 200);
    }

    #[tokio::test(start_paused = true)]
    async fn what_follows_a_place_that_was_given_out_waits_for_its_window() {
        let output = output(SETTLES);
        output.append(&[b'x'; 500]);
        let place = output.offset();
        output.append(&[b'y'; 600]);
        assert_eq!(
            output.offset(),
            1100,
            "a second window asks, and the first one's place stays"
        );
        let mut reader = output.join(JoinFrom::Offset(place)).unwrap();
        let bytes = vec![b'y'; 600];
        assert_eq!(reader.next(2000).await, Chunk::Bytes { at: 500, bytes });
        drop(reader);
        output.append(&[b'z'; 300]);
        assert_eq!(
            output.held().1.len(),
            300,
            "the first came, and the second is waited for"
        );
        let mut second = output.join(JoinFrom::Offset(1100)).unwrap();
        let bytes = vec![b'z'; 300];
        assert_eq!(second.next(2000).await, Chunk::Bytes { at: 1100, bytes });
        drop(second);
        output.append(b"!");
        assert_eq!(output.held().1.len(), 100, "both came");

        // One that never comes is waited for as long as one that stalls.
        let _ = output.offset();
        output.append(&[b'z'; 600]);
        assert_eq!(output.held().1.len(), 600);
        tokio::time::advance(SETTLES.stall).await;
        output.append(b"?");
        assert_eq!(output.held().1.len(), 100);
    }

    #[tokio::test]
    async fn one_that_reads_from_the_start_is_told_what_is_gone() {
        let output = output(SETTLES);
        output.append(&[b'x'; 5000]);
        let mut reader = output.join(JoinFrom::Oldest).unwrap();
        assert_eq!(reader.next(2000).await, Chunk::Gap { from: 0, to: 4900 });
        assert_eq!(
            reader.next(2000).await,
            Chunk::Bytes {
                at: 4900,
                bytes: vec![b'x'; 100]
            }
        );
        assert!(!waits(&output).await, "what is gone holds nothing up");
    }

    #[tokio::test]
    async fn gives_the_memory_back_when_a_window_has_caught_up() {
        let output = output(SETTLES);
        let mut slow = output.join(JoinFrom::Oldest).unwrap();
        let mut moves = 0;
        let mut room = 0;
        for _ in 0..90 {
            output.append(&[b'x'; 10]);
            let now = output.lock().bytes.capacity();
            moves += u32::from(now != room);
            room = now;
        }
        assert!(moves < 20, "{moves} moves for 90 pieces");
        assert_eq!(
            slow.next(900).await,
            Chunk::Bytes {
                at: 0,
                bytes: vec![b'x'; 900]
            }
        );
        slow.delivered();
        assert_eq!(
            output.held().1.len(),
            100,
            "and the terminal wrote nothing since"
        );
        assert!(output.lock().bytes.capacity() <= 200);
    }

    #[test]
    fn takes_no_more_memory_than_it_keeps() {
        let limits = OutputLimits {
            retain: 10_000,
            settled: 10_000,
            ..SMALL
        };
        let output = output(limits);
        let mut written = Vec::new();
        for piece in 0..2000_u32 {
            // The last one alone is longer than what is kept.
            let length = if piece == 1999 { 25_000 } else { piece % 97 };
            let bytes: Vec<u8> = (0..length).map(|byte| (byte + piece) as u8).collect();
            written.extend_from_slice(&bytes);
            output.append(&bytes);
            assert!(output.lock().bytes.capacity() <= limits.retain);
            let start = written.len().saturating_sub(limits.retain);
            assert_eq!(output.held(), (start as u64, written[start..].to_vec()));
        }
    }
}
