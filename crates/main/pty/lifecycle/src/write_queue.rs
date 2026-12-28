//! `write-queue.ts`: what waits to be written to a terminal, in pieces a ConPTY takes whole.
//!
//! A program that is told a paste begins and does not get its end in the same read can take the text for
//! keys. So a paste that fits is written in one piece, and a longer one starts a piece of its own.
//!
//! The queue has no timer. The first piece goes out with [`WriteQueue::enqueue`], and while
//! [`WriteQueue::is_drained`] says no, its owner calls [`WriteQueue::write_next`] once on each turn of its
//! loop, where the original used `setImmediate`.

use std::io;

use kangentic_shared_domain::js;

/// `DEFAULT_CHUNK_SIZE`, in UTF-16 units.
pub const DEFAULT_CHUNK_SIZE: usize = 4096;

const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";
/// The longest paste written in one piece, in UTF-16 units.
const MAX_ATOMIC_PASTE_SIZE: usize = 16_384;

/// `PtyWriteTarget`
pub trait PtyWriteTarget {
    /// # Errors
    /// When the terminal is gone.
    fn write(&mut self, data: &str) -> io::Result<()>;
}

/// `createWriteQueue(getPty, chunkSize)`
///
/// `target` is the terminal as it is now, or `None` when it has gone. What waits is dropped then, and the
/// queue can be used again. An error means the write failed: the queue is closed for good, which the original
/// told with `onAutoDispose`.
#[derive(Debug)]
pub struct WriteQueue {
    chunk_size: usize,
    waiting: String,
    /// How much of `waiting` is written.
    written: usize,
    closed: bool,
}

impl Default for WriteQueue {
    fn default() -> Self {
        Self::with_chunk_size(DEFAULT_CHUNK_SIZE)
    }
}

impl WriteQueue {
    #[must_use]
    pub const fn with_chunk_size(chunk_size: usize) -> Self {
        Self {
            chunk_size,
            waiting: String::new(),
            written: 0,
            closed: false,
        }
    }

    /// `enqueue(data)`. With nothing waiting, the first piece is written at once.
    ///
    /// # Errors
    /// When that write failed, which closes the queue.
    pub fn enqueue(
        &mut self,
        data: &str,
        target: Option<&mut dyn PtyWriteTarget>,
    ) -> io::Result<()> {
        if self.closed || data.is_empty() {
            return Ok(());
        }
        let was_waiting = !self.is_drained();
        self.waiting.push_str(data);
        if was_waiting {
            return Ok(());
        }
        self.write_next(target)
    }

    /// Writes the next piece, if there is one.
    ///
    /// # Errors
    /// When the write failed, which closes the queue.
    pub fn write_next(&mut self, target: Option<&mut dyn PtyWriteTarget>) -> io::Result<()> {
        if self.is_drained() {
            return Ok(());
        }
        let Some(target) = target else {
            self.clear();
            return Ok(());
        };
        let rest = &self.waiting[self.written..];
        let end = chunk_end(rest, self.chunk_size);
        if let Err(error) = target.write(&rest[..end]) {
            tracing::error!("[write-queue] pty.write threw, dropping pending bytes: {error}");
            self.dispose();
            return Err(error);
        }
        self.written += end;
        if self.written == self.waiting.len() {
            self.clear();
        } else if self.written > self.waiting.len() / 2 {
            self.waiting.drain(..self.written);
            self.written = 0;
        }
        Ok(())
    }

    /// Whether nothing waits: what the original's `drained()` waits for.
    #[must_use]
    pub const fn is_drained(&self) -> bool {
        self.waiting.is_empty()
    }

    /// `dispose()`: drops what waits, and takes nothing more.
    pub fn dispose(&mut self) {
        self.closed = true;
        self.clear();
    }

    fn clear(&mut self) {
        self.waiting.clear();
        self.written = 0;
    }
}

