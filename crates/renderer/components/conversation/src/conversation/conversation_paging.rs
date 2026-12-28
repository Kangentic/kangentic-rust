//! What shows of a long transcript that is only partly loaded: `conversation-paging.ts`.
//!
//! The core sends the end of each conversation, the tail. Older history comes in pages, the [`HeldBlock`]s. What is
//! not loaded between them is a [`ConversationHole`]. The window is what lies between two holes around the moment
//! the reader is at, and a position in the whole transcript is the bytes before it in every conversation.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_shared_domain::conversation::HISTORY_WINDOW_MAX_BYTES;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ConversationExtent, TranscriptEntry, TranscriptHistoryPage, TranscriptPageDirection,
};
use kangentic_ui_stores_board::Shared;
use serde::Serialize;

use super::entry::{Entry, EntryParts};

/// A page of older history.
#[derive(Debug, Clone)]
pub struct HeldBlock {
    pub conversation_id: String,
    pub source_token: String,
    pub start_cursor: String,
    pub end_cursor: String,
    pub start_position: f64,
    pub end_position: f64,
    pub reached_start: bool,
    pub entries: Vec<Entry>,
}

impl From<TranscriptHistoryPage> for HeldBlock {
    fn from(page: TranscriptHistoryPage) -> Self {
        Self {
            conversation_id: page.conversation_id,
            source_token: page.source_token,
            start_cursor: page.start_cursor,
            end_cursor: page.end_cursor,
            start_position: page.start_position.get(),
            end_position: page.end_position.get(),
            reached_start: page.reached_start,
            entries: page.entries.into_iter().map(Shared::new).collect(),
        }
    }
}

/// The end of the transcript, as the core sent it last.
pub type Tail = Shared<Vec<Entry>>;
/// The pages that are held. It stays the same list when none came or went.
pub type HeldBlocks = Shared<Vec<Shared<HeldBlock>>>;

/// The time at one position of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TimelineSample {
    pub position: f64,
    pub ts: f64,
}

/// The samples of each conversation, by its id.
pub type Timelines = IndexMap<String, Vec<TimelineSample>>;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TimeRange {
    pub start: f64,
    pub end: f64,
}

pub const MAX_HELD_PAGE_ENTRIES: usize = 12_000;

/// A part of a conversation that is not loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationHole {
    pub conversation_id: String,
    pub start_position: f64,
    pub end_position: f64,
    /// Reads on from what is before it. `None` at the start of the conversation.
    pub start_cursor: Option<String>,
    pub end_cursor: String,
    /// The time of the last turn before it, or minus infinity.
    pub ts_before: f64,
    /// The time of the first turn after it, or infinity.
    pub ts_after: f64,
    pub tail_start_position: f64,
    pub source_token: Option<String>,
}

/// The page to ask for.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    pub conversation_id: String,
    pub direction: TranscriptPageDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
    pub until_position: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_token: Option<String>,
}

/// A position in the whole transcript, as a place in one conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogicalTarget {
    pub conversation_id: String,
    pub position: f64,
    pub ts: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PagingInput<'a> {
    pub tail: &'a [Entry],
    pub conversations: &'a [ConversationExtent],
    pub blocks: &'a [Shared<HeldBlock>],
    pub timelines: &'a Timelines,
    /// The moment the reader is at.
    pub anchor_ts: f64,
    /// The times the open tab shows. `None` for all.
    pub time_ranges: Option<&'a [TimeRange]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowEdge {
    Top,
    Bottom,
}

/// Whether some of the history is not in the tail.
#[must_use]
pub fn is_paging_mode(conversations: Option<&[ConversationExtent]>) -> bool {
    conversations.is_some_and(|conversations| {
        conversations
            .iter()
            .any(|extent| extent.pageable && extent.tail_start_position > 0.0)
    })
}

/// `first - second` as JavaScript's sort takes it.
fn in_order(first: f64, second: f64) -> Ordering {
    first.partial_cmp(&second).unwrap_or(Ordering::Equal)
}

struct TailNotice {
    cursor: String,
    position: f64,
}

/// The notices of a cut history in the tail, by conversation.
fn notices_of(tail: &[Entry]) -> IndexMap<&str, TailNotice> {
    let notices = tail.iter().filter_map(|entry| entry.notice());
    notices
        .map(|notice| {
            let place = TailNotice {
                cursor: notice.cursor.clone(),
                position: notice.position.get(),
            };
            (notice.conversation_id.as_str(), place)
        })
        .collect()
}

struct Item<'a> {
    entry: &'a Entry,
    /// Its time, or that of the turn before it where it has none or an earlier one.
    effective_ts: f64,
    conversation_key: Cow<'a, str>,
    order: f64,
    conversation_rank: usize,
    has_origin: bool,
    from_tail: bool,
    sequence: usize,
}

