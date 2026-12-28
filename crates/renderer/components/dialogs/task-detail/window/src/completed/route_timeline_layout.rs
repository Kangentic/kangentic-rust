//! Where each stretch of a task's work stands on the lane of the Route card: `route-timeline-layout.ts`.
//!
//! Short gaps are joined, time no agent covers is a stretch of its own, and a long wait is folded to a fixed width.

use jiff::tz::TimeZone;
use kangentic_shared_domain::js::parse_date;
use kangentic_shared_types::{
    TaskReportActivityBand, TaskReportActivityKind, TaskReportRouteColumn,
};
use serde::{Deserialize, Serialize};

/// A gap shorter than this belongs to the band before it.
pub const MERGE_GAP_MS: f64 = 90_000.0;
/// A stretch with no work in it that is longer than this is folded.
pub const FOLD_OVER_MS: f64 = 2.0 * 60.0 * 60.0 * 1000.0;
/// How wide a folded stretch is drawn.
pub const FOLDED_WIDTH_MS: f64 = 25.0 * 60.0 * 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineKind {
    /// No agent ran.
    #[serde(rename = "none")]
    None,
    #[serde(untagged)]
    Activity(TaskReportActivityKind),
}

/// `TimelineSegment`. Times are milliseconds since 1970.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSegment {
    pub kind: TimelineKind,
    pub start_ms: f64,
    pub end_ms: f64,
    pub swimlane_id: Option<String>,
    /// The recorded time in it, without the gaps that were joined.
    pub measured_ms: f64,
    pub left_percent: f64,
    pub width_percent: f64,
    pub folded: bool,
}

/// One stay in a column, on the strip under the lane.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineStripSegment {
    pub swimlane_id: String,
    pub start_ms: f64,
    pub color: String,
    pub left_percent: f64,
    pub width_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteTimelineLayout {
    pub start_ms: f64,
    pub end_ms: f64,
    /// They cover the lane from end to end.
    pub segments: Vec<TimelineSegment>,
    pub strip: Vec<TimelineStripSegment>,
}

/// A segment before it has a place on the lane.
struct Stretch {
    kind: TimelineKind,
    start_ms: f64,
    end_ms: f64,
    swimlane_id: Option<String>,
    measured_ms: f64,
}

impl Stretch {
    fn no_agent(start_ms: f64, end_ms: f64) -> Self {
        Self {
            kind: TimelineKind::None,
            start_ms,
            end_ms,
            swimlane_id: None,
            measured_ms: end_ms - start_ms,
        }
    }

    fn is_folded(&self) -> bool {
        self.kind != TimelineKind::Activity(TaskReportActivityKind::Active)
            && self.end_ms - self.start_ms > FOLD_OVER_MS
    }

    fn drawn_ms(&self) -> f64 {
        if self.is_folded() {
            FOLDED_WIDTH_MS
        } else {
            self.end_ms - self.start_ms
        }
    }
}

#[expect(clippy::cast_precision_loss, reason = "a date fits a float exactly")]
fn time_of(text: &str, zone: &TimeZone) -> Option<f64> {
    parse_date(text, zone).map(|time| time as f64)
}

/// The bands inside the span, in order and with no overlap. A band whose start is no date is not among them.
fn clipped(
    bands: &[TaskReportActivityBand],
    span_start_ms: f64,
    span_end_ms: f64,
    zone: &TimeZone,
) -> Vec<Stretch> {
    let clip = |band: &TaskReportActivityBand| {
        let start = time_of(&band.started_at, zone)?;
        let start_ms = start.max(span_start_ms);
        let end_ms = (start + band.duration_ms.get()).min(span_end_ms);
        (end_ms > start_ms).then(|| Stretch {
            kind: TimelineKind::Activity(band.kind),
            start_ms,
            end_ms,
            swimlane_id: band.swimlane_id.clone(),
            measured_ms: end_ms - start_ms,
        })
    };
    let mut stretches: Vec<_> = bands.iter().filter_map(clip).collect();
    stretches.sort_by(|first, second| first.start_ms.total_cmp(&second.start_ms));
    stretches
}

/// The span as stretches that touch each other.
fn stretches_of(
    bands: &[TaskReportActivityBand],
    span_start_ms: f64,
    span_end_ms: f64,
    zone: &TimeZone,
) -> Vec<Stretch> {
    let mut merged: Vec<Stretch> = Vec::new();
    for stretch in clipped(bands, span_start_ms, span_end_ms, zone) {
        let Some(previous) = merged.last_mut() else {
            merged.push(stretch);
            continue;
        };
        // Where two sessions overlap, the earlier one keeps its time.
        let start_ms = stretch.start_ms.max(previous.end_ms);
        if stretch.end_ms <= start_ms {
            continue;
        }
        let gap_ms = start_ms - previous.end_ms;
        if gap_ms > 0.0 && gap_ms < MERGE_GAP_MS {
            previous.end_ms = start_ms;
        }
        let measured_ms = stretch.end_ms - start_ms;
        let continues = previous.end_ms == start_ms
            && previous.kind == stretch.kind
            && previous.swimlane_id == stretch.swimlane_id;
        if continues {
            previous.end_ms = stretch.end_ms;
            previous.measured_ms += measured_ms;
        } else {
            merged.push(Stretch {
                start_ms,
                measured_ms,
                ..stretch
            });
        }
    }
    if let Some(last) = merged.last_mut()
        && span_end_ms > last.end_ms
        && span_end_ms - last.end_ms < MERGE_GAP_MS
    {
        last.end_ms = span_end_ms;
    }

    let mut filled = Vec::new();
    let mut covered_ms = span_start_ms;
    for stretch in merged {
        if stretch.start_ms > covered_ms {
            filled.push(Stretch::no_agent(covered_ms, stretch.start_ms));
        }
        covered_ms = stretch.end_ms;
        filled.push(stretch);
    }
    if span_end_ms > covered_ms {
        filled.push(Stretch::no_agent(covered_ms, span_end_ms));
    }
    filled
}

