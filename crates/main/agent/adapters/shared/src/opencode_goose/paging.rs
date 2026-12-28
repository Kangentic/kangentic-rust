//! Reading a conversation in pages: what `transcript-parser.ts` of both agents does alike.
//!
//! A position is the size of all messages before one, in the agent's own unit.

use std::ops::Range;

use kangentic_agent_launch::conversation::{
    TranscriptPage, TranscriptPageRead, TranscriptPageReadRequest, TruncatedHistory,
    prepend_truncation_marker,
};
use kangentic_shared_types::{
    TranscriptEntry, TranscriptPageDirection, TranscriptPageUnavailableReason,
};

/// The end of a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranscriptTail {
    pub entries: Vec<TranscriptEntry>,
    /// Where the conversation ends.
    pub total_position: u64,
}

/// What a message is found by again.
pub trait MessageKey: PartialEq + Sized {
    /// The cursor behind the last message.
    const END_CURSOR: &'static str;

    fn cursor(&self) -> String;

    fn from_cursor(cursor: &str) -> Option<Self>;
}

/// One message's place in the conversation.
#[derive(Debug, Clone)]
pub struct MessageExtent<Key> {
    pub key: Key,
    pub size: u64,
    pub position: u64,
}

/// Every message's place, without reading a message.
pub struct Extents<Key>(Vec<MessageExtent<Key>>);

impl<Key: MessageKey> Extents<Key> {
    pub fn new(sizes: impl IntoIterator<Item = (Key, u64)>) -> Self {
        let mut position = 0;
        let extents = sizes.into_iter().map(|(key, size)| {
            let extent = MessageExtent {
                key,
                size,
                position,
            };
            position += size;
            extent
        });
        Self(extents.collect())
    }

    pub fn first(&self) -> Option<&Key> {
        self.0.first().map(|extent| &extent.key)
    }

    pub fn in_range(&self, range: Range<usize>) -> &[MessageExtent<Key>] {
        self.0.get(range).unwrap_or_default()
    }

    /// The first message that starts at `position` or behind it, or the number of messages.
    pub fn index_from(&self, position: u64) -> usize {
        let index = self.0.iter().position(|extent| extent.position >= position);
        index.unwrap_or(self.0.len())
    }

    #[expect(
        clippy::len_without_is_empty,
        reason = "who asks for none compares with 0"
    )]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Where the message at `index` starts, or where the conversation ends.
    pub fn start_of(&self, index: usize) -> u64 {
        self.0
            .get(index)
            .map_or_else(|| self.total(), |extent| extent.position)
    }

    pub fn total(&self) -> u64 {
        self.0.last().map_or(0, |last| last.position + last.size)
    }

    /// The size of the messages from `start` up to `end`.
    pub fn span(&self, start: usize, end: usize) -> u64 {
        if end > start {
            self.start_of(end) - self.start_of(start)
        } else {
            0
        }
    }

    fn cursor(&self, index: usize) -> String {
        let extent = self.0.get(index);
        extent.map_or_else(|| Key::END_CURSOR.to_owned(), |extent| extent.key.cursor())
    }

    fn index_of_cursor(&self, cursor: Option<&str>) -> Option<usize> {
        let cursor = cursor?;
        if cursor == Key::END_CURSOR {
            return Some(self.len());
        }
        let key = Key::from_cursor(cursor)?;
        self.0.iter().position(|extent| extent.key == key)
    }

    /// The newest messages that fit in `window`, one at least, behind a notice when something is left out.
    pub fn tail<E>(
        &self,
        conversation_id: &str,
        window: u64,
        read: impl FnOnce(Range<usize>) -> Result<Vec<TranscriptEntry>, E>,
    ) -> Result<TranscriptTail, E> {
        let end = self.len();
        if end == 0 {
            return Ok(TranscriptTail::default());
        }
        let mut start = end - 1;
        while start > 0 && self.span(start - 1, end) <= window {
            start -= 1;
        }
        let history = TruncatedHistory {
            conversation_id: conversation_id.to_owned(),
            cursor: self.cursor(start),
        };
        let total_position = self.total();
        let entries = read(start..end)?;
        Ok(TranscriptTail {
            entries: prepend_truncation_marker(
                entries,
                self.start_of(start),
                total_position,
                Some(&history),
            ),
            total_position,
        })
    }

    /// One page. `source_token` names the source by its first message. A message larger than the page is a page of
    /// its own.
    pub fn page<E>(
        &self,
        request: &TranscriptPageReadRequest,
        source_token: impl FnOnce(&Key) -> String,
        read: impl FnOnce(Range<usize>) -> Result<Vec<TranscriptEntry>, E>,
    ) -> Result<TranscriptPageRead, E> {
        let Some(first) = self.first() else {
            let reason = TranscriptPageUnavailableReason::NotFound;
            return Ok(TranscriptPageRead::Unavailable(reason));
        };
        let source_token = source_token(first);
        let asked_token = request
            .source_token
            .as_deref()
            .filter(|token| !token.is_empty());
        if asked_token.is_some_and(|asked| asked != source_token) {
            return Ok(TranscriptPageRead::Reset);
        }
        let until_index = self.index_from(request.until_position.unwrap_or_else(|| self.total()));
        let Some(range) = self.page_range(request, until_index) else {
            return Ok(TranscriptPageRead::Reset);
        };
        Ok(TranscriptPageRead::Page(TranscriptPage {
            source_token,
            start_cursor: self.cursor(range.start),
            end_cursor: self.cursor(range.end),
            start_position: self.start_of(range.start),
            end_position: self.start_of(range.end),
            total_position: self.total(),
            reached_start: range.start == 0,
            reached_end: range.end >= until_index,
            entries: read(range)?,
        }))
    }

    /// The messages of the page. `None` for a cursor the conversation does not have.
    fn page_range(
        &self,
        request: &TranscriptPageReadRequest,
        until_index: usize,
    ) -> Option<Range<usize>> {
        let max_bytes = request.max_bytes.max(1);
        let fits = |from, to| self.span(from, to) <= max_bytes;
        let cursor = || self.index_of_cursor(request.cursor.as_deref());
        match request.direction {
            TranscriptPageDirection::Before => {
                let to = cursor()?;
                let mut from = to;
                while from > 0 && (from == to || fits(from - 1, to)) {
                    from -= 1;
                }
                Some(from..to)
            }
            TranscriptPageDirection::After => {
                let from = cursor()?;
                let mut to = from;
                while to < until_index && (to == from || fits(from, to + 1)) {
                    to += 1;
                }
                Some(from..to)
            }
            TranscriptPageDirection::Around => {
                let target = request.position.unwrap_or_default();
                let mut from = self
                    .0
                    .iter()
                    .position(|extent| extent.position + extent.size > target)
                    .filter(|center| *center < until_index)
                    .unwrap_or_else(|| until_index.saturating_sub(1));
                let mut to = (from + 1).min(until_index);
                loop {
                    let before = (from, to);
                    if from > 0 && fits(from - 1, to) {
                        from -= 1;
                    }
                    if to < until_index && fits(from, to + 1) {
                        to += 1;
                    }
                    if before == (from, to) {
                        return Some(from..to);
                    }
                }
            }
        }
    }
}