struct TailDivider<'a> {
    divider: &'a Entry,
    previous_key: Option<Cow<'a, str>>,
}

struct Collected<'a> {
    items: Vec<Item<'a>>,
    items_by_conversation: HashMap<String, Vec<usize>>,
    extent_by_id: HashMap<&'a str, &'a ConversationExtent>,
    notice_by_id: HashMap<&'a str, TailNotice>,
    divider_before: HashMap<Cow<'a, str>, TailDivider<'a>>,
}

impl Collected<'_> {
    fn items_of(&self, conversation_id: &str) -> impl DoubleEndedIterator<Item = &Item<'_>> {
        let places = self.items_by_conversation.get(conversation_id);
        places
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|place| &self.items[*place])
    }
}

const NO_TIMESTAMP_MS_PER_POSITION: f64 = 1e-6;

fn assign_effective_times(items: &mut [Item<'_>], has_timestamps: impl Fn(&str) -> bool) {
    let mut by_conversation: IndexMap<String, Vec<usize>> = IndexMap::new();
    for (place, item) in items.iter().enumerate() {
        by_conversation
            .entry(item.conversation_key.to_string())
            .or_default()
            .push(place);
    }
    for (conversation_key, mut places) in by_conversation {
        places.sort_by(|first, second| {
            let (first, second) = (&items[*first], &items[*second]);
            in_order(first.order, second.order).then(first.sequence.cmp(&second.sequence))
        });
        let mut times = places
            .iter()
            .map(|place| items[*place].entry.ts())
            .filter(|ts| *ts > 0.0);
        if has_timestamps(&conversation_key) {
            let mut previous = times.next().unwrap_or(0.0);
            for place in places {
                let ts = items[place].entry.ts();
                previous = if ts > 0.0 { ts.max(previous) } else { previous };
                items[place].effective_ts = previous;
            }
        } else {
            let earliest = times.fold(f64::INFINITY, f64::min);
            let base = if earliest.is_finite() { earliest } else { 0.0 };
            for place in places {
                items[place].effective_ts =
                    base + items[place].order * NO_TIMESTAMP_MS_PER_POSITION;
            }
        }
    }
}

fn collect_items<'a>(input: &PagingInput<'a>) -> Collected<'a> {
    let conversations = input.conversations;
    let extent_by_id: HashMap<&str, &ConversationExtent> = conversations
        .iter()
        .map(|extent| (extent.conversation_id.as_str(), extent))
        .collect();
    let rank_by_id: HashMap<&str, usize> = conversations
        .iter()
        .enumerate()
        .map(|(rank, extent)| (extent.conversation_id.as_str(), rank))
        .collect();
    let pageable: HashSet<&str> = conversations
        .iter()
        .filter(|extent| extent.pageable)
        .map(|extent| extent.conversation_id.as_str())
        .collect();
    let mut notice_by_id = HashMap::new();
    let mut divider_before = HashMap::new();
    let mut chosen: IndexMap<Cow<'_, str>, Item<'_>> = IndexMap::new();
    let mut sequence = 0;
    let mut segment = 0;
    let mut pending_divider = None;
    let mut previous_key = None;
    for (tail_index, entry) in input.tail.iter().enumerate() {
        if entry.is_session_boundary() {
            segment += 1;
            pending_divider = Some(entry);
            continue;
        }
        let notice = entry.notice();
        if let Some(notice) =
            notice.filter(|notice| pageable.contains(notice.conversation_id.as_str()))
        {
            let place = TailNotice {
                cursor: notice.cursor.clone(),
                position: notice.position.get(),
            };
            notice_by_id.insert(notice.conversation_id.as_str(), place);
            continue;
        }
        let key = entry.key();
        if let Some(divider) = pending_divider.take() {
            let divider = TailDivider {
                divider,
                previous_key,
            };
            divider_before.insert(key.clone(), divider);
        }
        previous_key = Some(key.clone());
        if chosen.contains_key(&key) {
            continue;
        }
        let origin = entry.origin();
        let item = Item {
            entry,
            effective_ts: entry.ts(),
            conversation_key: origin.map_or_else(
                || Cow::Owned(format!("segment:{segment}")),
                |origin| Cow::Borrowed(origin.conversation_id.as_str()),
            ),
            order: origin.map_or(tail_index as f64, |origin| origin.position.get()),
            conversation_rank: origin.map_or(conversations.len() + segment, |origin| {
                let rank = rank_by_id.get(origin.conversation_id.as_str());
                rank.copied().unwrap_or(conversations.len())
            }),
            has_origin: origin.is_some(),
            from_tail: true,
            sequence,
        };
        sequence += 1;
        chosen.insert(key, item);
    }
    for block in input.blocks {
        for entry in &block.entries {
            let origin = entry.origin();
            let position = origin.map_or(block.start_position, |origin| origin.position.get());
            let key = entry.key();
            if chosen.get(&key).is_some_and(|existing| {
                existing.from_tail
                    || existing.conversation_key != block.conversation_id
                    || position <= existing.order
            }) {
                continue;
            }
            let rank = rank_by_id.get(block.conversation_id.as_str());
            let item = Item {
                entry,
                effective_ts: entry.ts(),
                conversation_key: Cow::Borrowed(&block.conversation_id),
                order: position,
                conversation_rank: rank.copied().unwrap_or(conversations.len()),
                has_origin: origin.is_some(),
                from_tail: false,
                sequence,
            };
            sequence += 1;
            chosen.insert(key, item);
        }
    }
    let mut items: Vec<Item<'_>> = chosen.into_values().collect();
    assign_effective_times(&mut items, |key| {
        extent_by_id
            .get(key)
            .is_none_or(|extent| extent.has_timestamps)
    });
    items.sort_by(|first, second| {
        in_order(first.effective_ts, second.effective_ts)
            .then(first.conversation_rank.cmp(&second.conversation_rank))
            .then(in_order(first.order, second.order))
            .then(first.sequence.cmp(&second.sequence))
    });
    let mut items_by_conversation: HashMap<String, Vec<usize>> = HashMap::new();
    for (place, item) in items.iter().enumerate() {
        items_by_conversation
            .entry(item.conversation_key.to_string())
            .or_default()
            .push(place);
    }
    Collected {
        items,
        items_by_conversation,
        extent_by_id,
        notice_by_id,
        divider_before,
    }
}

