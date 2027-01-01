use dioxus::prelude::*;

use crate::badges::pill::{TINTED_PILL_EDGE, TINTED_PILL_FILL};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CountBadgeVariant {
    Solid,
    /// In the color of the text around it.
    #[default]
    Tinted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CountBadgeSize {
    /// Over an icon.
    Xs,
    /// After the label it counts.
    #[default]
    Pill,
}

/// The fill of a solid badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CountBadgeTone {
    #[default]
    Accent,
    Danger,
}

/// How many there are.
#[component]
pub fn CountBadge(
    count: usize,
    #[props(default)] variant: CountBadgeVariant,
    #[props(default)] tone: CountBadgeTone,
    #[props(default)] size: CountBadgeSize,
    #[props(default)] class: String,
    test_id: Option<String>,
) -> Element {
    let size_class = match size {
        CountBadgeSize::Xs => "h-3.5 min-w-3.5 px-[3px] text-[10px] font-semibold tabular-nums",
        CountBadgeSize::Pill => {
            "h-[18px] min-w-[18px] px-1 text-[11px] font-semibold proportional-nums"
        }
    };
    let is_tinted = variant == CountBadgeVariant::Tinted;
    let variant_class = match (is_tinted, tone) {
        (true, _) => "border",
        (false, CountBadgeTone::Accent) => "bg-accent-emphasis text-accent-on",
        (false, CountBadgeTone::Danger) => "bg-red-600 text-white",
    };
    let style = is_tinted
        .then(|| format!("background-color:{TINTED_PILL_FILL};border-color:{TINTED_PILL_EDGE}"));
    rsx! {
        span {
            class: "inline-flex items-center justify-center rounded-full leading-none select-none {size_class} {variant_class} {class}",
            style,
            "data-testid": test_id,
            if size == CountBadgeSize::Pill {
                span { class: "[text-box:trim-both_cap_alphabetic]", "{count}" }
            } else {
                "{count}"
            }
        }
    }
}
