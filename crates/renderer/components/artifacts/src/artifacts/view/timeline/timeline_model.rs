//! The Timeline's stops, and where its cards and dots stand.

use kangentic_shared_domain::js;
use kangentic_shared_types::{ArtifactNoteSender, LocalArtifact, OrUnknown, ViewerVersionRef};
use serde::Serialize;

use crate::artifacts::view::artifacts_view_model::{ORIGINAL, rising};

/// One version on the Timeline.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineStop {
    pub version: ViewerVersionRef,
    pub saved_at: String,
    /// What was asked for, one entry for each note.
    pub prompt: Vec<String>,
    pub prompt_from: Vec<OrUnknown<ArtifactNoteSender>>,
}

/// How many cards show at once, and how wide each is, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineLayout {
    pub shown_cards: usize,
    pub card_width: f64,
    /// From one card's left edge to the next one's.
    pub pitch: f64,
}

pub const TIMELINE_CARD_GAP: f64 = 8.0;
const MAX_SHOWN_CARDS: usize = 5;
const MIN_CARD_WIDTH: f64 = 112.0;
/// Past this many stops, only every tenth has a dot.
const MAX_DOTS: usize = 25;
const DOT_EVERY: usize = 10;
/// How many cards past each edge are drawn, so their pictures are there when they come in.
const CARDS_AHEAD: usize = 2;

#[expect(clippy::cast_precision_loss, reason = "a count of versions")]
const fn count(value: usize) -> f64 {
    value as f64
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole number that the caller holds between zero and a count of versions"
)]
const fn index_of(value: f64) -> usize {
    value as usize
}

/// The Original when there is one, then every version from the oldest.
#[must_use]
pub fn timeline_stops(artifact: &LocalArtifact) -> Vec<TimelineStop> {
    let mut versions: Vec<_> = artifact.versions.iter().collect();
    versions.sort_by(|left, right| rising(left.number, right.number));
    let original = artifact.original.iter().map(|original| TimelineStop {
        version: ORIGINAL,
        saved_at: original.saved_at.clone(),
        prompt: Vec::new(),
        prompt_from: Vec::new(),
    });
    let versions = versions.into_iter().map(|version| TimelineStop {
        version: ViewerVersionRef::Number(version.number),
        saved_at: version.saved_at.clone(),
        prompt: version.prompt.clone().unwrap_or_default(),
        prompt_from: version.prompt_from.clone().unwrap_or_default(),
    });
    original.chain(versions).collect()
}

/// Five cards across the row, or as many as there are, or as many as fit.
#[must_use]
pub fn timeline_layout(stop_count: usize, width: f64) -> TimelineLayout {
    let fitting = ((width + TIMELINE_CARD_GAP) / (MIN_CARD_WIDTH + TIMELINE_CARD_GAP)).floor();
    let shown_cards = index_of(count(stop_count.min(MAX_SHOWN_CARDS)).min(fitting).max(1.0));
    let pitch = (width + TIMELINE_CARD_GAP) / count(shown_cards);
    TimelineLayout {
        shown_cards,
        card_width: pitch - TIMELINE_CARD_GAP,
        pitch,
    }
}

/// Where a stop's dot stands: over its card while every card shows, else spread along the row.
#[must_use]
pub fn tick_at(layout: &TimelineLayout, stop_count: usize, width: f64, index: usize) -> f64 {
    let half = layout.card_width / 2.0;
    if stop_count <= layout.shown_cards {
        return count(index) * layout.pitch + half;
    }
    half + (count(index) * (width - layout.card_width)) / (count(stop_count) - 1.0)
}

/// The stop nearest to a pointer.
#[must_use]
pub fn stop_at(layout: &TimelineLayout, stop_count: usize, width: f64, x: f64) -> usize {
    if stop_count <= 1 {
        return 0;
    }
    let last = count(stop_count - 1);
    let first = tick_at(layout, stop_count, width, 0);
    let step = (tick_at(layout, stop_count, width, stop_count - 1) - first) / last;
    let index = if step > 0.0 {
        (x - first) / step
    } else if width > 0.0 {
        x / width * last
    } else {
        0.0
    };
    index_of(js::round(index).min(last).max(0.0))
}

/// The first card that shows, with the chosen one in the middle until an end is reached.
#[must_use]
pub const fn first_shown_card(layout: &TimelineLayout, stop_count: usize, index: usize) -> usize {
    let centered = index.saturating_sub(layout.shown_cards / 2);
    let last = stop_count.saturating_sub(layout.shown_cards);
    if centered < last { centered } else { last }
}

/// Whether a stop has a dot.
#[must_use]
pub const fn dot_shows(stop_count: usize, index: usize) -> bool {
    stop_count <= MAX_DOTS || index.is_multiple_of(DOT_EVERY)
}

/// The stops whose pictures are wanted: those that show, and two past each edge.
#[must_use]
pub fn stops_to_draw<'stops>(
    layout: &TimelineLayout,
    stops: &'stops [TimelineStop],
    index: usize,
) -> &'stops [TimelineStop] {
    let first = first_shown_card(layout, stops.len(), index);
    let end = (first + layout.shown_cards + CARDS_AHEAD).min(stops.len());
    stops
        .get(first.saturating_sub(CARDS_AHEAD)..end)
        .unwrap_or_default()
}