/// The known times of a conversation by position, both only going up. There is always one.
fn conversation_anchors<'a>(
    extent: &ConversationExtent,
    held: impl Iterator<Item = &'a Item<'a>>,
    timeline: Option<&Vec<TimelineSample>>,
) -> Vec<TimelineSample> {
    let mut points: Vec<TimelineSample> = Vec::new();
    if extent.has_timestamps {
        points.extend(timeline.into_iter().flatten());
    }
    points.extend(
        held.filter(|item| item.has_origin)
            .map(|item| TimelineSample {
                position: item.order,
                ts: item.effective_ts,
            }),
    );
    points.sort_by(|first, second| {
        in_order(first.position, second.position).then(in_order(first.ts, second.ts))
    });
    let mut anchors: Vec<TimelineSample> = Vec::new();
    let mut latest_ts = f64::NEG_INFINITY;
    for point in points {
        if !point.ts.is_finite() || point.ts <= 0.0 {
            continue;
        }
        latest_ts = latest_ts.max(point.ts);
        match anchors.last_mut() {
            Some(last) if last.position == point.position => last.ts = latest_ts,
            _ => anchors.push(TimelineSample {
                position: point.position,
                ts: latest_ts,
            }),
        }
    }
    let total = extent.total_position.get();
    let last = anchors.last().copied();
    if last.is_none_or(|last| last.position < total) {
        anchors.push(TimelineSample {
            position: total,
            ts: last.map_or(0.0, |last| last.ts),
        });
    }
    anchors
}

fn position_at_time(anchors: &[TimelineSample], ts: f64) -> f64 {
    let later = anchors.partition_point(|anchor| anchor.ts <= ts);
    let Some(at) = later.checked_sub(1).map(|index| anchors[index]) else {
        return 0.0;
    };
    let Some(next) = anchors.get(later) else {
        return at.position;
    };
    let fraction = (ts - at.ts) / (next.ts - at.ts);
    at.position + fraction.clamp(0.0, 1.0) * (next.position - at.position)
}

/// All conversations as one line of positions.
struct TranscriptModel {
    total: f64,
    anchors_by_conversation: IndexMap<String, Vec<TimelineSample>>,
    sorted_times: OnceCell<Vec<f64>>,
}

impl TranscriptModel {
    fn new(input: &PagingInput<'_>, collected: &Collected<'_>) -> Self {
        let mut anchors_by_conversation = IndexMap::new();
        let mut total = 0.0;
        for extent in input.conversations {
            let id = &extent.conversation_id;
            total += extent.total_position.get();
            let anchors =
                conversation_anchors(extent, collected.items_of(id), input.timelines.get(id));
            anchors_by_conversation.insert(id.clone(), anchors);
        }
        Self {
            total,
            anchors_by_conversation,
            sorted_times: OnceCell::new(),
        }
    }

    /// How much of the transcript is before a time. `known` is the exact position in one of the conversations.
    fn at(&self, ts: f64, known: Option<(&str, f64)>) -> f64 {
        let sum: f64 = self
            .anchors_by_conversation
            .iter()
            .map(|(id, anchors)| match known {
                Some((known, position)) if known == id => position,
                _ => position_at_time(anchors, ts),
            })
            .sum();
        sum.min(self.total)
    }