/// The percent a time stands at. Inside a folded stretch the time runs faster.
fn percent_at(segments: &[TimelineSegment], time_ms: f64) -> f64 {
    let found = segments.iter().find(|segment| time_ms <= segment.end_ms);
    let Some(segment) = found.or(segments.last()) else {
        return 0.0;
    };
    let length_ms = segment.end_ms - segment.start_ms;
    let fraction = if length_ms > 0.0 {
        (time_ms - segment.start_ms) / length_ms
    } else {
        0.0
    };
    segment.left_percent + fraction * segment.width_percent
}

/// The lane from `started_at` to `ended_at`. A date that is missing or unreadable gives way to the first start or
/// the last end of the bands. `None` when there is nothing to draw.
#[must_use]
pub fn layout_route_timeline(
    bands: &[TaskReportActivityBand],
    route: &[TaskReportRouteColumn],
    started_at: Option<&str>,
    ended_at: Option<&str>,
    zone: &TimeZone,
) -> Option<RouteTimelineLayout> {
    let (mut first_band_ms, mut last_band_ms) = (f64::INFINITY, f64::NEG_INFINITY);
    for band in bands {
        if let Some(band_start_ms) = time_of(&band.started_at, zone) {
            first_band_ms = first_band_ms.min(band_start_ms);
            last_band_ms = last_band_ms.max(band_start_ms + band.duration_ms.get());
        }
    }
    let start_ms = started_at
        .and_then(|text| time_of(text, zone))
        .unwrap_or(first_band_ms);
    let end_ms = ended_at
        .and_then(|text| time_of(text, zone))
        .unwrap_or(last_band_ms);
    if !start_ms.is_finite() || !end_ms.is_finite() || end_ms <= start_ms {
        return None;
    }
    let stretches = stretches_of(bands, start_ms, end_ms, zone);
    if stretches
        .iter()
        .all(|stretch| stretch.kind == TimelineKind::None)
    {
        return None;
    }

    let total_drawn_ms: f64 = stretches.iter().map(Stretch::drawn_ms).sum();
    let mut left_ms = 0.0;
    let place = |stretch: Stretch| {
        let drawn_ms = stretch.drawn_ms();
        let left_percent = (left_ms / total_drawn_ms) * 100.0;
        left_ms += drawn_ms;
        TimelineSegment {
            left_percent,
            width_percent: (drawn_ms / total_drawn_ms) * 100.0,
            folded: stretch.is_folded(),
            kind: stretch.kind,
            start_ms: stretch.start_ms,
            end_ms: stretch.end_ms,
            swimlane_id: stretch.swimlane_id,
            measured_ms: stretch.measured_ms,
        }
    };
    let segments: Vec<TimelineSegment> = stretches.into_iter().map(place).collect();

    let mut strip = Vec::new();
    for column in route {
        for visit in &column.visits {
            let Some(visit_start_ms) = time_of(&visit.started_at, zone) else {
                continue;
            };
            let visit_end_ms = visit_start_ms + visit.duration_ms.get();
            if visit_end_ms <= start_ms || visit_start_ms >= end_ms {
                continue;
            }
            let left_percent = percent_at(&segments, visit_start_ms.clamp(start_ms, end_ms));
            let right_percent = percent_at(&segments, visit_end_ms.clamp(start_ms, end_ms));
            let width_percent = right_percent - left_percent;
            if width_percent > 0.0 {
                strip.push(TimelineStripSegment {
                    swimlane_id: column.swimlane_id.clone(),
                    start_ms: visit_start_ms,
                    color: column.color.clone(),
                    left_percent,
                    width_percent,
                });
            }
        }
    }
    strip.sort_by(|first, second| first.left_percent.total_cmp(&second.left_percent));
    Some(RouteTimelineLayout {
        start_ms,
        end_ms,
        segments,
        strip,
    })
}

/// The segment under a point of the lane.
#[must_use]
pub fn segment_at_percent(segments: &[TimelineSegment], percent: f64) -> Option<&TimelineSegment> {
    let after = segments.partition_point(|segment| segment.left_percent <= percent);
    segments.get(after.saturating_sub(1))
}