/// `safeChunkEnd(buffer, chunkSize)`, in bytes. A piece holds at least one character and never half of one.
fn chunk_end(text: &str, chunk_size: usize) -> usize {
    let whole_characters = js::first_units(text, chunk_size).len();
    if whole_characters == text.len() {
        return whole_characters;
    }
    let first_character = text.chars().next().map_or(0, char::len_utf8);
    let chunk = whole_characters.max(first_character);
    if chunk_size <= 1 {
        return chunk;
    }
    let Some(start) = text.find(PASTE_START).filter(|start| *start < chunk) else {
        return chunk;
    };
    let after_start = start + PASTE_START.len();
    let Some(end) = text[after_start..].find(PASTE_END) else {
        return if start > 0 { start } else { chunk };
    };
    let whole_paste = after_start + end + PASTE_END.len();
    if whole_paste <= chunk {
        return chunk;
    }
    if start > 0 {
        return start;
    }
    let fits = js::first_units(text, MAX_ATOMIC_PASTE_SIZE).len() >= whole_paste;
    if fits { whole_paste } else { chunk }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::text::{expand, fold_all};

    #[derive(Default)]
    struct Terminal {
        writes: Vec<String>,
        broken: bool,
    }

    impl PtyWriteTarget for Terminal {
        fn write(&mut self, data: &str) -> io::Result<()> {
            if self.broken {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.writes.push(data.to_owned());
            Ok(())
        }
    }

    #[test]
    fn writes_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "write-queue") {
            let chunk_size: Option<usize> = case.argument(0);
            let mut queue = WriteQueue::with_chunk_size(chunk_size.unwrap_or(DEFAULT_CHUNK_SIZE));
            let (mut terminal, mut there) = (Terminal::default(), true);
            let (mut waiting, mut drained, mut ended) = (0, 0, 0);
            // A `setImmediate` of the original still comes after the queue was closed, and does nothing.
            let mut turn_is_due = false;
            let mut log = Vec::new();
            for step in case.argument::<Vec<Vec<String>>>(1) {
                let target = there.then_some(&mut terminal as &mut dyn PtyWriteTarget);
                let mut result = Ok(());
                match step[0].as_str() {
                    "enqueue" => {
                        result = queue.enqueue(&expand(&step[1]), target);
                        turn_is_due |= !queue.is_drained();
                    }
                    "turn" => {
                        result = queue.write_next(target);
                        turn_is_due = !queue.is_drained();
                    }
                    "gone" => there = false,
                    "back" => there = true,
                    "break" => terminal.broken = true,
                    "dispose" => queue.dispose(),
                    _ => waiting += 1,
                }
                ended += usize::from(result.is_err());
                if queue.is_drained() {
                    drained += std::mem::take(&mut waiting);
                }
                let writes = fold_all(json!(std::mem::take(&mut terminal.writes)));
                log.push(
                    json!({ "writes": writes, "drained": drained, "ended": ended, "more": turn_is_due }),
                );
            }
            case.assert_returns(&Value::Array(log));
        }
    }

    proptest! {
        #[test]
        fn loses_nothing_and_ends(
            parts in proptest::collection::vec(
                prop_oneof!["[ab\u{1F600}é]{0,30}", Just(PASTE_START.to_owned()), Just(PASTE_END.to_owned())],
                0..12,
            ),
            chunk_size in 1_usize..40,
        ) {
            let mut queue = WriteQueue::with_chunk_size(chunk_size);
            let mut terminal = Terminal::default();
            for part in &parts {
                queue.enqueue(part, Some(&mut terminal)).unwrap();
            }
            while !queue.is_drained() {
                let before = terminal.writes.len();
                queue.write_next(Some(&mut terminal)).unwrap();
                prop_assert_eq!(terminal.writes.len(), before + 1);
            }
            prop_assert_eq!(terminal.writes.concat(), parts.concat());
        }
    }
}