    fn times(&self) -> &[f64] {
        self.sorted_times.get_or_init(|| {
            let anchors = self.anchors_by_conversation.values().flatten();
            let mut times: Vec<f64> = anchors.map(|anchor| anchor.ts).collect();
            times.sort_by(f64::total_cmp);
            times.dedup();
            times
        })
    }

    /// The place whose position is `target`.
    fn inverse(&self, target: f64) -> Option<LogicalTarget> {
        let times = self.times();
        if self.total <= 0.0 || times.is_empty() {
            return None;
        }
        let clamped = target.max(0.0).min(self.total);
        if clamped <= 0.0 {
            let mut first: Option<LogicalTarget> = None;
            for (conversation_id, anchors) in &self.anchors_by_conversation {
                let start_ts = anchors.first().map_or(f64::INFINITY, |anchor| anchor.ts);
                if first.as_ref().is_none_or(|first| start_ts < first.ts) {
                    first = Some(LogicalTarget {
                        conversation_id: conversation_id.clone(),
                        position: 0.0,
                        ts: start_ts,
                    });
                }
            }
            return first;
        }
        let reached = times.partition_point(|ts| self.at(*ts, None) < clamped);
        let index = reached.min(times.len() - 1);
        let ts = times[index];
        let previous_ts = index.checked_sub(1).map(|previous| times[previous]);
        let mut remaining = clamped - previous_ts.map_or(0.0, |previous| self.at(previous, None));
        let mut last_growing = None;
        for (conversation_id, anchors) in &self.anchors_by_conversation {
            let from = previous_ts.map_or(0.0, |previous| position_at_time(anchors, previous));
            let to = position_at_time(anchors, ts);
            let growth = to - from;
            if growth <= 0.0 {
                continue;
            }
            if remaining <= growth {
                let fraction = remaining / growth;
                return Some(LogicalTarget {
                    conversation_id: conversation_id.clone(),
                    position: js::round(from + remaining),
                    ts: previous_ts.map_or(ts, |previous| previous + fraction * (ts - previous)),
                });
            }
            last_growing = Some(LogicalTarget {
                conversation_id: conversation_id.clone(),
                position: js::round(to),
                ts,
            });
            remaining -= growth;
        }
        last_growing
    }
}

/// The part of the transcript that falls into one of the tab's times.
struct RangeStretch {
    range: TimeRange,
    from: f64,
    span: f64,
    /// How much of the tab is before it.
    before: f64,
}

/// The transcript as the open tab shows it: the parts in its times, one after another.
struct ViewModel {
    transcript: TranscriptModel,
    /// `None` when the tab shows everything.
    stretches: Option<Vec<RangeStretch>>,
    total: f64,
}

impl ViewModel {
    fn new(transcript: TranscriptModel, ranges: Option<&[TimeRange]>) -> Self {
        let Some(ranges) = ranges else {
            return Self {
                total: transcript.total,
                transcript,
                stretches: None,
            };
        };
        let mut ranges = ranges.to_vec();
        ranges.sort_by(|first, second| in_order(first.start, second.start));
        let mut total = 0.0;
        let stretches = ranges
            .into_iter()
            .map(|range| {
                let from = transcript.at(range.start, None);
                let to = if range.end.is_finite() {
                    transcript.at(range.end, None)
                } else {
                    transcript.total
                };
                let stretch = RangeStretch {
                    range,
                    from,
                    span: (to - from).max(0.0),
                    before: total,
                };
                total += stretch.span;
                stretch
            })
            .collect();
        Self {
            transcript,
            stretches: Some(stretches),
            total,
        }
    }

    fn at(&self, ts: f64, known: Option<(&str, f64)>) -> f64 {
        let Some(stretches) = &self.stretches else {
            return self.transcript.at(ts, known);
        };
        let mut sum = 0.0;
        for stretch in stretches {
            if ts < stretch.range.start {
                break;
            }
            if ts < stretch.range.end {
                let inside = self.transcript.at(ts, known) - stretch.from;
                return stretch.before + inside.min(stretch.span).max(0.0);
            }
            sum = stretch.before + stretch.span;
        }
        sum
    }

    fn target_at(&self, logical: f64) -> Option<LogicalTarget> {
        let Some(stretches) = &self.stretches else {
            return self.transcript.inverse(logical);
        };
        let clamped = logical.max(0.0).min(self.total);
        let reaches = |stretch: &&RangeStretch| {
            stretch.span > 0.0 && stretch.before + stretch.span >= clamped
        };
        let stretch = stretches.iter().find(reaches).or(stretches.last())?;
        let found = self
            .transcript
            .inverse(stretch.from + (clamped - stretch.before))?;
        let ts = found.ts.max(stretch.range.start).min(stretch.range.end);
        Some(LogicalTarget { ts, ..found })
    }
}

