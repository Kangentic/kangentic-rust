//! Where a popover stands beside its trigger. `ui-app` ports the measuring, and [`Outside::place_popover`]
//! is the way to it.
//!
//! [`Outside::place_popover`]: crate::outside::Outside::place_popover

use dioxus::prelude::*;

use crate::outside::use_outside;
use crate::page::ElementRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverMode {
    /// Under or over its trigger.
    #[default]
    Dropdown,
    /// Beside its trigger, as a menu of a menu.
    Flyout,
}

/// Which edge of the trigger a dropdown lines up with when there is room for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreferRight {
    /// The right one in the right half of the window, the left one in the left half.
    #[default]
    Auto,
    Yes,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverStrategy {
    /// In its place in the page. An element around it that clips cuts it off.
    #[default]
    Absolute,
    /// In the window, for a popover at the end of the page, and for a flyout of a menu that can scroll.
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverVertical {
    #[default]
    Below,
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverHorizontal {
    Left,
    #[default]
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopoverOptions {
    pub mode: PopoverMode,
    pub viewport_padding: f64,
    pub prefer_right: PreferRight,
    pub prefer_vertical: PopoverVertical,
    pub strategy: PopoverStrategy,
    /// As wide as its trigger.
    pub match_trigger_width: bool,
}

impl Default for PopoverOptions {
    fn default() -> Self {
        Self {
            mode: PopoverMode::default(),
            viewport_padding: 8.0,
            prefer_right: PreferRight::default(),
            prefer_vertical: PopoverVertical::default(),
            strategy: PopoverStrategy::default(),
            match_trigger_width: false,
        }
    }
}

impl PopoverOptions {
    /// A dropdown at the end of the page, which nothing clips.
    pub const FIXED: Self = Self {
        mode: PopoverMode::Dropdown,
        viewport_padding: 8.0,
        prefer_right: PreferRight::Auto,
        prefer_vertical: PopoverVertical::Below,
        strategy: PopoverStrategy::Fixed,
        match_trigger_width: false,
    };

    /// The list of a field: from its left edge and as wide as it.
    pub const UNDER_FIELD: Self = Self {
        prefer_right: PreferRight::No,
        match_trigger_width: true,
        ..Self::FIXED
    };
}

/// The side a popover came out on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PopoverPlacement {
    pub vertical: PopoverVertical,
    pub horizontal: PopoverHorizontal,
}

impl PopoverPlacement {
    /// The point a popover as wide as its trigger grows from.
    #[must_use]
    pub const fn center_origin(self) -> &'static str {
        match self.vertical {
            PopoverVertical::Above => "bottom center",
            PopoverVertical::Below => "top center",
        }
    }

    /// The corner a popover grows from.
    #[must_use]
    pub const fn corner_origin(self) -> &'static str {
        match (self.vertical, self.horizontal) {
            (PopoverVertical::Above, PopoverHorizontal::Left) => "bottom left",
            (PopoverVertical::Above, PopoverHorizontal::Right) => "bottom right",
            (PopoverVertical::Below, PopoverHorizontal::Left) => "top left",
            (PopoverVertical::Below, PopoverHorizontal::Right) => "top right",
        }
    }
}

/// Places the popover before the browser paints it, each time it opens: `usePopoverPosition`.
///
/// It writes to the popover's own style. So a popover has no `style` attribute, only single properties such
/// as `max_height`, because setting the attribute would take away what was written.
pub fn use_popover_position(
    trigger: &ElementRef,
    popover: &ElementRef,
    is_open: bool,
    options: PopoverOptions,
) -> PopoverPlacement {
    let outside = use_outside();
    let mut placement = use_signal(PopoverPlacement::default);
    let (trigger, popover) = (trigger.clone(), popover.clone());
    use_effect(use_reactive!(|is_open, options| {
        let elements = trigger.get().zip(popover.get()).filter(|_| is_open);
        if let Some((trigger, popover)) = elements {
            let next = outside.place_popover(&trigger, &popover, options);
            if *placement.peek() != next {
                placement.set(next);
            }
        }
    }));
    placement()
}
