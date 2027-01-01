//! How the state of a pull request looks and reads: `lib/pr-state.ts`.
//!
//! A state or a readiness this version does not know is `None` here.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{PRMergeReadiness, PRState};
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon::{
    BAN, CIRCLE_CHECK, CIRCLE_X, CLOCK, GIT_MERGE, GIT_MERGE_CONFLICT, GIT_PULL_REQUEST,
    GIT_PULL_REQUEST_CLOSED, GIT_PULL_REQUEST_DRAFT,
};

const OPEN_BADGE_CLASS: &str = "bg-emerald-400/10 text-emerald-400 ring-1 ring-emerald-400/20";
const IN_FLIGHT_BADGE_CLASS: &str = "bg-sky-400/10 text-sky-400 ring-1 ring-sky-400/20";
const FIXABLE_BADGE_CLASS: &str = "bg-red-400/10 text-red-400 ring-1 ring-red-400/20";
const BLOCKED_BADGE_CLASS: &str = "bg-amber-400/10 text-amber-400 ring-1 ring-amber-400/20";
const MERGED_BADGE_CLASS: &str = "bg-purple-400/10 text-purple-400 ring-1 ring-purple-400/20";
const NEUTRAL_BADGE_CLASS: &str = "bg-surface-hover/50 text-fg-muted ring-1 ring-fg-muted/20";

/// The badge in a task's window.
#[derive(Debug, Clone, PartialEq)]
pub struct PrStatePresentation {
    /// `None` for a pull request whose state is not known.
    pub label: Option<Message>,
    pub badge_class: &'static str,
}

/// The pill with a pull request's number.
#[derive(Debug, Clone, PartialEq)]
pub struct PrPillPresentation {
    pub glyph: IconData,
    pub tone_class: &'static str,
    pub pulse: bool,
}

/// The pill on a board card.
#[derive(Debug, Clone, PartialEq)]
pub struct PrCardPresentation {
    pub glyph: IconData,
    pub tone_class: &'static str,
    pub state_icon: Option<IconData>,
    /// `None` for a pull request whose state is not known.
    pub word: Option<Message>,
}

#[must_use]
pub fn pr_state_presentation(
    state: Option<PRState>,
    readiness: Option<PRMergeReadiness>,
) -> PrStatePresentation {
    let (label, badge_class) = match state {
        Some(PRState::Open) => match readiness {
            Some(PRMergeReadiness::Ready) => (msg!("ready"), OPEN_BADGE_CLASS),
            Some(PRMergeReadiness::Failing) => (msg!("checks failing"), FIXABLE_BADGE_CLASS),
            Some(PRMergeReadiness::Blocked) => (msg!("blocked"), BLOCKED_BADGE_CLASS),
            Some(PRMergeReadiness::Conflicting) => (msg!("conflicts"), FIXABLE_BADGE_CLASS),
            Some(PRMergeReadiness::Queued) => (msg!("queued"), IN_FLIGHT_BADGE_CLASS),
            Some(PRMergeReadiness::Running) => (msg!("running"), IN_FLIGHT_BADGE_CLASS),
            Some(PRMergeReadiness::Unknown) | None => (msg!("open"), OPEN_BADGE_CLASS),
        },
        Some(PRState::Draft) => (msg!("draft"), NEUTRAL_BADGE_CLASS),
        Some(PRState::Merged) => (msg!("merged"), MERGED_BADGE_CLASS),
        Some(PRState::Closed) => (msg!("closed"), NEUTRAL_BADGE_CLASS),
        None => {
            return PrStatePresentation {
                label: None,
                badge_class: "",
            };
        }
    };
    PrStatePresentation {
        label: Some(label),
        badge_class,
    }
}