/// A part of a conversation that is loaded without a hole.
struct HeldStretch<'a> {
    start_position: f64,
    end_position: f64,
    start_cursor: &'a str,
    end_cursor: &'a str,
    source_token: Option<&'a str>,
}

fn stretches_of<'a>(
    input: &PagingInput<'a>,
    collected: &'a Collected<'a>,
    extent: &ConversationExtent,
) -> Option<Vec<HeldStretch<'a>>> {
    let notice = collected
        .notice_by_id
        .get(extent.conversation_id.as_str())?;
    let tail_cursor = Some(notice.cursor.as_str()).filter(|cursor| !cursor.is_empty())?;
    let mut blocks: Vec<&HeldBlock> = input
        .blocks
        .iter()
        .map(|block| &**block)
        .filter(|block| block.conversation_id == extent.conversation_id)
        .collect();
    blocks.sort_by(|first, second| in_order(first.start_position, second.start_position));
    let mut stretches: Vec<HeldStretch<'_>> = Vec::new();
    for block in blocks {
        let start_position = start_of(block);
        match stretches.last_mut() {
            Some(last) if start_position <= last.end_position => {
                if block.end_position > last.end_position {
                    last.end_position = block.end_position;
                    last.end_cursor = &block.end_cursor;
                }
            }
            _ => stretches.push(HeldStretch {
                start_position,
                end_position: block.end_position,
                start_cursor: &block.start_cursor,
                end_cursor: &block.end_cursor,
                source_token: Some(&block.source_token),
            }),
        }
    }
    let (tail_start, total) = (
        extent.tail_start_position.get(),
        extent.total_position.get(),
    );
    match stretches.last_mut() {
        Some(last) if last.end_position >= tail_start => last.end_position = total,
        _ => stretches.push(HeldStretch {
            start_position: tail_start,
            end_position: total,
            start_cursor: tail_cursor,
            end_cursor: tail_cursor,
            source_token: None,
        }),
    }
    Some(stretches)
}

/// Where a page starts. One that reached the start holds what is before its first turn too.
fn start_of(block: &HeldBlock) -> f64 {
    if block.reached_start {
        0.0
    } else {
        block.start_position
    }
}

fn holes_of(input: &PagingInput<'_>, collected: &Collected<'_>) -> Vec<ConversationHole> {
    let mut holes = Vec::new();
    for extent in input.conversations {
        if !extent.pageable || extent.tail_start_position <= 0.0 {
            continue;
        }
        let Some(stretches) = stretches_of(input, collected, extent) else {
            continue;
        };
        let id = extent.conversation_id.as_str();
        let is_in = |stretch: &HeldStretch<'_>, item: &Item<'_>| {
            item.order >= stretch.start_position && item.order < stretch.end_position
        };
        let first_time_in = |stretch: &HeldStretch<'_>| {
            let item = collected.items_of(id).find(|item| is_in(stretch, item));
            item.map_or(f64::INFINITY, |item| item.effective_ts)
        };
        let last_time_in = |stretch: &HeldStretch<'_>| {
            let item = collected.items_of(id).rfind(|item| is_in(stretch, item));
            item.map_or(f64::NEG_INFINITY, |item| item.effective_ts)
        };
        let timeline = input.timelines.get(id).filter(|_| extent.has_timestamps);
        let start_ts = timeline.and_then(|samples| samples.iter().find(|sample| sample.ts > 0.0));
        let before_start = start_ts.map_or(f64::NEG_INFINITY, |sample| sample.ts - 1.0);
        let mut previous: Option<&HeldStretch<'_>> = None;
        for stretch in &stretches {
            let hole_start = previous.map_or(0.0, |previous| previous.end_position);
            if stretch.start_position > hole_start {
                let token = stretch
                    .source_token
                    .or_else(|| previous.and_then(|previous| previous.source_token));
                holes.push(ConversationHole {
                    conversation_id: id.to_owned(),
                    start_position: hole_start,
                    end_position: stretch.start_position,
                    start_cursor: previous.map(|previous| previous.end_cursor.to_owned()),
                    end_cursor: stretch.start_cursor.to_owned(),
                    ts_before: previous.map_or(before_start, last_time_in),
                    ts_after: first_time_in(stretch),
                    tail_start_position: extent.tail_start_position.get(),
                    source_token: token.map(str::to_owned),
                });
            }
            previous = Some(stretch);
        }
    }
    holes
}

fn range_touches_hole(range: &TimeRange, hole: &ConversationHole) -> bool {
    range.start < hole.ts_after && range.end > hole.ts_before
}

