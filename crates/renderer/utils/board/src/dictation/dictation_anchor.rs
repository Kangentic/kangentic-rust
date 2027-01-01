//! Where the dictation chip stands: under the field it writes to, or above it when there is no room.

use serde::{Deserialize, Serialize};

use crate::dictation::guest_text_target::GuestFieldRect;
use crate::js;
use crate::page::{Element, GuestView, Page, Rect, ViewportSize};
use crate::terminal::terminal_anchor_registry::TerminalAnchors;

/// An element with this attribute keeps the chip of the fields inside it within its own edges.
pub const ANCHOR_BOUNDS_ATTRIBUTE: &str = "data-anchor-bounds";
const ANCHOR_BOUNDS: &str = "[data-anchor-bounds]";

/// The height at the foot of a terminal where an agent has its input box.
const TERMINAL_INPUT_RESERVE_PX: f64 = 85.0;

/// What dictation writes to.
#[derive(Debug, Clone, PartialEq)]
pub enum DictationAnchorTarget<PageElement> {
    Terminal {
        session_id: String,
    },
    Input {
        element: PageElement,
    },
    Guest {
        webview: PageElement,
        rect: GuestFieldRect,
    },
}

/// What the chip stands by, and the edges it stays within.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationAnchor {
    pub rect: Rect,
    pub center_x: f64,
    pub bounds: Rect,
}

/// `None` when the target is not on the screen.
#[must_use]
pub fn resolve_dictation_anchor<CurrentPage>(
    target: Option<&DictationAnchorTarget<CurrentPage::Element>>,
    page: &CurrentPage,
    terminals: &TerminalAnchors<CurrentPage::Element>,
) -> Option<DictationAnchor>
where
    CurrentPage: Page,
    CurrentPage::Element: GuestView,
{
    let on_screen = |element: &CurrentPage::Element| {
        Some(element.rect()).filter(|rect| element.is_connected() && rect.has_area())
    };
    let centered = |rect: Rect, bounds: Rect| DictationAnchor {
        rect,
        center_x: (rect.left + rect.right) / 2.0,
        bounds,
    };
    match target? {
        DictationAnchorTarget::Guest { webview, rect } => {
            let host = on_screen(webview)?;
            let zoom = webview
                .zoom_factor()
                .filter(|zoom| *zoom != 0.0 && !zoom.is_nan())
                .unwrap_or(1.0);
            let field = Rect::new(
                host.left + rect.left * zoom,
                host.top + rect.top * zoom,
                rect.width * zoom,
                rect.height * zoom,
            );
            Some(centered(field, host))
        }
        DictationAnchorTarget::Input { element } => {
            let field = on_screen(element)?;
            let declared = element.closest(ANCHOR_BOUNDS).map(|bounds| bounds.rect());
            let bounds = declared.filter(Rect::has_area).unwrap_or_else(|| {
                let ViewportSize { width, height } = page.viewport();
                Rect::new(0.0, 0.0, width, height)
            });
            Some(centered(field, bounds))
        }
        DictationAnchorTarget::Terminal { session_id } => {
            let bounds = terminals.resolve(Some(session_id))?.rect();
            if !bounds.has_area() {
                return None;
            }
            let reserved = js::min(TERMINAL_INPUT_RESERVE_PX, bounds.height);
            let input = Rect {
                top: bounds.bottom - reserved,
                height: reserved,
                ..bounds
            };
            Some(centered(input, bounds))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChipPlacementInput {
    pub anchor: DictationAnchor,
    pub chip_width: f64,
    pub chip_height: f64,
    pub viewport: ViewportSize,
    /// The space between the chip and what it stands by.
    pub gap: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChipSide {
    Below,
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ChipPlacement {
    pub left: f64,
    pub top: f64,
    pub placement: ChipSide,
}

/// The chip's top left corner, centered on the anchor and kept in the window.
#[must_use]
pub fn place_dictation_chip(input: &ChipPlacementInput) -> ChipPlacement {
    let ChipPlacementInput {
        anchor,
        chip_width,
        chip_height,
        viewport,
        gap,
    } = *input;
    let below = anchor.rect.bottom + gap;
    let fits_below = below + chip_height <= js::min(anchor.bounds.bottom, viewport.height);
    let top = if fits_below {
        below
    } else {
        anchor.rect.top - gap - chip_height
    };
    let min_left = js::max(0.0, anchor.bounds.left);
    let max_left = js::min(viewport.width, anchor.bounds.right) - chip_width;
    let left = anchor.center_x - chip_width / 2.0;
    // Not `clamp`, which panics when the room is narrower than the chip. The left edge wins then.
    ChipPlacement {
        left: js::max(min_left, js::min(left, max_left)),
        top: js::max(0.0, js::min(top, viewport.height - chip_height)),
        placement: if fits_below {
            ChipSide::Below
        } else {
            ChipSide::Above
        },
    }
}