#[must_use]
pub fn pr_pill_presentation(
    state: Option<PRState>,
    readiness: Option<PRMergeReadiness>,
) -> PrPillPresentation {
    let (glyph, tone_class, pulse) = match state {
        Some(PRState::Open) => {
            let glyph = if readiness == Some(PRMergeReadiness::Conflicting) {
                GIT_MERGE_CONFLICT
            } else {
                GIT_PULL_REQUEST
            };
            let is_in_flight = matches!(
                readiness,
                Some(PRMergeReadiness::Queued | PRMergeReadiness::Running)
            );
            let tone_class = pr_state_presentation(state, readiness).badge_class;
            (glyph, tone_class, is_in_flight)
        }
        Some(PRState::Draft) => (GIT_PULL_REQUEST_DRAFT, NEUTRAL_BADGE_CLASS, false),
        Some(PRState::Merged) => (GIT_MERGE, MERGED_BADGE_CLASS, false),
        Some(PRState::Closed) => (GIT_PULL_REQUEST_CLOSED, NEUTRAL_BADGE_CLASS, false),
        None => (GIT_PULL_REQUEST, NEUTRAL_BADGE_CLASS, false),
    };
    PrPillPresentation {
        glyph,
        tone_class,
        pulse,
    }
}

#[must_use]
pub fn pr_card_presentation(
    state: Option<PRState>,
    readiness: Option<PRMergeReadiness>,
) -> PrCardPresentation {
    let (glyph, tone_class, state_icon, word) = match state {
        Some(PRState::Open) => {
            let (state_icon, word) = match readiness {
                Some(PRMergeReadiness::Ready) => (
                    Some(CIRCLE_CHECK),
                    msg!("Ready", context: "PR state on a board card"),
                ),
                Some(PRMergeReadiness::Failing) => (
                    Some(CIRCLE_X),
                    msg!("Checks", context: "PR state on a board card"),
                ),
                Some(PRMergeReadiness::Conflicting) => (
                    Some(CIRCLE_X),
                    msg!("Conflicts", context: "PR state on a board card"),
                ),
                Some(PRMergeReadiness::Blocked) => (
                    Some(BAN),
                    msg!("Blocked", context: "PR state on a board card"),
                ),
                Some(PRMergeReadiness::Queued) => (
                    Some(CLOCK),
                    msg!("Queued", context: "PR state on a board card"),
                ),
                Some(PRMergeReadiness::Running) => (
                    Some(CLOCK),
                    msg!("Running", context: "PR state on a board card"),
                ),
                Some(PRMergeReadiness::Unknown) | None => {
                    (None, msg!("Open", context: "PR state on a board card"))
                }
            };
            let tone_class = pr_state_presentation(state, readiness).badge_class;
            (GIT_PULL_REQUEST, tone_class, state_icon, Some(word))
        }
        Some(PRState::Draft) => {
            let word = msg!("Draft", context: "PR state on a board card");
            (
                GIT_PULL_REQUEST_DRAFT,
                NEUTRAL_BADGE_CLASS,
                None,
                Some(word),
            )
        }
        Some(PRState::Merged) => {
            let word = msg!("Merged", context: "PR state on a board card");
            (GIT_MERGE, MERGED_BADGE_CLASS, None, Some(word))
        }
        Some(PRState::Closed) => {
            let word = msg!("Closed", context: "PR state on a board card");
            (
                GIT_PULL_REQUEST_CLOSED,
                NEUTRAL_BADGE_CLASS,
                None,
                Some(word),
            )
        }
        None => (GIT_PULL_REQUEST, NEUTRAL_BADGE_CLASS, None, None),
    };
    PrCardPresentation {
        glyph,
        tone_class,
        state_icon,
        word,
    }
}

/// What a tip says about an open pull request.
#[must_use]
pub fn pr_merge_readiness_tooltip(
    state: Option<PRState>,
    readiness: Option<PRMergeReadiness>,
) -> Option<Message> {
    if state != Some(PRState::Open) {
        return None;
    }
    Some(match readiness? {
        PRMergeReadiness::Ready => msg!("Ready to merge as of the last PR refresh"),
        PRMergeReadiness::Failing => msg!("A check or build failed as of the last PR refresh"),
        PRMergeReadiness::Blocked => {
            msg!("Merge blocked by reviews or branch rules as of the last PR refresh")
        }
        PRMergeReadiness::Conflicting => {
            msg!("Merge conflicts with the base branch as of the last PR refresh")
        }
        PRMergeReadiness::Queued => {
            msg!("Required checks or policies are queued as of the last PR refresh")
        }
        PRMergeReadiness::Running => {
            msg!("Required checks or policies are running as of the last PR refresh")
        }
        PRMergeReadiness::Unknown => return None,
    })
}
