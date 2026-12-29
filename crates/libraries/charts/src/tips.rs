//! How large a tooltip is, where it stands and what it looks like there.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `useElementSize.js`,
//! `TooltipBoundingBox.js`, `translate.js`.

use super::number::text;
use super::pointing::{Seen, tip_place};
use super::shapes::{Area, Point};

/// The width and height of a tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TipSize {
    /// The last one measured. It is nothing while the tooltip is empty.
    measured: (f64, f64),
    /// The last one with something in it. The tooltip is placed by it.
    filled: Option<(f64, f64)>,
}

impl TipSize {
    /// The size a tooltip starts with.
    #[must_use]
    pub fn of(size: Option<(f64, f64)>) -> Self {
        Self {
            measured: size.unwrap_or_default(),
            filled: size,
        }
    }

    /// The one the tooltip is placed by.
    #[must_use]
    pub fn filled(self) -> Option<(f64, f64)> {
        self.filled
    }

    /// Lets a change of a pixel be.
    #[must_use]
    pub fn then(self, measured: (f64, f64)) -> Self {
        let is_other = |one: f64, other: f64| (one - other).abs() > 1.0;
        if !is_other(self.measured.0, measured.0) && !is_other(self.measured.1, measured.1) {
            return self;
        }
        let has_size = measured.0 > 0.0 && measured.1 > 0.0;
        Self {
            measured,
            filled: Some(measured).filter(|_| has_size).or(self.filled),
        }
    }
}

/// How the box of a tooltip is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct TipLook {
    /// Says on which side of its point it stands.
    pub class: &'static str,
    pub visibility: &'static str,
    /// Moves it to its place. It has none before it was measured, and while nothing was pointed at.
    pub transform: Option<String>,
}

impl TipLook {
    /// `room` is what the tooltip stays in.
    #[must_use]
    pub fn new(seen: Seen, size: TipSize, room: Area) -> Self {
        let place = seen.at.zip(size.filled).map(|(at, (width, height))| {
            let place = Point {
                x: tip_place(at.x, width, room.x, room.width),
                y: tip_place(at.y, height, room.y, room.height),
            };
            (at, place)
        });
        let class = match place.map(|(at, place)| (place.x >= at.x, place.y >= at.y)) {
            None => "recharts-tooltip-wrapper",
            Some((true, true)) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-right recharts-tooltip-wrapper-bottom"
            }
            Some((true, false)) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-right recharts-tooltip-wrapper-top"
            }
            Some((false, true)) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-left recharts-tooltip-wrapper-bottom"
            }
            Some((false, false)) => {
                "recharts-tooltip-wrapper recharts-tooltip-wrapper-left recharts-tooltip-wrapper-top"
            }
        };
        let is_shown = seen.index.is_some() && !seen.is_dismissed;
        Self {
            class,
            visibility: if is_shown { "visible" } else { "hidden" },
            transform: place
                .map(|(_, place)| format!("translate({}px, {}px)", text(place.x), text(place.y))),
        }
    }
}

/// How large an element is laid out with its padding and its border, to a part of a pixel.
/// `style_of` gives a value of its computed style. None when that has no width and height in pixels.
#[must_use]
pub fn border_box(style_of: impl Fn(&'static str) -> String) -> Option<(f64, f64)> {
    let pixels = |name| style_of(name).strip_suffix("px")?.parse::<f64>().ok();
    let (width, height) = (pixels("width")?, pixels("height")?);
    if style_of("box-sizing") == "border-box" {
        return Some((width, height));
    }
    let around = |names: [&'static str; 4]| names.into_iter().filter_map(pixels).sum::<f64>();
    Some((
        width
            + around([
                "padding-left",
                "padding-right",
                "border-left-width",
                "border-right-width",
            ]),
        height
            + around([
                "padding-top",
                "padding-bottom",
                "border-top-width",
                "border-bottom-width",
            ]),
    ))
}