/// What shows now, and what to ask for next.
pub struct PagingWindow {
    pub entries: Tail,
    /// What is missing above the first turn.
    pub top_hole: Option<ConversationHole>,
    pub bottom_hole: Option<ConversationHole>,
    /// The anchor of the input, or the end of the hole it was in.
    pub anchor_ts: f64,
    /// Where each turn is in the whole transcript, by its uuid.
    pub logical_by_uuid: HashMap<String, f64>,
    pub time_by_uuid: HashMap<String, f64>,
    pub logical_start: f64,
    pub logical_end: f64,
    view: ViewModel,
    holes: Vec<ConversationHole>,
    extents: HashMap<String, ConversationExtent>,
    blocks: Vec<Shared<HeldBlock>>,
    time_ranges: Option<Vec<TimeRange>>,
}

#[must_use]
pub fn build_paging_window(input: &PagingInput<'_>) -> PagingWindow {
    let collected = collect_items(input);
    let holes = holes_of(input, &collected);
    let mut anchor_ts = input.anchor_ts;
    for hole in &holes {
        if anchor_ts > hole.ts_before && anchor_ts < hole.ts_after {
            anchor_ts = hole.ts_after;
        }
    }
    let (mut window_start, mut window_end) = (f64::NEG_INFINITY, f64::INFINITY);
    let (mut top_hole, mut bottom_hole) = (None, None);
    let shows = |hole: &&ConversationHole| {
        let ranges = input.time_ranges;
        ranges.is_none_or(|ranges| ranges.iter().any(|range| range_touches_hole(range, hole)))
    };
    for hole in holes.iter().filter(shows) {
        if hole.ts_after <= anchor_ts && hole.ts_after > window_start {
            window_start = hole.ts_after;
            top_hole = Some(hole);
        }
        if hole.ts_before >= anchor_ts && hole.ts_before < window_end {
            window_end = hole.ts_before;
            bottom_hole = Some(hole);
        }
    }
    let in_window: Vec<&Item<'_>> = collected
        .items
        .iter()
        .filter(|item| item.effective_ts >= window_start && item.effective_ts <= window_end)
        .collect();

    let mut entries = Vec::with_capacity(in_window.len());
    let mut previous: Option<&Item<'_>> = None;
    for item in &in_window {
        if let Some(previous) = previous
            && let Some(divider) = collected.divider_before.get(&item.entry.key())
            && (Some(previous.entry.key()) == divider.previous_key
                || previous.conversation_key != item.conversation_key)
        {
            entries.push(divider.divider.clone());
        }
        entries.push(item.entry.clone());
        previous = Some(item);
    }

    let view = ViewModel::new(TranscriptModel::new(input, &collected), input.time_ranges);
    let mut logical_by_uuid = HashMap::with_capacity(in_window.len());
    let mut time_by_uuid = HashMap::with_capacity(in_window.len());
    for item in &in_window {
        let origin = item.entry.origin();
        let known = origin
            .map(|origin| (origin.conversation_id.as_str(), origin.position.get()))
            .filter(|(id, _)| collected.extent_by_id.contains_key(id));
        let uuid = item.entry.uuid();
        logical_by_uuid.insert(uuid.to_owned(), view.at(item.effective_ts, known));
        time_by_uuid.insert(uuid.to_owned(), item.effective_ts);
    }
    let first = in_window.first();
    let logical_start = first
        .and_then(|item| logical_by_uuid.get(item.entry.uuid()))
        .copied()
        .unwrap_or(0.0);
    let logical_end = bottom_hole.map_or(view.total, |hole| {
        view.at(
            hole.ts_before,
            Some((&hole.conversation_id, hole.start_position)),
        )
    });
    PagingWindow {
        entries: Shared::new(entries),
        top_hole: top_hole.cloned(),
        bottom_hole: bottom_hole.cloned(),
        anchor_ts,
        logical_by_uuid,
        time_by_uuid,
        logical_start,
        logical_end: logical_end.max(logical_start),
        view,
        extents: input
            .conversations
            .iter()
            .map(|extent| (extent.conversation_id.clone(), extent.clone()))
            .collect(),
        blocks: input.blocks.to_vec(),
        time_ranges: input.time_ranges.map(<[TimeRange]>::to_vec),
        holes,
    }
}

impl PagingWindow {
    /// Whether the last turn there is shows.
    #[must_use]
    pub fn reaches_tail(&self) -> bool {
        self.bottom_hole.is_none()
    }

    /// How long the transcript of the tab is.
    #[must_use]
    pub fn logical_total(&self) -> f64 {
        self.view.total
    }

    /// The place at a position of the whole transcript.
    #[must_use]
    pub fn target_at(&self, logical: f64) -> Option<LogicalTarget> {
        self.view.target_at(logical)
    }

    /// The time at a position of the whole transcript, where the agent wrote any.
    #[must_use]
    pub fn time_at(&self, logical: f64) -> Option<f64> {
        let located = self.target_at(logical)?;
        let extent = self.extents.get(&located.conversation_id);
        let has_time = extent.is_none_or(|extent| extent.has_timestamps);
        Some(located.ts).filter(|ts| has_time && *ts > 0.0 && ts.is_finite())
    }

