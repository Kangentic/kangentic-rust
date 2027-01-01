//! Which pills of the bar fold away when it gets narrow.

use std::collections::{BTreeMap, BTreeSet};

/// A pill that can fold, in the order they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContextBarFoldId {
    Shell,
    Version,
    AgentActive,
    Elapsed,
    Tokens,
    ToolCalls,
    Cost,
    ContextFraction,
    RateLimits,
    Context,
    Agent,
}

/// The first to fold comes first.
pub const CONTEXT_BAR_FOLD_ORDER: [ContextBarFoldId; 11] = [
    ContextBarFoldId::Shell,
    ContextBarFoldId::Version,
    ContextBarFoldId::AgentActive,
    ContextBarFoldId::Elapsed,
    ContextBarFoldId::Tokens,
    ContextBarFoldId::ToolCalls,
    ContextBarFoldId::Cost,
    ContextBarFoldId::ContextFraction,
    ContextBarFoldId::RateLimits,
    ContextBarFoldId::Context,
    ContextBarFoldId::Agent,
];

/// How long a meter's track wants to be while anything optional still shows.
pub const METER_COMFORT_TRACK_PX: f64 = 80.0;

impl ContextBarFoldId {
    /// Its name in the page.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Version => "version",
            Self::AgentActive => "agent-active",
            Self::Elapsed => "elapsed",
            Self::Tokens => "tokens",
            Self::ToolCalls => "tool-calls",
            Self::Cost => "cost",
            Self::ContextFraction => "context-fraction",
            Self::RateLimits => "rate-limits",
            Self::Context => "context",
            Self::Agent => "agent",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        CONTEXT_BAR_FOLD_ORDER
            .into_iter()
            .find(|id| id.as_str() == name)
    }

    /// Whether it folds before a meter gets shorter than it wants to be.
    fn is_optional(self) -> bool {
        self < Self::RateLimits
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextBarFoldItem {
    pub id: ContextBarFoldId,
    /// With the gap beside it.
    pub width: f64,
}

/// The widths of a bar, in pixels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ContextBarFoldInput {
    pub available: f64,
    /// What never folds.
    pub fixed_width: f64,
    pub items: Vec<ContextBarFoldItem>,
    /// The button that shows what folded.
    pub more_width: f64,
    /// What each meter wants on top of its least width.
    pub meter_comfort: BTreeMap<ContextBarFoldId, f64>,
}

/// Folds one pill after another until the rest fits.
#[must_use]
pub fn resolve_context_bar_fold(input: &ContextBarFoldInput) -> BTreeSet<ContextBarFoldId> {
    let mut folded = BTreeSet::new();
    let is_present = |id| input.items.iter().any(|item| item.id == id);
    for id in CONTEXT_BAR_FOLD_ORDER {
        if shown_width(input, &folded) <= input.available {
            break;
        }
        if is_present(id) {
            folded.insert(id);
        }
    }
    folded
}

fn shown_width(input: &ContextBarFoldInput, folded: &BTreeSet<ContextBarFoldId>) -> f64 {
    let shown = || input.items.iter().filter(|item| !folded.contains(&item.id));
    let comfort = if shown().any(|item| item.id.is_optional()) {
        shown().fold(0.0, |total, item| {
            total
                + input
                    .meter_comfort
                    .get(&item.id)
                    .copied()
                    .unwrap_or_default()
        })
    } else {
        0.0
    };
    let more = if folded.is_empty() {
        0.0
    } else {
        input.more_width
    };
    shown().fold(input.fixed_width + more + comfort, |total, item| {
        total + item.width
    })
}
