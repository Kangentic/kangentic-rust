//! The bar that shows how far a workflow is: a dot for each task, or stretches when there are many.

use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

/// Up to this many tasks have a dot each.
pub const PER_TASK_DOT_LIMIT: i64 = 12;
/// Up to this many live tasks have a dot each between two stretches.
pub const LIVE_DOT_LIMIT: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgressKind {
    Done,
    Working,
    NeedsYou,
    Idle,
}

impl ProgressKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Working => "working",
            Self::NeedsYou => "needs-you",
            Self::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ProgressSegment {
    pub kind: ProgressKind,
    pub dot: bool,
    pub weight: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgressShapeKind {
    PerTask,
    Split,
    Share,
}

impl ProgressShapeKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PerTask => "per-task",
            Self::Split => "split",
            Self::Share => "share",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressShape {
    pub kind: ProgressShapeKind,
    pub segments: Vec<ProgressSegment>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressCounts {
    pub total: i64,
    pub done: i64,
    pub working: i64,
    pub needs_you: i64,
}

impl ProgressCounts {
    #[must_use]
    pub fn new(total: Number, done: Number, working: usize, needs_you: usize) -> Self {
        let count = |number: Number| number.as_i64().unwrap_or(0);
        let live = |number: usize| i64::try_from(number).unwrap_or(i64::MAX);
        Self {
            total: count(total),
            done: count(done),
            working: live(working),
            needs_you: live(needs_you),
        }
    }
}

#[must_use]
pub fn progress_shape(counts: &ProgressCounts) -> ProgressShape {
    let total = counts.total.max(0);
    let done = counts.done.clamp(0, total);
    let working = counts.working.clamp(0, total - done);
    let needs_you = counts.needs_you.clamp(0, total - done - working);
    let idle = total - done - working - needs_you;
    let by_kind = [
        (ProgressKind::Done, done),
        (ProgressKind::Working, working),
        (ProgressKind::NeedsYou, needs_you),
        (ProgressKind::Idle, idle),
    ];
    let dots = |(kind, count): (ProgressKind, i64)| {
        (0..count).map(move |_| ProgressSegment {
            kind,
            dot: true,
            weight: 1,
        })
    };
    let stretch = |(kind, weight): (ProgressKind, i64)| {
        (weight > 0).then_some(ProgressSegment {
            kind,
            dot: false,
            weight,
        })
    };
    if total <= PER_TASK_DOT_LIMIT {
        return ProgressShape {
            kind: ProgressShapeKind::PerTask,
            segments: by_kind.into_iter().flat_map(dots).collect(),
        };
    }
    if working + needs_you <= LIVE_DOT_LIMIT {
        let [done, working, needs_you, idle] = by_kind;
        let live = [working, needs_you].into_iter().flat_map(dots);
        let segments = stretch(done).into_iter().chain(live).chain(stretch(idle));
        return ProgressShape {
            kind: ProgressShapeKind::Split,
            segments: segments.collect(),
        };
    }
    ProgressShape {
        kind: ProgressShapeKind::Share,
        segments: by_kind.into_iter().filter_map(stretch).collect(),
    }
}