    fn is_held(&self, conversation_id: &str, position: f64) -> bool {
        let extent = self.extents.get(conversation_id);
        extent.is_some_and(|extent| position >= extent.tail_start_position.get())
            || self.blocks.iter().any(|block| {
                block.conversation_id == conversation_id
                    && position >= start_of(block)
                    && position < block.end_position
            })
    }

    fn position_of(&self, conversation_id: &str, ts: f64) -> f64 {
        let anchors = &self.view.transcript.anchors_by_conversation;
        anchors
            .get(conversation_id)
            .map_or(0.0, |anchors| position_at_time(anchors, ts))
    }

    /// The page that fills the hole at an edge. In a column's tab it is the page around the nearest time the tab
    /// shows, so what other columns wrote is not read.
    #[must_use]
    pub fn request_for(&self, edge: WindowEdge) -> Option<PageRequest> {
        match edge {
            WindowEdge::Top => {
                let hole = self.top_hole.as_ref()?;
                let contiguous = PageRequest {
                    conversation_id: hole.conversation_id.clone(),
                    direction: TranscriptPageDirection::Before,
                    cursor: Some(hole.end_cursor.clone()),
                    position: None,
                    until_position: hole.tail_start_position,
                    source_token: hole.source_token.clone(),
                };
                let mut ranges = self.time_ranges.iter().flatten();
                let nearest = ranges.rfind(|range| range_touches_hole(range, hole));
                let target = nearest
                    .map(|range| range.end)
                    .filter(|end| *end < hole.ts_after);
                Some(self.around_time_or(hole, target, contiguous))
            }
            WindowEdge::Bottom => {
                let hole = self.bottom_hole.as_ref()?;
                let contiguous = match &hole.start_cursor {
                    None => around_in(hole, 0.0),
                    Some(cursor) => PageRequest {
                        conversation_id: hole.conversation_id.clone(),
                        direction: TranscriptPageDirection::After,
                        cursor: Some(cursor.clone()),
                        position: None,
                        until_position: hole.end_position,
                        source_token: hole.source_token.clone(),
                    },
                };
                let mut ranges = self.time_ranges.iter().flatten();
                let nearest = ranges.find(|range| range_touches_hole(range, hole));
                let target = nearest
                    .map(|range| range.start)
                    .filter(|start| *start > hole.ts_before);
                Some(self.around_time_or(hole, target, contiguous))
            }
        }
    }

    fn around_time_or(
        &self,
        hole: &ConversationHole,
        target: Option<f64>,
        contiguous: PageRequest,
    ) -> PageRequest {
        let id = &hole.conversation_id;
        let position = target.map(|target| self.position_of(id, target));
        let inside = position.filter(|position| {
            *position > hole.start_position
                && *position < hole.end_position
                && !self.is_held(id, *position)
        });
        inside.map_or(contiguous, |position| around_in(hole, position))
    }

    /// The page around a moment, when it is in no page that is held.
    #[must_use]
    pub fn request_for_time(&self, ts: f64) -> Option<PageRequest> {
        let hole = self
            .holes
            .iter()
            .find(|hole| ts > hole.ts_before && ts < hole.ts_after)?;
        let position = self
            .position_of(&hole.conversation_id, ts)
            .max(hole.start_position)
            .min(hole.start_position.max(hole.end_position - 1.0));
        self.request_for_position(&hole.conversation_id, position)
    }

    /// The page around a position, when it is in no page that is held.
    #[must_use]
    pub fn request_for_position(
        &self,
        conversation_id: &str,
        position: f64,
    ) -> Option<PageRequest> {
        let extent = self.extents.get(conversation_id)?;
        if !extent.pageable || self.is_held(conversation_id, position) {
            return None;
        }
        let tail_start = extent.tail_start_position.get();
        let mut blocks = self.blocks.iter();
        let held = blocks.find(|block| block.conversation_id == conversation_id);
        Some(PageRequest {
            conversation_id: conversation_id.to_owned(),
            direction: TranscriptPageDirection::Around,
            cursor: None,
            position: Some(js::round(position).min(tail_start).max(0.0)),
            until_position: tail_start,
            source_token: held.map(|block| block.source_token.clone()),
        })
    }
}

fn around_in(hole: &ConversationHole, position: f64) -> PageRequest {
    PageRequest {
        conversation_id: hole.conversation_id.clone(),
        direction: TranscriptPageDirection::Around,
        cursor: None,
        position: Some(js::round(position)),
        until_position: hole.end_position,
        source_token: hole.source_token.clone(),
    }
}

/// Whether a page answers a request and brings something.
#[must_use]
pub fn page_fits_request(request: &PageRequest, page: &HeldBlock) -> bool {
    page.conversation_id == request.conversation_id
        && page.end_position >= page.start_position
        && (request.direction == TranscriptPageDirection::Around
            || page.start_position < page.end_position
            || page.reached_start)
}

