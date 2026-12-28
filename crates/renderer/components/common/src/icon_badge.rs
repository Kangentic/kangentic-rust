use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_UP, CHECK, CLOCK, GIT_COMMIT_HORIZONTAL, PLAY, X};

/// What a badge over an icon says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconBadgeKind {
    Problems,
    Ready,
    Uncommitted,
    Unpushed,
    Running,
    Idle,
    Attention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconBadgePlacement {
    /// On the corner of an icon.
    #[default]
    Overlay,
    /// In a row of a tooltip.
    Tip,
}

impl IconBadgeKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Problems => "problems",
            Self::Ready => "ready",
            Self::Uncommitted => "uncommitted",
            Self::Unpushed => "unpushed",
            Self::Running => "running",
            Self::Idle => "idle",
            Self::Attention => "attention",
        }
    }

    const fn fill(self, placement: IconBadgePlacement) -> &'static str {
        match (self, placement) {
            (Self::Problems, _) => "bg-red-600 text-white",
            (Self::Ready, _) => "bg-emerald-600 text-white",
            (Self::Uncommitted | Self::Unpushed, IconBadgePlacement::Overlay) => {
                "bg-fg-secondary text-surface-raised"
            }
            (Self::Uncommitted | Self::Unpushed, IconBadgePlacement::Tip) => {
                "bg-surface-hover text-fg"
            }
            (Self::Running | Self::Idle, _) => "bg-active text-surface-raised",
            (Self::Attention, _) => "bg-attention text-surface-raised",
        }
    }
}

#[component]
fn BadgeGlyph(kind: IconBadgeKind) -> Element {
    match kind {
        IconBadgeKind::Problems => rsx! {
            Icon { icon: X, size: 9.0, stroke_width: 4.0 }
        },
        IconBadgeKind::Ready => rsx! {
            Icon { icon: CHECK, size: 9.0, stroke_width: 4.0 }
        },
        IconBadgeKind::Uncommitted => rsx! {
            Icon { icon: GIT_COMMIT_HORIZONTAL, size: 12.0, stroke_width: 2.8 }
        },
        IconBadgeKind::Unpushed => rsx! {
            Icon { icon: ARROW_UP, size: 9.0, stroke_width: 4.0 }
        },
        IconBadgeKind::Running => rsx! {
            Icon { icon: PLAY, size: 8.0, fill: "currentColor", class: "translate-x-[0.5px]" }
        },
        IconBadgeKind::Idle | IconBadgeKind::Attention => rsx! {
            Icon { icon: CLOCK, size: 14.0, stroke_width: 3.4, class: "-translate-x-[0.5px] [&>circle]:hidden" }
        },
    }
}

/// A state over a header icon. A screen reader hears it from the control's own name or tooltip.
#[component]
pub fn IconBadge(
    kind: IconBadgeKind,
    #[props(default)] placement: IconBadgePlacement,
    test_id: Option<String>,
) -> Element {
    let place = match placement {
        IconBadgePlacement::Overlay => {
            "pointer-events-none absolute -right-1 -top-0.5 ring-2 ring-surface-raised "
        }
        IconBadgePlacement::Tip => "",
    };
    let fill = kind.fill(placement);
    let motion = if kind == IconBadgeKind::Running {
        "animate-pulse"
    } else {
        ""
    };
    rsx! {
        span {
            "aria-hidden": "true",
            class: "flex size-3.5 items-center justify-center rounded-full {place}{fill} {motion}",
            "data-testid": test_id,
            "data-badge": kind.as_str(),
            BadgeGlyph { kind }
        }
    }
}