#[must_use]
pub fn held_bytes(blocks: &[Shared<HeldBlock>]) -> f64 {
    let sizes = blocks
        .iter()
        .map(|block| (block.end_position - block.start_position).max(0.0));
    // The sum of nothing is -0 in Rust.
    sizes.fold(0.0, |total, size| total + size)
}

fn held_entry_count(blocks: &[Shared<HeldBlock>]) -> usize {
    blocks.iter().map(|block| block.entries.len()).sum()
}

/// How far a page is from the reader in time. `None` when the reader is in it.
fn distance_from(block: &HeldBlock, reader_ts: f64) -> Option<f64> {
    let times = block.entries.iter().map(|entry| entry.ts());
    let times = times.filter(|ts| *ts > 0.0);
    let (first, last) = times.fold((f64::INFINITY, f64::NEG_INFINITY), |(first, last), ts| {
        (first.min(ts), last.max(ts))
    });
    if !first.is_finite() {
        Some(f64::INFINITY)
    } else if reader_ts < first {
        Some(first - reader_ts)
    } else if reader_ts > last {
        Some(reader_ts - last)
    } else {
        None
    }
}

/// How much is held at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldLimits {
    pub bytes: f64,
    pub entries: usize,
}

impl Default for HeldLimits {
    fn default() -> Self {
        Self {
            bytes: HISTORY_WINDOW_MAX_BYTES as f64,
            entries: MAX_HELD_PAGE_ENTRIES,
        }
    }
}

/// Adds a page, and drops those furthest from the reader when it is too much. The new page and the one the reader
/// is in stay.
#[must_use]
pub fn insert_block(
    blocks: &[Shared<HeldBlock>],
    page: Shared<HeldBlock>,
    reader_ts: f64,
    limits: HeldLimits,
) -> HeldBlocks {
    let is_same_place = |block: &HeldBlock| {
        block.conversation_id == page.conversation_id
            && block.start_position == page.start_position
            && block.end_position == page.end_position
    };
    let mut next: Vec<Shared<HeldBlock>> = blocks
        .iter()
        .filter(|block| !is_same_place(block))
        .cloned()
        .collect();
    next.push(page.clone());
    while next.len() > 1
        && (held_bytes(&next) > limits.bytes || held_entry_count(&next) > limits.entries)
    {
        let mut farthest: Option<(usize, f64)> = None;
        for (index, block) in next.iter().enumerate() {
            if *block == page {
                continue;
            }
            if let Some(distance) = distance_from(block, reader_ts)
                && farthest.is_none_or(|(_, farthest)| distance > farthest)
            {
                farthest = Some((index, distance));
            }
        }
        let Some((index, _)) = farthest else {
            break;
        };
        next.remove(index);
    }
    Shared::new(next)
}

/// Keeps as a page what a new tail does not hold any more, so no hole opens between it and the pages before it.
#[must_use]
pub fn retain_seam(
    previous_tail: &Tail,
    next_tail: &Tail,
    blocks: &HeldBlocks,
    reader_ts: f64,
) -> HeldBlocks {
    if blocks.is_empty() || previous_tail == next_tail {
        return blocks.clone();
    }
    let after = notices_of(next_tail);
    let mut result = blocks.clone();
    for (conversation_id, previous) in notices_of(previous_tail) {
        let Some(next) = after
            .get(conversation_id)
            .filter(|next| next.position > previous.position)
        else {
            continue;
        };
        let held = result
            .iter()
            .find(|block| block.conversation_id == conversation_id);
        let Some(source_token) = held.map(|block| block.source_token.clone()) else {
            continue;
        };
        let is_dropped = |entry: &&Entry| {
            entry.origin().is_some_and(|origin| {
                origin.conversation_id == conversation_id
                    && origin.position >= previous.position
                    && origin.position < next.position
            })
        };
        let page = HeldBlock {
            conversation_id: conversation_id.to_owned(),
            source_token,
            start_cursor: previous.cursor,
            end_cursor: next.cursor.clone(),
            start_position: previous.position,
            end_position: next.position,
            reached_start: false,
            entries: previous_tail.iter().filter(is_dropped).cloned().collect(),
        };
        result = insert_block(&result, Shared::new(page), reader_ts, HeldLimits::default());
    }
    result
}

/// The turn at a position, or the last one before it.
#[must_use]
pub fn entry_near_position(entries: &[Entry], position: f64) -> Option<&TranscriptEntry> {
    let mut best = None;
    for entry in entries {
        let Some(origin) = entry.origin() else {
            continue;
        };
        if origin.position > position {
            best = best.or(Some(entry));
            break;
        }
        best = Some(entry);
    }
    best.or(entries.first()).map(|entry| &**entry)
}
